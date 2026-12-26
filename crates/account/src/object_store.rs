//! 对象存储抽象：S3 兼容实现（SigV4 + Object Lock）与本地文件实现（测试/演示）。
//!
//! 归档与锚点都通过该抽象写入不可变对象；本地实现用 sidecar 元数据模拟
//! Object Lock 的「保留期内不可覆盖/删除」语义，便于在无云凭据时验证流程。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use chrono::{DateTime, SecondsFormat, Utc};
use reqwest::Url;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio_util::io::ReaderStream;

use crate::config::{ArchiveSettings, ArchiveStoreConfig};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum LockMode {
    Compliance,
    Governance,
}

impl LockMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Compliance => "COMPLIANCE",
            Self::Governance => "GOVERNANCE",
        }
    }
}

#[derive(Debug, Clone)]
pub struct S3Config {
    pub endpoint: String,
    pub region: String,
    pub bucket: String,
    pub access_key: String,
    pub secret_key: String,
    pub session_token: Option<String>,
    pub force_path_style: bool,
}

#[derive(Debug, Clone)]
pub struct LockSpec {
    pub mode: LockMode,
    pub retain_until: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct ObjectMeta {
    pub key: String,
    pub bytes: u64,
    pub sha256: String,
    pub retention_until: Option<DateTime<Utc>>,
    pub lock_mode: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("对象不存在: {0}")]
    NotFound(String),
    #[error("对象被 Object Lock 保护，拒绝删除或覆盖: {0}")]
    Locked(String),
    #[error("对象存储配置错误: {0}")]
    Config(String),
    #[error("对象存储请求失败: {0}")]
    Transport(String),
    #[error("对象存储 I/O 失败: {0}")]
    Io(String),
    #[error("对象内容冲突: {0}")]
    Conflict(String),
}

impl From<std::io::Error> for StoreError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err.to_string())
    }
}

#[async_trait]
pub trait ObjectStore: Send + Sync {
    fn describe(&self) -> String;
    async fn ensure_bucket(&self) -> Result<(), StoreError>;
    /// 流式上传文件；`sha256` 为调用方在生成文件时同步计算的值。
    async fn put_file(
        &self,
        key: &str,
        path: &Path,
        sha256: &str,
        content_type: &str,
        lock: &LockSpec,
    ) -> Result<ObjectMeta, StoreError>;
    async fn put_bytes(
        &self,
        key: &str,
        bytes: Vec<u8>,
        content_type: &str,
        lock: &LockSpec,
    ) -> Result<ObjectMeta, StoreError>;
    async fn head(&self, key: &str) -> Result<ObjectMeta, StoreError>;
    async fn get(&self, key: &str) -> Result<Vec<u8>, StoreError>;
    /// 仅用于运维与测试；生产对象在 Object Lock 保留期内必须被拒绝。
    async fn delete(&self, key: &str) -> Result<(), StoreError>;
}

pub fn build_store(settings: &ArchiveSettings) -> Result<Option<Arc<dyn ObjectStore>>, StoreError> {
    match &settings.store {
        None => Ok(None),
        Some(ArchiveStoreConfig::File { dir }) => {
            Ok(Some(Arc::new(LocalObjectStore::new(dir.clone())?)))
        }
        Some(ArchiveStoreConfig::S3(cfg)) => Ok(Some(Arc::new(S3ObjectStore::new(cfg.clone())?))),
    }
}

// ---------------- 本地实现 ----------------

#[derive(Debug, Serialize, Deserialize)]
struct LocalMeta {
    content_type: String,
    sha256: String,
    bytes: u64,
    retention_until: Option<String>,
    lock_mode: Option<String>,
}

pub struct LocalObjectStore {
    root: PathBuf,
}

impl LocalObjectStore {
    pub fn new(root: PathBuf) -> Result<Self, StoreError> {
        std::fs::create_dir_all(root.join("objects")).map_err(StoreError::from)?;
        std::fs::create_dir_all(root.join(".meta")).map_err(StoreError::from)?;
        Ok(Self { root })
    }

    fn object_path(&self, key: &str) -> PathBuf {
        self.root.join("objects").join(safe_key(key))
    }

    fn meta_path(&self, key: &str) -> PathBuf {
        self.root
            .join(".meta")
            .join(format!("{}.json", safe_key(key)))
    }

    fn read_meta(&self, key: &str) -> Result<LocalMeta, StoreError> {
        let raw = std::fs::read(self.meta_path(key))
            .map_err(|_| StoreError::NotFound(key.to_string()))?;
        serde_json::from_slice(&raw)
            .map_err(|err| StoreError::Transport(format!("本地元数据损坏: {err}")))
    }

    fn write_meta(&self, key: &str, meta: &LocalMeta) -> Result<(), StoreError> {
        let path = self.meta_path(key);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let raw = serde_json::to_vec_pretty(meta)
            .map_err(|err| StoreError::Transport(format!("本地元数据序列化失败: {err}")))?;
        std::fs::write(path, raw)?;
        Ok(())
    }

    fn ensure_writable(&self, key: &str) -> Result<(), StoreError> {
        if let Ok(meta) = self.read_meta(key) {
            if let Some(until) = meta.retention_until.as_deref() {
                if let Ok(until) = DateTime::parse_from_rfc3339(until) {
                    if until.with_timezone(&Utc) > Utc::now() {
                        return Err(StoreError::Locked(key.to_string()));
                    }
                }
            }
        }
        Ok(())
    }

    fn to_meta(&self, key: &str, meta: &LocalMeta) -> ObjectMeta {
        ObjectMeta {
            key: key.to_string(),
            bytes: meta.bytes,
            sha256: meta.sha256.clone(),
            retention_until: meta
                .retention_until
                .as_deref()
                .and_then(|v| DateTime::parse_from_rfc3339(v).ok())
                .map(|v| v.with_timezone(&Utc)),
            lock_mode: meta.lock_mode.clone(),
        }
    }
}

#[async_trait]
impl ObjectStore for LocalObjectStore {
    fn describe(&self) -> String {
        format!("file:{}", self.root.display())
    }

    async fn ensure_bucket(&self) -> Result<(), StoreError> {
        tokio::fs::create_dir_all(self.root.join("objects")).await?;
        tokio::fs::create_dir_all(self.root.join(".meta")).await?;
        Ok(())
    }

    async fn put_file(
        &self,
        key: &str,
        path: &Path,
        sha256: &str,
        content_type: &str,
        lock: &LockSpec,
    ) -> Result<ObjectMeta, StoreError> {
        let bytes = tokio::fs::metadata(path).await?.len();
        if let Ok(existing) = self.read_meta(key) {
            if existing.sha256 == sha256 && existing.bytes == bytes {
                return Ok(self.to_meta(key, &existing));
            }
            self.ensure_writable(key)?;
        }
        let target = self.object_path(key);
        if let Some(parent) = target.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        let tmp = target.with_extension("tmp-upload");
        tokio::fs::copy(path, &tmp).await?;
        tokio::fs::rename(&tmp, &target).await?;
        let meta = LocalMeta {
            content_type: content_type.to_string(),
            sha256: sha256.to_string(),
            bytes,
            retention_until: Some(lock.retain_until.to_rfc3339_opts(SecondsFormat::Secs, true)),
            lock_mode: Some(lock.mode.as_str().to_string()),
        };
        self.write_meta(key, &meta)?;
        Ok(self.to_meta(key, &meta))
    }

    async fn put_bytes(
        &self,
        key: &str,
        bytes: Vec<u8>,
        content_type: &str,
        lock: &LockSpec,
    ) -> Result<ObjectMeta, StoreError> {
        let sha256 = sha256_hex(&bytes);
        let len = bytes.len() as u64;
        if let Ok(existing) = self.read_meta(key) {
            if existing.sha256 == sha256 && existing.bytes == len {
                return Ok(self.to_meta(key, &existing));
            }
            self.ensure_writable(key)?;
        }
        let target = self.object_path(key);
        if let Some(parent) = target.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        tokio::fs::write(&target, &bytes).await?;
        let meta = LocalMeta {
            content_type: content_type.to_string(),
            sha256,
            bytes: len,
            retention_until: Some(lock.retain_until.to_rfc3339_opts(SecondsFormat::Secs, true)),
            lock_mode: Some(lock.mode.as_str().to_string()),
        };
        self.write_meta(key, &meta)?;
        Ok(self.to_meta(key, &meta))
    }

    async fn head(&self, key: &str) -> Result<ObjectMeta, StoreError> {
        let meta = self.read_meta(key)?;
        if !self.object_path(key).exists() {
            return Err(StoreError::NotFound(key.to_string()));
        }
        Ok(self.to_meta(key, &meta))
    }

    async fn get(&self, key: &str) -> Result<Vec<u8>, StoreError> {
        let path = self.object_path(key);
        match tokio::fs::read(path).await {
            Ok(bytes) => Ok(bytes),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                Err(StoreError::NotFound(key.to_string()))
            }
            Err(err) => Err(StoreError::from(err)),
        }
    }

    async fn delete(&self, key: &str) -> Result<(), StoreError> {
        self.ensure_writable(key)?;
        let path = self.object_path(key);
        if !path.exists() {
            return Err(StoreError::NotFound(key.to_string()));
        }
        tokio::fs::remove_file(path).await?;
        let _ = tokio::fs::remove_file(self.meta_path(key)).await;
        Ok(())
    }
}

fn safe_key(key: &str) -> String {
    key.split('/')
        .map(|segment| {
            segment
                .chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                        c
                    } else {
                        '_'
                    }
                })
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("/")
}

// ---------------- S3 兼容实现（SigV4 + Object Lock） ----------------

pub struct S3ObjectStore {
    cfg: S3Config,
    client: reqwest::Client,
}

impl S3ObjectStore {
    pub fn new(cfg: S3Config) -> Result<Self, StoreError> {
        Url::parse(&cfg.endpoint)
            .map_err(|err| StoreError::Config(format!("S3_ENDPOINT 非法: {err}")))?;
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(120))
            .build()
            .map_err(|err| StoreError::Config(format!("HTTP 客户端初始化失败: {err}")))?;
        Ok(Self { cfg, client })
    }

    fn base(&self) -> String {
        self.cfg.endpoint.trim_end_matches('/').to_string()
    }

    fn bucket_url(&self) -> String {
        if self.cfg.force_path_style {
            format!("{}/{}", self.base(), self.cfg.bucket)
        } else {
            let url = Url::parse(&self.base()).expect("validated endpoint");
            let host = url.host_str().unwrap_or_default();
            format!(
                "{}://{}.{}{}",
                url.scheme(),
                self.cfg.bucket,
                host,
                url.path().trim_end_matches('/')
            )
        }
    }

    fn object_url(&self, key: &str) -> String {
        if self.cfg.force_path_style {
            format!(
                "{}/{}/{}",
                self.base(),
                self.cfg.bucket,
                key.trim_start_matches('/')
            )
        } else {
            format!("{}/{}", self.bucket_url(), key.trim_start_matches('/'))
        }
    }

    async fn send(
        &self,
        method: reqwest::Method,
        url: &str,
        extra: BTreeMap<String, String>,
        body: Option<reqwest::Body>,
        payload_hash: &str,
    ) -> Result<reqwest::Response, StoreError> {
        let parsed =
            Url::parse(url).map_err(|err| StoreError::Config(format!("对象 URL 非法: {err}")))?;
        let mut headers = extra;
        headers.insert("x-amz-content-sha256".into(), payload_hash.into());
        headers
            .entry("host".into())
            .or_insert_with(|| host_header(&parsed));
        let now = Utc::now();
        let authorization = sign_v4(
            method.as_str(),
            &parsed,
            &mut headers,
            payload_hash,
            &self.cfg.access_key,
            &self.cfg.secret_key,
            self.cfg.session_token.as_deref(),
            &self.cfg.region,
            now,
        );
        let mut builder = self.client.request(method, url);
        for (name, value) in &headers {
            if name == "host" {
                continue;
            }
            builder = builder.header(name, value);
        }
        builder = builder.header("authorization", authorization);
        if let Some(body) = body {
            builder = builder.body(body);
        }
        builder
            .send()
            .await
            .map_err(|err| StoreError::Transport(format!("{url}: {}", root_cause(&err))))
    }

    fn lock_headers(lock: &LockSpec, headers: &mut BTreeMap<String, String>) {
        headers.insert(
            "x-amz-object-lock-mode".into(),
            lock.mode.as_str().to_string(),
        );
        headers.insert(
            "x-amz-object-lock-retain-until-date".into(),
            lock.retain_until.to_rfc3339_opts(SecondsFormat::Secs, true),
        );
    }

    async fn error_from(&self, key: &str, resp: reqwest::Response) -> StoreError {
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        let brief = body.chars().take(400).collect::<String>();
        if status == reqwest::StatusCode::NOT_FOUND {
            StoreError::NotFound(key.to_string())
        } else if status == reqwest::StatusCode::FORBIDDEN
            && (brief.contains("AccessDenied") || brief.contains("ObjectLocked"))
        {
            StoreError::Locked(key.to_string())
        } else if status == reqwest::StatusCode::PRECONDITION_FAILED {
            StoreError::Conflict(key.to_string())
        } else {
            StoreError::Transport(format!("{status} {brief}"))
        }
    }
}

#[async_trait]
impl ObjectStore for S3ObjectStore {
    fn describe(&self) -> String {
        format!(
            "s3:{} bucket={} region={}",
            self.cfg.endpoint, self.cfg.bucket, self.cfg.region
        )
    }

    async fn ensure_bucket(&self) -> Result<(), StoreError> {
        let body = if self.cfg.region == "us-east-1" {
            Vec::new()
        } else {
            format!(
                "<CreateBucketConfiguration xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\"><LocationConstraint>{}</LocationConstraint></CreateBucketConfiguration>",
                self.cfg.region
            )
            .into_bytes()
        };
        let payload_hash = sha256_hex(&body);
        let mut headers = BTreeMap::new();
        // 创建时开启 Object Lock；已存在时保持原配置。
        headers.insert("x-amz-bucket-object-lock-enabled".into(), "true".into());
        if !body.is_empty() {
            headers.insert("content-type".into(), "application/xml".into());
        }
        headers.insert("content-length".into(), body.len().to_string());
        let resp = self
            .send(
                reqwest::Method::PUT,
                &self.bucket_url(),
                headers,
                Some(reqwest::Body::from(body)),
                &payload_hash,
            )
            .await?;
        let status = resp.status();
        if status.is_success() {
            return Ok(());
        }
        let body = resp.text().await.unwrap_or_default();
        if body.contains("BucketAlreadyOwnedByYou") || body.contains("BucketAlreadyExists") {
            return Ok(());
        }
        Err(StoreError::Transport(format!(
            "创建桶失败: {status} {}",
            body.chars().take(300).collect::<String>()
        )))
    }

    async fn put_file(
        &self,
        key: &str,
        path: &Path,
        sha256: &str,
        content_type: &str,
        lock: &LockSpec,
    ) -> Result<ObjectMeta, StoreError> {
        let file = tokio::fs::File::open(path).await?;
        let bytes = file.metadata().await?.len();
        let stream = ReaderStream::new(file);
        let mut headers = BTreeMap::new();
        headers.insert("content-length".into(), bytes.to_string());
        headers.insert("content-type".into(), content_type.to_string());
        headers.insert("x-amz-meta-sha256".into(), sha256.to_string());
        Self::lock_headers(lock, &mut headers);
        // 大文件使用 UNSIGNED-PAYLOAD（HTTPS 传输），避免二次读盘计算签名载荷。
        let resp = self
            .send(
                reqwest::Method::PUT,
                &self.object_url(key),
                headers,
                Some(reqwest::Body::wrap_stream(stream)),
                "UNSIGNED-PAYLOAD",
            )
            .await?;
        if !resp.status().is_success() {
            return Err(self.error_from(key, resp).await);
        }
        Ok(ObjectMeta {
            key: key.to_string(),
            bytes,
            sha256: sha256.to_string(),
            retention_until: Some(lock.retain_until),
            lock_mode: Some(lock.mode.as_str().to_string()),
        })
    }

    async fn put_bytes(
        &self,
        key: &str,
        bytes: Vec<u8>,
        content_type: &str,
        lock: &LockSpec,
    ) -> Result<ObjectMeta, StoreError> {
        let sha256 = sha256_hex(&bytes);
        let len = bytes.len() as u64;
        let mut headers = BTreeMap::new();
        headers.insert("content-length".into(), len.to_string());
        headers.insert("content-type".into(), content_type.to_string());
        headers.insert("x-amz-meta-sha256".into(), sha256.clone());
        Self::lock_headers(lock, &mut headers);
        let resp = self
            .send(
                reqwest::Method::PUT,
                &self.object_url(key),
                headers,
                Some(reqwest::Body::from(bytes)),
                &sha256,
            )
            .await?;
        if !resp.status().is_success() {
            return Err(self.error_from(key, resp).await);
        }
        Ok(ObjectMeta {
            key: key.to_string(),
            bytes: len,
            sha256,
            retention_until: Some(lock.retain_until),
            lock_mode: Some(lock.mode.as_str().to_string()),
        })
    }

    async fn head(&self, key: &str) -> Result<ObjectMeta, StoreError> {
        let resp = self
            .send(
                reqwest::Method::HEAD,
                &self.object_url(key),
                BTreeMap::new(),
                None,
                &sha256_hex(b""),
            )
            .await?;
        if resp.status() == reqwest::StatusCode::NOT_FOUND {
            return Err(StoreError::NotFound(key.to_string()));
        }
        if !resp.status().is_success() {
            return Err(self.error_from(key, resp).await);
        }
        let bytes = resp
            .headers()
            .get("content-length")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(0);
        let sha256 = resp
            .headers()
            .get("x-amz-meta-sha256")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string();
        let retention_until = resp
            .headers()
            .get("x-amz-object-lock-retain-until-date")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| DateTime::parse_from_rfc3339(v).ok())
            .map(|v| v.with_timezone(&Utc));
        let lock_mode = resp
            .headers()
            .get("x-amz-object-lock-mode")
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        Ok(ObjectMeta {
            key: key.to_string(),
            bytes,
            sha256,
            retention_until,
            lock_mode,
        })
    }

    async fn get(&self, key: &str) -> Result<Vec<u8>, StoreError> {
        let resp = self
            .send(
                reqwest::Method::GET,
                &self.object_url(key),
                BTreeMap::new(),
                None,
                &sha256_hex(b""),
            )
            .await?;
        if resp.status() == reqwest::StatusCode::NOT_FOUND {
            return Err(StoreError::NotFound(key.to_string()));
        }
        if !resp.status().is_success() {
            return Err(self.error_from(key, resp).await);
        }
        let bytes = resp
            .bytes()
            .await
            .map_err(|err| StoreError::Transport(root_cause(&err)))?;
        Ok(bytes.to_vec())
    }

    async fn delete(&self, key: &str) -> Result<(), StoreError> {
        let resp = self
            .send(
                reqwest::Method::DELETE,
                &self.object_url(key),
                BTreeMap::new(),
                None,
                &sha256_hex(b""),
            )
            .await?;
        if resp.status().is_success() {
            return Ok(());
        }
        Err(self.error_from(key, resp).await)
    }
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}

fn host_header(url: &Url) -> String {
    let host = url.host_str().unwrap_or_default();
    match url.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_string(),
    }
}

fn root_cause(err: &reqwest::Error) -> String {
    let mut msg = err.to_string();
    let mut source = std::error::Error::source(err);
    while let Some(next) = source {
        msg.push_str(": ");
        msg.push_str(&next.to_string());
        source = next.source();
    }
    msg
}

fn hmac_sha256(key: &[u8], data: &[u8]) -> Vec<u8> {
    use hmac::{Hmac, Mac};
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("HMAC accepts any key length");
    mac.update(data);
    mac.finalize().into_bytes().to_vec()
}

/// AWS SigV4：返回 Authorization 头（同时把 `x-amz-date` 写入 headers）。
#[allow(clippy::too_many_arguments)]
fn sign_v4(
    method: &str,
    url: &Url,
    headers: &mut BTreeMap<String, String>,
    payload_hash: &str,
    access_key: &str,
    secret_key: &str,
    session_token: Option<&str>,
    region: &str,
    now: DateTime<Utc>,
) -> String {
    let amz_date = now.format("%Y%m%dT%H%M%SZ").to_string();
    let date = now.format("%Y%m%d").to_string();
    headers.insert("x-amz-date".into(), amz_date.clone());
    if let Some(token) = session_token {
        headers.insert("x-amz-security-token".into(), token.to_string());
    }

    let canonical_uri = url.path();
    let canonical_query = canonical_query(url);
    let canonical_headers = headers
        .iter()
        .map(|(name, value)| format!("{}:{}\n", name.to_ascii_lowercase(), value.trim()))
        .collect::<String>();
    let signed_headers = headers
        .keys()
        .map(|name| name.to_ascii_lowercase())
        .collect::<Vec<_>>()
        .join(";");
    let canonical_request = format!(
        "{method}\n{canonical_uri}\n{canonical_query}\n{canonical_headers}\n{signed_headers}\n{payload_hash}"
    );
    let scope = format!("{date}/{region}/s3/aws4_request");
    let string_to_sign = format!(
        "AWS4-HMAC-SHA256\n{amz_date}\n{scope}\n{}",
        sha256_hex(canonical_request.as_bytes())
    );
    let mut key = hmac_sha256(format!("AWS4{secret_key}").as_bytes(), date.as_bytes());
    key = hmac_sha256(&key, region.as_bytes());
    key = hmac_sha256(&key, b"s3");
    key = hmac_sha256(&key, b"aws4_request");
    let signature = hex::encode(hmac_sha256(&key, string_to_sign.as_bytes()));
    format!(
        "AWS4-HMAC-SHA256 Credential={access_key}/{scope}, SignedHeaders={signed_headers}, Signature={signature}"
    )
}

fn canonical_query(url: &Url) -> String {
    let mut pairs = url
        .query_pairs()
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect::<Vec<_>>();
    pairs.sort();
    pairs
        .into_iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("&")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sigv4_headers_are_well_formed() {
        let url = Url::parse("https://s3.example.com/bucket/audit/2025-01.ndjson").unwrap();
        let mut headers = BTreeMap::new();
        headers.insert("host".to_string(), host_header(&url));
        headers.insert(
            "x-amz-content-sha256".to_string(),
            "UNSIGNED-PAYLOAD".to_string(),
        );
        let auth = sign_v4(
            "PUT",
            &url,
            &mut headers,
            "UNSIGNED-PAYLOAD",
            "AKIDEXAMPLE",
            "secret",
            None,
            "cn-hangzhou",
            Utc::now(),
        );
        assert!(auth.starts_with("AWS4-HMAC-SHA256 Credential=AKIDEXAMPLE/"));
        assert!(auth.contains("/cn-hangzhou/s3/aws4_request"));
        assert!(auth.contains("SignedHeaders=host;x-amz-content-sha256;x-amz-date"));
        assert_eq!(headers["x-amz-date"].len(), 16);
    }

    #[test]
    fn canonical_query_is_sorted() {
        let url = Url::parse("https://s3.example.com/b?b=2&a=1").unwrap();
        assert_eq!(canonical_query(&url), "a=1&b=2");
    }
}

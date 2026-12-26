//! 集成测试支撑：真实 Postgres + axum Router（oneshot），进程内串行执行。

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::OnceLock;

use axum::body::Body;
use axum::http::{HeaderMap, Method, Request, StatusCode};
use axum::Router;
use serde_json::Value;
use speedteam_account::config::Config;
use speedteam_account::{build_router, AppState};
use tempfile::TempDir;
use tokio::sync::{Mutex, MutexGuard};
use tower::ServiceExt;

pub const ORIGIN: &str = "http://localhost:5174";
pub const HMAC_KEY: &str = "test-audit-hmac-key-123456";

fn lock() -> &'static Mutex<()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

pub fn database_url() -> String {
    std::env::var("TEST_DATABASE_URL")
        .unwrap_or_else(|_| "postgres://speedteam:speedteam@127.0.0.1:5432/speedteam_test".into())
}

pub struct TestApp {
    pub state: AppState,
    pub router: Router,
    pub _dir: TempDir,
    _guard: MutexGuard<'static, ()>,
}

impl TestApp {
    pub async fn new() -> Self {
        Self::new_with(&[]).await
    }

    pub async fn new_with(overrides: &[(&str, &str)]) -> Self {
        let guard = lock().lock().await;
        let dir = tempfile::tempdir().expect("tempdir");
        let db = database_url();
        let outbox = dir.path().join("outbox");
        let exports = dir.path().join("exports");
        let mut env = HashMap::new();
        env.insert("APP_ENV".to_string(), "test".to_string());
        env.insert("DATABASE_URL".to_string(), db);
        env.insert("ACCOUNT_BIND".to_string(), "127.0.0.1:18091".to_string());
        env.insert("PUBLIC_BASE_URL".to_string(), ORIGIN.to_string());
        env.insert("APP_ORIGINS".to_string(), ORIGIN.to_string());
        env.insert("AUDIT_HMAC_KEY".to_string(), HMAC_KEY.to_string());
        env.insert("MAIL_MODE".to_string(), "outbox".to_string());
        env.insert(
            "MAIL_OUTBOX_DIR".to_string(),
            outbox.to_string_lossy().to_string(),
        );
        env.insert(
            "EXPORT_DIR".to_string(),
            exports.to_string_lossy().to_string(),
        );
        for (key, value) in overrides {
            env.insert((*key).to_string(), (*value).to_string());
        }
        let config = Config::from_lookup(|key| env.get(key).cloned()).expect("test config");
        let state = AppState::new(config).await.expect("app state");
        let router = build_router(state.clone());
        let app = Self {
            state,
            router,
            _dir: dir,
            _guard: guard,
        };
        app.reset_db().await;
        app
    }

    pub async fn reset_db(&self) {
        sqlx::query(
            "TRUNCATE audit_log, audit_anchor, audit_archive, audit_chain_head, sessions, \
             auth_tokens, login_guards, users RESTART IDENTITY CASCADE",
        )
        .execute(&self.state.pool)
        .await
        .expect("truncate");
        sqlx::query(
            "INSERT INTO audit_chain_head (id, last_seq, last_hash) \
             VALUES (1, 0, repeat('0', 64)) \
             ON CONFLICT (id) DO UPDATE SET last_seq = 0, last_hash = repeat('0', 64)",
        )
        .execute(&self.state.pool)
        .await
        .expect("reset chain head");
        let outbox = self.outbox_dir();
        if let Ok(mut rd) = tokio::fs::read_dir(&outbox).await {
            while let Ok(Some(entry)) = rd.next_entry().await {
                let _ = tokio::fs::remove_file(entry.path()).await;
            }
        }
    }

    pub fn outbox_dir(&self) -> PathBuf {
        self.state.cfg.outbox_dir.clone()
    }

    pub fn export_dir(&self) -> PathBuf {
        self.state.cfg.export_dir.clone()
    }

    pub fn work_dir(&self) -> &std::path::Path {
        self._dir.path()
    }

    pub async fn seed(&self, demo: usize) {
        speedteam_account::seed::seed(&self.state.pool, demo)
            .await
            .expect("seed");
    }

    pub async fn call(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
        cookie: Option<&str>,
        ip: &str,
    ) -> Resp {
        let mut builder = Request::builder()
            .method(method)
            .uri(path)
            .header("origin", ORIGIN)
            .header("x-forwarded-for", ip)
            .header("user-agent", "speedteam-test/1.0");
        if let Some(cookie) = cookie {
            builder = builder.header("cookie", cookie);
        }
        let request = if let Some(body) = body {
            builder
                .header("content-type", "application/json")
                .body(Body::from(body.to_string()))
                .expect("request")
        } else {
            builder.body(Body::empty()).expect("request")
        };
        let response = self.router.clone().oneshot(request).await.expect("oneshot");
        let status = response.status();
        let headers = response.headers().clone();
        let bytes = axum::body::to_bytes(response.into_body(), 32 * 1024 * 1024)
            .await
            .expect("body")
            .to_vec();
        let json = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes).unwrap_or(Value::Null)
        };
        Resp {
            status,
            headers,
            bytes,
            json,
        }
    }

    pub async fn get(&self, path: &str, cookie: Option<&str>, ip: &str) -> Resp {
        self.call(Method::GET, path, None, cookie, ip).await
    }

    pub async fn post(&self, path: &str, body: Value, cookie: Option<&str>, ip: &str) -> Resp {
        self.call(Method::POST, path, Some(body), cookie, ip).await
    }

    pub async fn patch(&self, path: &str, body: Value, cookie: Option<&str>, ip: &str) -> Resp {
        self.call(Method::PATCH, path, Some(body), cookie, ip).await
    }

    pub async fn post_no_origin(&self, path: &str, body: Value) -> Resp {
        self.post_with_origin(path, body, None).await
    }

    pub async fn post_with_origin(&self, path: &str, body: Value, origin: Option<&str>) -> Resp {
        let mut builder = Request::builder()
            .method(Method::POST)
            .uri(path)
            .header("content-type", "application/json");
        if let Some(origin) = origin {
            builder = builder.header("origin", origin);
        }
        let request = builder.body(Body::from(body.to_string())).expect("request");
        let response = self.router.clone().oneshot(request).await.expect("oneshot");
        let status = response.status();
        let headers = response.headers().clone();
        let bytes = axum::body::to_bytes(response.into_body(), 1024 * 1024)
            .await
            .expect("body")
            .to_vec();
        let json = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        Resp {
            status,
            headers,
            bytes,
            json,
        }
    }

    pub async fn login(&self, email: &str, password: &str, scope: &str, ip: &str) -> Resp {
        self.post(
            "/api/auth/login",
            serde_json::json!({ "email": email, "password": password, "scope": scope }),
            None,
            ip,
        )
        .await
    }

    pub async fn register(&self, email: &str, password: &str, ip: &str) -> Resp {
        self.post(
            "/api/auth/register",
            serde_json::json!({ "email": email, "password": password }),
            None,
            ip,
        )
        .await
    }

    pub async fn mail_link(&self, email: &str, kind: &str) -> String {
        let entries = speedteam_account::mail::list_outbox(&self.outbox_dir(), 50)
            .await
            .expect("outbox");
        entries
            .into_iter()
            .find(|entry| entry.to.eq_ignore_ascii_case(email) && entry.kind == kind)
            .map(|entry| entry.link)
            .unwrap_or_else(|| panic!("未找到 {email} 的 {kind} 邮件"))
    }

    pub async fn mail_token(&self, email: &str, kind: &str) -> String {
        let link = self.mail_link(email, kind).await;
        link.rsplit('/').next().unwrap_or_default().to_string()
    }
}

pub struct Resp {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub bytes: Vec<u8>,
    pub json: Value,
}

impl Resp {
    pub fn cookie(&self) -> Option<String> {
        for value in self.headers.get_all("set-cookie") {
            let Ok(raw) = value.to_str() else { continue };
            if !raw.starts_with("__Host-spsid=") {
                continue;
            }
            if raw.contains("Max-Age=0") {
                return None;
            }
            return Some(raw.split(';').next().unwrap_or(raw).to_string());
        }
        None
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.bytes).to_string()
    }

    pub fn header(&self, name: &str) -> String {
        self.headers
            .get(name)
            .and_then(|value| value.to_str().ok())
            .unwrap_or("")
            .to_string()
    }
}

pub fn assert_status(resp: &Resp, expected: StatusCode, context: &str) {
    assert_eq!(
        resp.status, expected,
        "{context}: 期望 {expected}，实际 {}，body={}",
        resp.status, resp.json
    );
}

pub async fn admin_login(app: &TestApp, ip: &str) -> String {
    let resp = app
        .login("admin@speedteam.dev", "Admin@2024", "admin", ip)
        .await;
    assert_status(&resp, StatusCode::OK, "管理员登录");
    resp.cookie().expect("admin cookie")
}

pub async fn user_login(app: &TestApp, email: &str, password: &str, ip: &str) -> String {
    let resp = app.login(email, password, "site", ip).await;
    assert_status(&resp, StatusCode::OK, "用户登录");
    resp.cookie().expect("user cookie")
}

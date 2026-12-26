//! `/frames` 分页降级通道（契约 §2.6，staging）。
//!
//! 语义（ADR §3.9 B）：SCHEMA（可选，hash 命中省略）+ 1 个 DATA + END；
//! 越界/空数据无 DATA。`frame_index` 每次响应从 0 重置。
//!
//! HTTP 传输通过注入的 future 完成，SDK 不绑定具体 HTTP 客户端。

use std::future::Future;
use std::pin::Pin;

use arrow::record_batch::RecordBatch;
use speedteam_protocol::{
    decode_data_payload, decode_payload, decode_schema_body, EndBody, ErrorBody, FrameDecoder,
    ProtocolError, SchemaHash,
};

use crate::error::{ErrorCode, ErrorContext, SdkError};
use crate::frame::{FrameHeader, FrameType, MAGIC_BYTES};
use crate::retry::{frame_key, is_retryable, RetryLedger, RetryPolicy, RetryState};
use crate::schema::SchemaHandle;

/// 默认分页行数（ADR §3.9 B）。
pub const DEFAULT_FRAME_ROWS: u32 = 2_000;
/// 分页行数硬边界。
pub const MIN_FRAME_ROWS: u32 = 500;
pub const MAX_FRAME_ROWS: u32 = 4_000;

/// 一次 `/frames` 请求。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FramesRequest {
    /// 形如 `http://localhost:18088`，可为空串表示同源（由调用方拼接）。
    pub base_url: String,
    pub dataset: String,
    pub offset: u64,
    pub frame_rows: u32,
    /// 上一份 SCHEMA 的 hash；命中时服务端省略 SCHEMA 帧。
    pub cached_schema_hash: Option<SchemaHash>,
}

impl FramesRequest {
    pub fn new(base_url: impl Into<String>, dataset: impl Into<String>, offset: u64) -> Self {
        Self {
            base_url: base_url.into(),
            dataset: dataset.into(),
            offset,
            frame_rows: DEFAULT_FRAME_ROWS,
            cached_schema_hash: None,
        }
    }

    pub fn with_frame_rows(mut self, frame_rows: u32) -> Self {
        self.frame_rows = frame_rows;
        self
    }

    pub fn with_cached_schema_hash(mut self, hash: Option<SchemaHash>) -> Self {
        self.cached_schema_hash = hash;
        self
    }

    pub fn url(&self) -> Result<String, SdkError> {
        validate_frame_rows(self.frame_rows)?;
        Ok(format!(
            "{}/api/v2/datasets/{}/frames?offset={}&frame_rows={}",
            self.base_url.trim_end_matches('/'),
            encode_path_segment(&self.dataset)?,
            self.offset,
            self.frame_rows
        ))
    }

    pub fn headers(&self) -> Vec<(String, String)> {
        let mut headers = vec![(
            "Accept".to_string(),
            "application/vnd.speedteam.arrow-stream;v=1".to_string(),
        )];
        if let Some(hash) = self.cached_schema_hash {
            headers.push(("X-Speedteam-Schema-Hash".to_string(), hash.to_hex()));
        }
        headers
    }
}

/// 交给注入传输层的 HTTP 请求。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FramesHttpRequest {
    pub url: String,
    pub headers: Vec<(String, String)>,
}

/// 注入传输层返回的响应（只需状态码与完整 body）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FramesHttpResponse {
    pub status: u16,
    pub body: Vec<u8>,
}

pub type FramesFuture<'a> =
    Pin<Box<dyn Future<Output = Result<FramesHttpResponse, SdkError>> + Send + 'a>>;

/// 分页拉取：构造请求 → 调注入传输 → 解析响应帧。
pub async fn fetch_frames<F, Fut>(
    request: FramesRequest,
    transport: F,
) -> Result<FrameStream, SdkError>
where
    F: FnOnce(FramesHttpRequest) -> Fut,
    Fut: Future<Output = Result<FramesHttpResponse, SdkError>>,
{
    let http_request = FramesHttpRequest {
        url: request.url()?,
        headers: request.headers(),
    };
    let response = transport(http_request).await?;
    if !(200..300).contains(&response.status) {
        return Err(SdkError::new(
            ErrorCode::NetHttpStatus,
            format!("HTTP {}", response.status),
        )
        .with_context(ErrorContext::default().with_http_status(response.status)));
    }
    parse_frames_response(&response.body, request.cached_schema_hash)
}

/// 分页请求失败（含重试状态）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FramesFetchError {
    pub error: SdkError,
    pub state: RetryState,
    /// 整表预算耗尽：调用方应进入 JSON 降级状态（SDK 不请求 `/api/v1`）。
    pub degraded: bool,
}

/// `/frames` 重试器（ADR v1.4）。
///
/// 跨页共享同一个账本：每帧最多 1 次重试，整表 3 次总预算；
/// 仅连接失败 / 5xx / 截断 / CRC / 解压失败 / 连接中断可重试，4xx 与协议类硬失败不重试。
pub struct FramesRetrier {
    ledger: RetryLedger,
}

impl FramesRetrier {
    pub fn new(policy: RetryPolicy) -> Self {
        Self {
            ledger: RetryLedger::new(policy),
        }
    }

    pub fn state(&self) -> RetryState {
        self.ledger.state()
    }

    pub async fn fetch<F, Fut>(
        &mut self,
        request: &FramesRequest,
        transport: F,
    ) -> Result<FrameStream, FramesFetchError>
    where
        F: Fn(FramesHttpRequest) -> Fut,
        Fut: Future<Output = Result<FramesHttpResponse, SdkError>>,
    {
        let url = match request.url() {
            Ok(url) => url,
            Err(error) => {
                return Err(FramesFetchError {
                    error,
                    state: self.ledger.state(),
                    degraded: false,
                })
            }
        };
        let headers = request.headers();

        loop {
            let http_request = FramesHttpRequest {
                url: url.clone(),
                headers: headers.clone(),
            };
            let outcome = match transport(http_request).await {
                Ok(response) => {
                    if (200..300).contains(&response.status) {
                        parse_frames_response(&response.body, request.cached_schema_hash)
                    } else {
                        Err(SdkError::new(
                            ErrorCode::NetHttpStatus,
                            format!("HTTP {}", response.status),
                        )
                        .with_context(ErrorContext::default().with_http_status(response.status)))
                    }
                }
                Err(error) => Err(error),
            };

            match outcome {
                Ok(stream) => return Ok(stream),
                Err(error) => {
                    let key = frame_key(
                        request.cached_schema_hash.map(|hash| hash.0),
                        error.context.row_offset.unwrap_or(request.offset),
                        error.context.row_count.unwrap_or(0),
                    );
                    if !is_retryable(&error) {
                        return Err(FramesFetchError {
                            error,
                            state: self.ledger.state(),
                            degraded: false,
                        });
                    }
                    if self.ledger.record_retry(&key) {
                        continue;
                    }
                    let degraded = self.ledger.exhausted();
                    return Err(FramesFetchError {
                        error,
                        state: self.ledger.state(),
                        degraded,
                    });
                }
            }
        }
    }
}

/// 单页重试便捷入口（不跨页共享预算；多页场景用 [`FramesRetrier`]）。
pub async fn fetch_frames_with_retry<F, Fut>(
    request: FramesRequest,
    transport: F,
    policy: RetryPolicy,
) -> Result<FrameStream, FramesFetchError>
where
    F: Fn(FramesHttpRequest) -> Fut,
    Fut: Future<Output = Result<FramesHttpResponse, SdkError>>,
{
    FramesRetrier::new(policy).fetch(&request, transport).await
}

/// 解析 `/frames` 响应体（同一帧编码）。
pub fn parse_frames_response(
    bytes: &[u8],
    cached_schema_hash: Option<SchemaHash>,
) -> Result<FrameStream, SdkError> {
    let mut decoder = FrameDecoder::new();
    decoder.push(bytes);

    let mut stream = FrameStream::default();
    let mut expected_frame_index = 0u64;
    let mut schema_frames = 0usize;
    let mut data_frames = 0usize;
    let mut end_frames = 0usize;

    while let Some(raw) = decoder
        .next_frame()
        .map_err(|error| SdkError::from_protocol(error, ErrorContext::default()))?
    {
        raw.verify_crc().map_err(|error| {
            SdkError::from_protocol(
                error,
                ErrorContext::default()
                    .with_frame(raw.header.frame_index, raw.header.row_offset)
                    .with_frame_rows(u64::from(raw.header.row_count)),
            )
        })?;

        match FrameType::from_u16(raw.header.frame_type) {
            Some(FrameType::Schema) => {
                schema_frames += 1;
                if schema_frames > 1 {
                    return Err(protocol_order(
                        "more than one SCHEMA frame in /frames response",
                    ));
                }
                let (_, body) = decode_payload(&raw.payload).map_err(map_protocol)?;
                let schema_body = decode_schema_body(&body).map_err(map_protocol)?;
                let schema = SchemaHandle::from_ipc(&schema_body.schema_message)?;
                stream.schema = Some(schema);
            }
            Some(FrameType::Data) => {
                data_frames += 1;
                if data_frames > 1 {
                    return Err(SdkError::new(
                        ErrorCode::FrameOrderViolation,
                        "more than one DATA frame in /frames response",
                    ));
                }
                if raw.header.frame_index != expected_frame_index {
                    return Err(SdkError::new(
                        ErrorCode::FrameOrderViolation,
                        format!(
                            "DATA frame_index {} != expected {}",
                            raw.header.frame_index, expected_frame_index
                        ),
                    )
                    .with_context(
                        ErrorContext::default()
                            .with_frame(raw.header.frame_index, raw.header.row_offset),
                    ));
                }
                expected_frame_index += 1;

                let (prefix, body) = decode_payload(&raw.payload).map_err(map_protocol)?;
                if let Some(cached) = cached_schema_hash {
                    if prefix.schema_hash != 0 && prefix.schema_hash != cached.0 {
                        return Err(SdkError::new(
                            ErrorCode::SchemaHashMismatch,
                            format!(
                                "DATA schema_hash {:016x} != cached {:016x}",
                                prefix.schema_hash, cached.0
                            ),
                        )
                        .with_context(
                            ErrorContext::default()
                                .with_frame(raw.header.frame_index, raw.header.row_offset),
                        ));
                    }
                }
                stream.frames.push(WireFrame {
                    header: to_sdk_header(&raw.header)?,
                    body,
                });
            }
            Some(FrameType::Error) => {
                let (_, body) = decode_payload(&raw.payload).map_err(map_protocol)?;
                let error: ErrorBody = serde_json::from_slice(&body).map_err(|error| {
                    SdkError::new(ErrorCode::DecodeArrowFailed, error.to_string())
                })?;
                return Err(SdkError::from_wire(error.code, error.message));
            }
            Some(FrameType::End) => {
                end_frames += 1;
                if end_frames > 1 {
                    return Err(protocol_order(
                        "more than one END frame in /frames response",
                    ));
                }
                let (_, body) = decode_payload(&raw.payload).map_err(map_protocol)?;
                let end: EndBody = serde_json::from_slice(&body).map_err(|error| {
                    SdkError::new(ErrorCode::DecodeArrowFailed, error.to_string())
                })?;
                stream.rows_total = Some(end.rows_total);
                stream.end = Some(end);
            }
            Some(FrameType::Heartbeat) => {
                // /frames 不发心跳；出现即忽略，不打断解析。
            }
            None => {
                // 保留类型（>= 6）：已校验 crc，按 ADR 跳过。
            }
        }
    }

    // 协议不变量：DATA 不得为 0 行；END 最多 1 个，且与帧数一致。
    for frame in &stream.frames {
        if frame.header.row_count == 0 {
            return Err(SdkError::new(
                ErrorCode::FrameRowCountInvalid,
                "DATA frame row_count must be >= 1",
            ));
        }
    }
    if data_frames == 0 && end_frames == 0 {
        return Err(SdkError::new(
            ErrorCode::FrameIncomplete,
            "response has neither DATA nor END frame",
        ));
    }
    Ok(stream)
}

/// 一帧（已解压正文）与原始帧头。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WireFrame {
    pub header: FrameHeader,
    /// 解压后的正文；DATA 帧为 `[DictionaryBatch...][RecordBatch]`。
    pub body: Vec<u8>,
}

/// `/frames` 解析结果。
#[derive(Debug, Clone, Default)]
pub struct FrameStream {
    pub schema: Option<SchemaHandle>,
    pub frames: Vec<WireFrame>,
    pub end: Option<EndBody>,
    pub rows_total: Option<u64>,
}

impl FrameStream {
    pub fn data_frames(&self) -> usize {
        self.frames.len()
    }

    pub fn data_body(&self) -> Option<&[u8]> {
        self.frames.first().map(|frame| frame.body.as_slice())
    }

    /// 解出 DATA 帧的 `RecordBatch`（实现 A：用本响应的 SCHEMA 或外层缓存 message）。
    pub fn decode_record_batch(
        &self,
        schema_message: &[u8],
    ) -> Result<Option<RecordBatch>, SdkError> {
        let Some(frame) = self.frames.first() else {
            return Ok(None);
        };
        let Some(schema) = &self.schema else {
            return Err(SdkError::new(
                ErrorCode::DecodeDictionaryMissing,
                "response omitted SCHEMA frame; pass a cached schema message",
            ));
        };
        let batch = decode_data_payload(&frame.body, schema_message, schema.schema())
            .map_err(map_protocol)?;
        Ok(Some(batch))
    }
}

fn validate_frame_rows(frame_rows: u32) -> Result<(), SdkError> {
    if !(MIN_FRAME_ROWS..=MAX_FRAME_ROWS).contains(&frame_rows) {
        return Err(SdkError::new(
            ErrorCode::FrameRowCountInvalid,
            format!("frame_rows {frame_rows} outside [500, 4000]"),
        ));
    }
    Ok(())
}

/// 最小百分号编码：只保留 RFC 3986 unreserved 字符。
fn encode_path_segment(value: &str) -> Result<String, SdkError> {
    if value.is_empty() {
        return Err(SdkError::new(
            ErrorCode::NetHttpStatus,
            "dataset key must not be empty",
        ));
    }
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    Ok(out)
}

fn protocol_order(detail: &str) -> SdkError {
    SdkError::new(ErrorCode::FrameOrderViolation, detail)
}

fn map_protocol(error: ProtocolError) -> SdkError {
    SdkError::from_protocol(error, ErrorContext::default())
}

/// 把协议层帧头转成 SDK 结构（补回 magic 字段）。
fn to_sdk_header(header: &speedteam_protocol::FrameHeader) -> Result<FrameHeader, SdkError> {
    let frame_type = FrameType::from_u16(header.frame_type).ok_or_else(|| {
        SdkError::new(
            ErrorCode::FrameUnknownType,
            format!("reserved frame type {}", header.frame_type),
        )
    })?;
    Ok(FrameHeader {
        magic: MAGIC_BYTES,
        version: header.version,
        frame_type,
        frame_index: header.frame_index,
        row_offset: header.row_offset,
        row_count: header.row_count,
        payload_len: header.payload_len,
        crc32: header.crc32,
    })
}

#[cfg(test)]
mod tests {
    use arrow::array::{ArrayRef, Int32Array, StringArray};
    use arrow::datatypes::{DataType, Field, Schema};
    use arrow::record_batch::RecordBatch;
    use speedteam_protocol::{
        build_codec_schema, encode_data_frame, encode_end_frame, encode_schema_frame, plan_profile,
        ProfileConfig,
    };
    use std::sync::Arc;

    use super::*;

    fn frames_body(offset: u64, rows: i32, include_schema: bool) -> Vec<u8> {
        let logical = Arc::new(Schema::new(vec![
            Field::new("id", DataType::Int32, false),
            Field::new("region", DataType::Utf8, true),
        ]));
        let batch = RecordBatch::try_new(
            logical.clone(),
            vec![
                Arc::new(Int32Array::from_iter_values(0..rows)) as ArrayRef,
                Arc::new(StringArray::from_iter_values((0..rows).map(|_| "cn-east"))) as ArrayRef,
            ],
        )
        .unwrap();
        let profile = plan_profile(&batch, &ProfileConfig::default());
        let physical = build_codec_schema(&logical, 1, &profile).unwrap();
        let schema_message = speedteam_protocol::encode_schema_message(&physical).unwrap();
        let hash = speedteam_protocol::schema_hash(&schema_message).0;

        let mut body = Vec::new();
        if include_schema {
            body.extend_from_slice(&encode_schema_frame(&schema_message, None, hash).unwrap());
        }
        body.extend_from_slice(&encode_data_frame(&batch, &profile, hash, 0, offset).unwrap());
        body.extend_from_slice(
            &encode_end_frame(
                &EndBody::new(10_000, 1, speedteam_protocol::EndReason::Complete),
                hash,
            )
            .unwrap(),
        );
        body
    }

    #[test]
    fn parses_schema_data_and_end() {
        let bytes = frames_body(2_000, 500, true);
        let stream = parse_frames_response(&bytes, None).unwrap();
        assert!(stream.schema.is_some());
        assert_eq!(stream.data_frames(), 1);
        assert_eq!(stream.frames[0].header.frame_index, 0);
        assert_eq!(stream.frames[0].header.row_offset, 2_000);
        assert_eq!(stream.frames[0].header.row_count, 500);
        assert_eq!(stream.end.as_ref().unwrap().rows_total, 10_000);

        let schema = stream.schema.as_ref().unwrap();
        let batch = stream
            .decode_record_batch(schema.schema_message())
            .unwrap()
            .unwrap();
        assert_eq!(batch.num_rows(), 500);
        assert_eq!(batch.num_columns(), 2);
    }

    #[test]
    fn hash_hit_omits_schema_frame() {
        let first = frames_body(0, 10, true);
        let cached = parse_frames_response(&first, None).unwrap().schema.unwrap();
        let second = frames_body(10, 10, false);
        let stream = parse_frames_response(&second, Some(cached.schema_hash())).unwrap();
        assert!(stream.schema.is_none());
        assert_eq!(stream.data_frames(), 1);
    }

    #[test]
    fn detects_cached_hash_mismatch() {
        let bytes = frames_body(0, 10, false);
        let error = parse_frames_response(&bytes, Some(SchemaHash(0xdead_beef))).unwrap_err();
        assert_eq!(error.code, ErrorCode::SchemaHashMismatch);
    }

    #[test]
    fn missing_schema_without_cache_is_dictionary_missing() {
        // 响应省略 SCHEMA，调用方也没有可用 schema message：无法建字典 → SCS-DECODE-003。
        let bytes = frames_body(0, 10, false);
        let stream = parse_frames_response(&bytes, None).unwrap();
        assert!(stream.schema.is_none());
        let error = stream.decode_record_batch(&[]).unwrap_err();
        assert_eq!(error.code, ErrorCode::DecodeDictionaryMissing);
        assert_eq!(error.code.as_str(), "SCS-DECODE-003");
    }

    #[test]
    fn empty_range_returns_end_only() {
        let logical = Arc::new(Schema::new(vec![Field::new("id", DataType::Int32, true)]));
        let batch = RecordBatch::try_new(
            logical.clone(),
            vec![Arc::new(Int32Array::from_iter_values(0..4)) as ArrayRef],
        )
        .unwrap();
        let profile = plan_profile(&batch, &ProfileConfig::default());
        let physical = build_codec_schema(&logical, 1, &profile).unwrap();
        let message = speedteam_protocol::encode_schema_message(&physical).unwrap();
        let hash = speedteam_protocol::schema_hash(&message).0;
        let mut body = encode_schema_frame(&message, None, hash).unwrap();
        body.extend_from_slice(
            &encode_end_frame(
                &EndBody::new(4, 0, speedteam_protocol::EndReason::Complete),
                hash,
            )
            .unwrap(),
        );
        let stream = parse_frames_response(&body, None).unwrap();
        assert_eq!(stream.data_frames(), 0);
        assert_eq!(stream.rows_total, Some(4));
    }

    #[test]
    fn url_and_frame_rows_are_validated() {
        let request = FramesRequest::new("http://localhost:18088/", "sales", 2_000)
            .with_frame_rows(1_000)
            .with_cached_schema_hash(Some(SchemaHash(0x81e9_4ef2_f08c_383e)));
        assert_eq!(
            request.url().unwrap(),
            "http://localhost:18088/api/v2/datasets/sales/frames?offset=2000&frame_rows=1000"
        );
        assert_eq!(
            request.headers(),
            vec![
                (
                    "Accept".to_string(),
                    "application/vnd.speedteam.arrow-stream;v=1".to_string()
                ),
                (
                    "X-Speedteam-Schema-Hash".to_string(),
                    "81e94ef2f08c383e".to_string()
                ),
            ]
        );
        let error = FramesRequest::new("", "sales", 0)
            .with_frame_rows(4_001)
            .url()
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::FrameRowCountInvalid);
    }

    #[tokio::test]
    async fn retrier_retries_once_and_tracks_frame_key() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;

        let calls = Arc::new(AtomicUsize::new(0));
        let body = frames_body(0, 10, true);
        let mut retrier = FramesRetrier::new(RetryPolicy::default());
        let counter = Arc::clone(&calls);
        let good = body.clone();
        let result = retrier
            .fetch(
                &FramesRequest::new("http://x", "sales", 0),
                move |_request| {
                    let counter = Arc::clone(&counter);
                    let good = good.clone();
                    async move {
                        let attempt = counter.fetch_add(1, Ordering::SeqCst) + 1;
                        if attempt == 1 {
                            Ok(FramesHttpResponse {
                                status: 503,
                                body: Vec::new(),
                            })
                        } else {
                            Ok(FramesHttpResponse {
                                status: 200,
                                body: good,
                            })
                        }
                    }
                },
            )
            .await
            .unwrap();

        assert_eq!(calls.load(Ordering::SeqCst), 2);
        assert_eq!(result.data_frames(), 1);
        let state = retrier.state();
        assert_eq!(state.global_retries, 1);
        assert_eq!(state.frame_attempts_for("0000000000000000:0:0"), 1);
    }

    #[tokio::test]
    async fn retrier_exhausts_shared_budget_across_pages() {
        let mut retrier = FramesRetrier::new(RetryPolicy::new(1, 3));
        for page in 0..2u64 {
            let error = retrier
                .fetch(
                    &FramesRequest::new("http://x", "sales", page * 500),
                    |_request| async {
                        Ok(FramesHttpResponse {
                            status: 500,
                            body: Vec::new(),
                        })
                    },
                )
                .await
                .unwrap_err();
            assert!(!error.degraded, "预算未耗尽时不应直接降级");
        }
        assert_eq!(retrier.state().global_retries, 2);

        // 第三次重试把预算用满；紧接着的失败应进入 JSON 降级状态。
        let error = retrier
            .fetch(
                &FramesRequest::new("http://x", "sales", 1_000),
                |_request| async {
                    Ok(FramesHttpResponse {
                        status: 503,
                        body: Vec::new(),
                    })
                },
            )
            .await
            .unwrap_err();
        assert!(error.degraded, "整表预算耗尽后应进入 JSON 降级状态");
        assert!(error.state.exhausted());
        assert_eq!(error.state.global_retries, 3);
    }

    #[tokio::test]
    async fn retrier_does_not_retry_4xx() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;

        let calls = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&calls);
        let mut retrier = FramesRetrier::new(RetryPolicy::default());
        let error = retrier
            .fetch(
                &FramesRequest::new("http://x", "sales", 0),
                move |_request| {
                    let counter = Arc::clone(&counter);
                    async move {
                        counter.fetch_add(1, Ordering::SeqCst);
                        Ok(FramesHttpResponse {
                            status: 404,
                            body: Vec::new(),
                        })
                    }
                },
            )
            .await
            .unwrap_err();

        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert!(!error.degraded);
        assert_eq!(error.state.global_retries, 0);
        assert_eq!(error.error.code, ErrorCode::NetHttpStatus);
    }

    #[tokio::test]
    async fn retrier_retries_connection_interruption() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;

        let calls = Arc::new(AtomicUsize::new(0));
        let body = frames_body(0, 10, true);
        let counter = Arc::clone(&calls);
        let good = body.clone();
        let mut retrier = FramesRetrier::new(RetryPolicy::default());
        let result = retrier
            .fetch(
                &FramesRequest::new("http://x", "sales", 0),
                move |_request| {
                    let counter = Arc::clone(&counter);
                    let good = good.clone();
                    async move {
                        let attempt = counter.fetch_add(1, Ordering::SeqCst) + 1;
                        if attempt == 1 {
                            Err(SdkError::new(
                                ErrorCode::NetStreamClosed,
                                "connection reset",
                            ))
                        } else {
                            Ok(FramesHttpResponse {
                                status: 200,
                                body: good,
                            })
                        }
                    }
                },
            )
            .await
            .unwrap();
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        assert_eq!(result.data_frames(), 1);
        assert_eq!(retrier.state().global_retries, 1);
    }
}

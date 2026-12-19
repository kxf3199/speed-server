//! 控制消息：错误码 / 错误体 / 结束体（ADR-0001 v1.3.1 §3.6）。
//!
//! 三个通道互不混用：
//! - 客户端本地判定：不发 ERROR 帧；
//! - 服务端流内 ERROR 帧：只允许 `DATASET_READ_ERROR` / `SERVER_SHUTDOWN` / `INTERNAL_ERROR`；
//! - 开流前 HTTP：400 / 404 / 409 / 503（内部异常 500）。

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// 错误码所属通道（`SCHEMA_VERSION_UNSUPPORTED` 同时出现在客户端本地与 409）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorChannel {
    ClientLocal,
    StreamFrame,
    Http,
}

/// 全量错误码真源，TS 侧由 ts-rs 生成。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ErrorCode {
    // ---- A. 客户端本地判定 ----
    ProtocolVersionUnsupported,
    CodecProfileUnsupported,
    SchemaVersionUnsupported,
    SchemaHashMismatch,
    FrameTooLarge,
    ChecksumMismatch,
    FrameOrderViolation,
    DecompressError,
    ProtocolError,

    // ---- B. 服务端流内 ERROR 帧 ----
    DatasetReadError,
    ServerShutdown,
    InternalError,

    // ---- C. 开流前 HTTP ----
    InvalidQuery,
    DatasetNotFound,
    DatasetUnavailable,
}

impl ErrorCode {
    pub const ALL: [ErrorCode; 15] = [
        ErrorCode::ProtocolVersionUnsupported,
        ErrorCode::CodecProfileUnsupported,
        ErrorCode::SchemaVersionUnsupported,
        ErrorCode::SchemaHashMismatch,
        ErrorCode::FrameTooLarge,
        ErrorCode::ChecksumMismatch,
        ErrorCode::FrameOrderViolation,
        ErrorCode::DecompressError,
        ErrorCode::ProtocolError,
        ErrorCode::DatasetReadError,
        ErrorCode::ServerShutdown,
        ErrorCode::InternalError,
        ErrorCode::InvalidQuery,
        ErrorCode::DatasetNotFound,
        ErrorCode::DatasetUnavailable,
    ];

    pub const fn channel(self) -> ErrorChannel {
        match self {
            Self::ProtocolVersionUnsupported
            | Self::CodecProfileUnsupported
            | Self::SchemaVersionUnsupported
            | Self::SchemaHashMismatch
            | Self::FrameTooLarge
            | Self::ChecksumMismatch
            | Self::FrameOrderViolation
            | Self::DecompressError
            | Self::ProtocolError => ErrorChannel::ClientLocal,
            Self::DatasetReadError | Self::ServerShutdown | Self::InternalError => {
                ErrorChannel::StreamFrame
            }
            Self::InvalidQuery | Self::DatasetNotFound | Self::DatasetUnavailable => {
                ErrorChannel::Http
            }
        }
    }

    /// 开流前 HTTP 状态码；非 HTTP 通道返回 `None`。
    ///
    /// `INTERNAL_ERROR` 既是流内错误码，也可在未开流时映射 500。
    /// `SCHEMA_VERSION_UNSUPPORTED` 既是客户端本地码，也可在协商失败时映射 409。
    pub const fn http_status(self) -> Option<u16> {
        match self {
            Self::InvalidQuery => Some(400),
            Self::DatasetNotFound => Some(404),
            Self::SchemaVersionUnsupported => Some(409),
            Self::DatasetUnavailable => Some(503),
            Self::InternalError => Some(500),
            _ => None,
        }
    }

    /// 服务端是否允许把该码写进 ERROR 帧。
    pub const fn is_stream_emittable(self) -> bool {
        matches!(
            self,
            Self::DatasetReadError | Self::ServerShutdown | Self::InternalError
        )
    }

    pub const fn is_retryable(self) -> bool {
        matches!(self, Self::ServerShutdown)
    }

    /// 线上字符串值，与 serde 序列化结果一致。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ProtocolVersionUnsupported => "PROTOCOL_VERSION_UNSUPPORTED",
            Self::CodecProfileUnsupported => "CODEC_PROFILE_UNSUPPORTED",
            Self::SchemaVersionUnsupported => "SCHEMA_VERSION_UNSUPPORTED",
            Self::SchemaHashMismatch => "SCHEMA_HASH_MISMATCH",
            Self::FrameTooLarge => "FRAME_TOO_LARGE",
            Self::ChecksumMismatch => "CHECKSUM_MISMATCH",
            Self::FrameOrderViolation => "FRAME_ORDER_VIOLATION",
            Self::DecompressError => "DECOMPRESS_ERROR",
            Self::ProtocolError => "PROTOCOL_ERROR",
            Self::DatasetReadError => "DATASET_READ_ERROR",
            Self::ServerShutdown => "SERVER_SHUTDOWN",
            Self::InternalError => "INTERNAL_ERROR",
            Self::InvalidQuery => "INVALID_QUERY",
            Self::DatasetNotFound => "DATASET_NOT_FOUND",
            Self::DatasetUnavailable => "DATASET_UNAVAILABLE",
        }
    }
}

impl std::fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// 开流前 HTTP 错误体与 ERROR 帧载荷共用的 JSON 结构。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ErrorBody {
    pub code: ErrorCode,
    pub message: String,
    pub retryable: bool,
    pub dataset: String,
    pub detail: Option<String>,
}

impl ErrorBody {
    pub fn new(code: ErrorCode, message: impl Into<String>, dataset: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            retryable: code.is_retryable(),
            dataset: dataset.into(),
            detail: None,
        }
    }

    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }
}

/// END 帧结束原因；客户端主动 abort 不发 END。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum EndReason {
    Complete,
    RowLimit,
    ServerShutdown,
    Error,
}

impl EndReason {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Complete => "complete",
            Self::RowLimit => "row_limit",
            Self::ServerShutdown => "server_shutdown",
            Self::Error => "error",
        }
    }
}

/// END 帧载荷。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct EndBody {
    #[ts(type = "number")]
    pub rows_total: u64,
    #[ts(type = "number")]
    pub frames_sent: u64,
    pub reason: EndReason,
}

impl EndBody {
    pub const fn new(rows_total: u64, frames_sent: u64, reason: EndReason) -> Self {
        Self {
            rows_total,
            frames_sent,
            reason,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_code_serializes_screaming_snake_case() {
        for code in ErrorCode::ALL {
            assert_eq!(
                serde_json::to_string(&code).unwrap(),
                format!("\"{}\"", code.as_str())
            );
        }
    }

    #[test]
    fn http_statuses_match_contract() {
        assert_eq!(ErrorCode::InvalidQuery.http_status(), Some(400));
        assert_eq!(ErrorCode::DatasetNotFound.http_status(), Some(404));
        assert_eq!(ErrorCode::SchemaVersionUnsupported.http_status(), Some(409));
        assert_eq!(ErrorCode::DatasetUnavailable.http_status(), Some(503));
        assert_eq!(ErrorCode::InternalError.http_status(), Some(500));
        assert_eq!(ErrorCode::ChecksumMismatch.http_status(), None);
        assert_eq!(ErrorCode::DatasetReadError.http_status(), None);
    }

    #[test]
    fn only_three_codes_may_be_emitted_in_error_frame() {
        let emittable: Vec<&str> = ErrorCode::ALL
            .into_iter()
            .filter(|code| code.is_stream_emittable())
            .map(|code| code.as_str())
            .collect();
        assert_eq!(
            emittable,
            vec!["DATASET_READ_ERROR", "SERVER_SHUTDOWN", "INTERNAL_ERROR"]
        );
        assert!(ErrorCode::ServerShutdown.is_retryable());
        assert!(!ErrorCode::DatasetReadError.is_retryable());
    }

    #[test]
    fn client_local_codes_never_map_to_http_by_default() {
        for code in [
            ErrorCode::ProtocolVersionUnsupported,
            ErrorCode::CodecProfileUnsupported,
            ErrorCode::SchemaHashMismatch,
            ErrorCode::FrameTooLarge,
            ErrorCode::ChecksumMismatch,
            ErrorCode::FrameOrderViolation,
            ErrorCode::DecompressError,
            ErrorCode::ProtocolError,
        ] {
            assert_eq!(code.channel(), ErrorChannel::ClientLocal);
            assert_eq!(code.http_status(), None);
            assert!(!code.is_stream_emittable());
        }
        // 双通道：客户端本地判定 + 开流前 409。
        assert_eq!(
            ErrorCode::SchemaVersionUnsupported.channel(),
            ErrorChannel::ClientLocal
        );
        assert_eq!(ErrorCode::SchemaVersionUnsupported.http_status(), Some(409));
    }

    #[test]
    fn error_body_roundtrip_camel_case() {
        let body = ErrorBody::new(ErrorCode::DatasetReadError, "read failed", "sales")
            .with_detail("row group 3");
        let json = serde_json::to_string(&body).unwrap();
        assert_eq!(
            json,
            r#"{"code":"DATASET_READ_ERROR","message":"read failed","retryable":false,"dataset":"sales","detail":"row group 3"}"#
        );
        let decoded: ErrorBody = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, body);
    }

    #[test]
    fn error_body_accepts_missing_detail() {
        let json =
            r#"{"code":"INVALID_QUERY","message":"bad from","retryable":false,"dataset":"sales"}"#;
        let body: ErrorBody = serde_json::from_str(json).unwrap();
        assert_eq!(body.detail, None);
        assert!(serde_json::to_string(&body)
            .unwrap()
            .contains("\"detail\":null"));
    }

    #[test]
    fn end_body_reasons_are_stable() {
        let body = EndBody::new(5_000_000, 2_501, EndReason::Complete);
        assert_eq!(
            serde_json::to_string(&body).unwrap(),
            r#"{"rowsTotal":5000000,"framesSent":2501,"reason":"complete"}"#
        );
        assert_eq!(EndReason::RowLimit.as_str(), "row_limit");
        assert_eq!(EndReason::ServerShutdown.as_str(), "server_shutdown");
        assert_eq!(EndReason::Error.as_str(), "error");
        let decoded: EndBody =
            serde_json::from_str(r#"{"rowsTotal":1,"framesSent":0,"reason":"server_shutdown"}"#)
                .unwrap();
        assert_eq!(decoded.reason, EndReason::ServerShutdown);
    }
}

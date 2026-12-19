//! 控制消息：错误码 / 错误体 / 结束体。
//!
//! 错误码分三通道（ADR-0001 v1.1 定稿口径）：
//! - HTTP（开流前）：400 / 404 / 409 / 503；
//! - ERROR 帧（开流后）：服务端只允许 `DATASET_READ_ERROR` / `SERVER_SHUTDOWN` /
//!   `INTERNAL_ERROR` 三个码；
//! - 客户端本地：`CODEC_PROFILE_UNSUPPORTED` 等，永不上线传输。

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// 错误码所属通道。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorChannel {
    /// 开流前 HTTP 状态码 + JSON 错误体。
    Http,
    /// 开流后的 ERROR 帧载荷。
    StreamFrame,
    /// 客户端本地判定，不经过网络。
    ClientLocal,
    /// 仅服务端日志，不计入错误率。
    ServerLog,
}

/// 全量错误码真源，TS 侧由 ts-rs 生成，禁止手写第二份。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ErrorCode {
    // ---- HTTP 通道（开流前）----
    InvalidRequest,
    DatasetNotFound,
    StreamConflict,
    StreamDisabled,

    // ---- ERROR 帧通道（开流后，仅这三个）----
    DatasetReadError,
    ServerShutdown,
    InternalError,

    // ---- 客户端本地 ----
    CodecProfileUnsupported,
    SchemaVersionUnsupported,
    SchemaMismatch,
    CrcMismatch,
    FrameTooLarge,
    FirstFrameTimeout,

    // ---- 服务端日志 ----
    ClientAborted,
}

impl ErrorCode {
    pub const fn channel(self) -> ErrorChannel {
        match self {
            Self::InvalidRequest
            | Self::DatasetNotFound
            | Self::StreamConflict
            | Self::StreamDisabled => ErrorChannel::Http,
            Self::DatasetReadError | Self::ServerShutdown | Self::InternalError => {
                ErrorChannel::StreamFrame
            }
            Self::CodecProfileUnsupported
            | Self::SchemaVersionUnsupported
            | Self::SchemaMismatch
            | Self::CrcMismatch
            | Self::FrameTooLarge
            | Self::FirstFrameTimeout => ErrorChannel::ClientLocal,
            Self::ClientAborted => ErrorChannel::ServerLog,
        }
    }

    /// HTTP 通道的状态码映射；非 HTTP 通道返回 `None`。
    pub const fn http_status(self) -> Option<u16> {
        match self {
            Self::InvalidRequest => Some(400),
            Self::DatasetNotFound => Some(404),
            Self::StreamConflict => Some(409),
            Self::StreamDisabled => Some(503),
            _ => None,
        }
    }

    /// 服务端是否允许把该码写进 ERROR 帧（三通道隔离的硬约束）。
    pub const fn is_stream_emittable(self) -> bool {
        matches!(self.channel(), ErrorChannel::StreamFrame)
    }

    pub const fn is_retryable(self) -> bool {
        matches!(self, Self::ServerShutdown | Self::DatasetReadError)
    }

    /// 线上字符串值，与 serde 序列化结果一致。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InvalidRequest => "INVALID_REQUEST",
            Self::DatasetNotFound => "DATASET_NOT_FOUND",
            Self::StreamConflict => "STREAM_CONFLICT",
            Self::StreamDisabled => "STREAM_DISABLED",
            Self::DatasetReadError => "DATASET_READ_ERROR",
            Self::ServerShutdown => "SERVER_SHUTDOWN",
            Self::InternalError => "INTERNAL_ERROR",
            Self::CodecProfileUnsupported => "CODEC_PROFILE_UNSUPPORTED",
            Self::SchemaVersionUnsupported => "SCHEMA_VERSION_UNSUPPORTED",
            Self::SchemaMismatch => "SCHEMA_MISMATCH",
            Self::CrcMismatch => "CRC_MISMATCH",
            Self::FrameTooLarge => "FRAME_TOO_LARGE",
            Self::FirstFrameTimeout => "FIRST_FRAME_TIMEOUT",
            Self::ClientAborted => "CLIENT_ABORTED",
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

/// END 帧的结束原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum EndReason {
    Eof,
    ClientAbort,
    Error,
}

impl EndReason {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Eof => "eof",
            Self::ClientAbort => "client_abort",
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
        for code in [
            ErrorCode::InvalidRequest,
            ErrorCode::DatasetReadError,
            ErrorCode::ServerShutdown,
            ErrorCode::CodecProfileUnsupported,
            ErrorCode::ClientAborted,
        ] {
            let json = serde_json::to_string(&code).unwrap();
            assert_eq!(json, format!("\"{}\"", code.as_str()));
        }
    }

    #[test]
    fn http_channel_statuses_match_contract() {
        let http_codes: Vec<(ErrorCode, u16)> = [
            ErrorCode::InvalidRequest,
            ErrorCode::DatasetNotFound,
            ErrorCode::StreamConflict,
            ErrorCode::StreamDisabled,
        ]
        .into_iter()
        .map(|code| (code, code.http_status().expect("http code")))
        .collect();
        assert_eq!(
            http_codes,
            vec![
                (ErrorCode::InvalidRequest, 400),
                (ErrorCode::DatasetNotFound, 404),
                (ErrorCode::StreamConflict, 409),
                (ErrorCode::StreamDisabled, 503),
            ]
        );
        assert_eq!(ErrorCode::InternalError.http_status(), None);
    }

    #[test]
    fn only_three_codes_may_be_emitted_in_error_frame() {
        let emittable: Vec<&str> = [
            ErrorCode::InvalidRequest,
            ErrorCode::DatasetNotFound,
            ErrorCode::StreamConflict,
            ErrorCode::StreamDisabled,
            ErrorCode::DatasetReadError,
            ErrorCode::ServerShutdown,
            ErrorCode::InternalError,
            ErrorCode::CodecProfileUnsupported,
            ErrorCode::SchemaVersionUnsupported,
            ErrorCode::SchemaMismatch,
            ErrorCode::CrcMismatch,
            ErrorCode::FrameTooLarge,
            ErrorCode::FirstFrameTimeout,
            ErrorCode::ClientAborted,
        ]
        .into_iter()
        .filter(|code| code.is_stream_emittable())
        .map(|code| code.as_str())
        .collect();
        assert_eq!(
            emittable,
            vec!["DATASET_READ_ERROR", "SERVER_SHUTDOWN", "INTERNAL_ERROR"]
        );
    }

    #[test]
    fn client_local_codes_are_never_http_or_stream() {
        for code in [
            ErrorCode::CodecProfileUnsupported,
            ErrorCode::SchemaVersionUnsupported,
            ErrorCode::SchemaMismatch,
            ErrorCode::CrcMismatch,
            ErrorCode::FrameTooLarge,
            ErrorCode::FirstFrameTimeout,
        ] {
            assert_eq!(code.channel(), ErrorChannel::ClientLocal);
            assert_eq!(code.http_status(), None);
            assert!(!code.is_stream_emittable());
        }
        assert_eq!(ErrorCode::ClientAborted.channel(), ErrorChannel::ServerLog);
    }

    #[test]
    fn error_body_roundtrip_camel_case() {
        let body = ErrorBody::new(ErrorCode::DatasetReadError, "read failed", "sales")
            .with_detail("row group 3")
            .clone();
        let json = serde_json::to_string(&body).unwrap();
        assert_eq!(
            json,
            r#"{"code":"DATASET_READ_ERROR","message":"read failed","retryable":true,"dataset":"sales","detail":"row group 3"}"#
        );
        let decoded: ErrorBody = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, body);
    }

    #[test]
    fn error_body_accepts_missing_detail() {
        let json = r#"{"code":"INVALID_REQUEST","message":"bad from","retryable":false,"dataset":"sales"}"#;
        let body: ErrorBody = serde_json::from_str(json).unwrap();
        assert_eq!(body.detail, None);
        assert!(!body.retryable);
        // 无 detail 时序列化为 null，便于前端统一判空。
        assert!(serde_json::to_string(&body)
            .unwrap()
            .contains("\"detail\":null"));
    }

    #[test]
    fn end_body_roundtrip_and_reason_values() {
        let body = EndBody::new(5_000_000, 2_501, EndReason::Eof);
        let json = serde_json::to_string(&body).unwrap();
        assert_eq!(
            json,
            r#"{"rowsTotal":5000000,"framesSent":2501,"reason":"eof"}"#
        );
        assert_eq!(EndReason::ClientAbort.as_str(), "client_abort");
        assert_eq!(EndReason::Error.as_str(), "error");
    }
}

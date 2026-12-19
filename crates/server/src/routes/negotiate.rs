//! 开流前的协商与参数校验骨架（不含帧体写出）。
//!
//! 固化定稿口径中与 HTTP 层相关、且不依赖 SCHEMA/DATA 编码的部分：
//! - `X-Speedteam-*` 响应头常量（/stream 与 /frames 共用，`rows_total` 走响应头）；
//! - `Accept` 协商；
//! - `frame_rows` / `offset` 校验与错误码映射（400 / 404 / 409 / 503）。

use speedteam_dataset::{FramePlanner, PlannerError, DEFAULT_FRAME_ROWS};
use speedteam_protocol::ErrorCode;

/// 流媒体类型（不含版本参数）。
pub const STREAM_MEDIA_TYPE: &str = "application/vnd.speedteam.arrow-stream";
/// 完整 `Content-Type`。
pub const STREAM_CONTENT_TYPE: &str = "application/vnd.speedteam.arrow-stream;v=1";

pub const HEADER_SCHEMA_VERSION: &str = "X-Speedteam-Schema-Version";
pub const HEADER_SCHEMA_HASH: &str = "X-Speedteam-Schema-Hash";
pub const HEADER_FRAME_ROWS: &str = "X-Speedteam-Frame-Rows";
/// 总行数走响应头，客户端不等待 END 帧。
pub const HEADER_ROWS_TOTAL: &str = "X-Speedteam-Rows-Total";

/// `Accept` 是否精确声明 v=1 的流媒体类型。
///
/// 口径：媒体类型必须匹配且 `v=1`；缺失版本参数视为不匹配（回退到非流式通道）。
pub fn accepts_stream(accept: Option<&str>) -> bool {
    let Some(accept) = accept else {
        return false;
    };
    accept.split(',').any(|part| {
        let mut segments = part.split(';').map(str::trim);
        let media_ok = segments
            .next()
            .is_some_and(|media| media.eq_ignore_ascii_case(STREAM_MEDIA_TYPE));
        media_ok
            && segments.any(|param| {
                param.split_once('=').is_some_and(|(key, value)| {
                    key.trim().eq_ignore_ascii_case("v") && value.trim() == "1"
                })
            })
    })
}

/// `/frames` 的 `frame_rows` 校验：范围 [500, 4000]，缺省 2,000。
pub fn validate_frame_rows(raw: Option<usize>) -> Result<usize, ErrorCode> {
    let rows = raw.unwrap_or(DEFAULT_FRAME_ROWS);
    FramePlanner::new(rows)
        .map(|planner| planner.frame_rows())
        .map_err(|error| match error {
            PlannerError::FrameRowsOutOfRange(_) => ErrorCode::InvalidQuery,
        })
}

/// `/frames` 的 `offset` 为必填。
pub fn validate_offset(raw: Option<u64>) -> Result<u64, ErrorCode> {
    raw.ok_or(ErrorCode::InvalidQuery)
}

/// HTTP 通道错误码 → 状态码；非 HTTP 通道不应出现在响应状态行。
pub fn http_status(code: ErrorCode) -> Option<u16> {
    code.http_status()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_stream_requires_media_type_and_v1() {
        assert!(accepts_stream(Some(STREAM_CONTENT_TYPE)));
        assert!(accepts_stream(Some(
            "text/html, application/vnd.speedteam.arrow-stream;v=1"
        )));
        assert!(accepts_stream(Some(
            "application/vnd.speedteam.arrow-stream; V = 1"
        )));
        assert!(!accepts_stream(None));
        assert!(!accepts_stream(Some("application/json")));
        assert!(!accepts_stream(Some(STREAM_MEDIA_TYPE)));
        assert!(!accepts_stream(Some(
            "application/vnd.speedteam.arrow-stream;v=2"
        )));
    }

    #[test]
    fn frame_rows_range_is_enforced() {
        assert_eq!(validate_frame_rows(None).unwrap(), 2_000);
        assert_eq!(validate_frame_rows(Some(500)).unwrap(), 500);
        assert_eq!(validate_frame_rows(Some(4_000)).unwrap(), 4_000);
        assert_eq!(
            validate_frame_rows(Some(499)).unwrap_err(),
            ErrorCode::InvalidQuery
        );
        assert_eq!(
            validate_frame_rows(Some(4_001)).unwrap_err(),
            ErrorCode::InvalidQuery
        );
    }

    #[test]
    fn offset_is_required() {
        assert_eq!(validate_offset(Some(0)).unwrap(), 0);
        assert_eq!(validate_offset(None).unwrap_err(), ErrorCode::InvalidQuery);
    }

    #[test]
    fn http_status_only_covers_pre_stream_codes() {
        assert_eq!(http_status(ErrorCode::InvalidQuery), Some(400));
        assert_eq!(http_status(ErrorCode::DatasetNotFound), Some(404));
        assert_eq!(http_status(ErrorCode::SchemaVersionUnsupported), Some(409));
        assert_eq!(http_status(ErrorCode::DatasetUnavailable), Some(503));
        assert_eq!(http_status(ErrorCode::InternalError), Some(500));
        assert_eq!(http_status(ErrorCode::ChecksumMismatch), None);
        assert_eq!(http_status(ErrorCode::DatasetReadError), None);
    }

    #[test]
    fn header_names_are_stable() {
        assert_eq!(HEADER_SCHEMA_VERSION, "X-Speedteam-Schema-Version");
        assert_eq!(HEADER_SCHEMA_HASH, "X-Speedteam-Schema-Hash");
        assert_eq!(HEADER_FRAME_ROWS, "X-Speedteam-Frame-Rows");
        assert_eq!(HEADER_ROWS_TOTAL, "X-Speedteam-Rows-Total");
    }
}

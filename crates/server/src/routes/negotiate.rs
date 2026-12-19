//! 开流前参数协商、响应头常量与错误码映射（ADR-0001 v1.3.1 §3.9）。

use speedteam_dataset::{validate_frame_rows, PlannerError};
use speedteam_protocol::{ErrorCode, SchemaHash};

/// 流媒体类型（响应 `Content-Type` 固定带 `v=1`）。
pub const STREAM_MEDIA_TYPE: &str = "application/vnd.speedteam.arrow-stream";
pub const STREAM_CONTENT_TYPE: &str = "application/vnd.speedteam.arrow-stream;v=1";
pub const CODEC_PROFILE_VALUE: &str = "v2";

pub const HEADER_SCHEMA_HASH: &str = "x-speedteam-schema-hash";
pub const HEADER_SCHEMA_VERSION: &str = "x-speedteam-schema-version";
pub const HEADER_CODEC_PROFILE: &str = "x-speedteam-codec-profile";
pub const HEADER_ROWS_TOTAL: &str = "x-speedteam-rows-total";
pub const HEADER_ROW_OFFSET: &str = "x-speedteam-row-offset";
pub const ACCEL_BUFFERING: &str = "x-accel-buffering";

/// `/frames` 的默认单帧行数。
pub const DEFAULT_FRAMES_ROWS: usize = speedteam_dataset::DEFAULT_FRAME_ROWS;

/// `Accept` 是否声明了 v1 流媒体类型（大小写与参数空白不敏感）。
pub fn accepts_stream(raw: Option<&str>) -> bool {
    let Some(raw) = raw else { return false };
    raw.split(',').any(|entry| {
        let mut parts = entry.split(';');
        let media = parts.next().unwrap_or_default().trim();
        if !media.eq_ignore_ascii_case(STREAM_MEDIA_TYPE) {
            return false;
        }
        let mut version = None;
        for param in parts {
            let Some((key, value)) = param.split_once('=') else {
                continue;
            };
            if key.trim().eq_ignore_ascii_case("v") {
                version = Some(value.trim().to_string());
            }
        }
        version.as_deref() == Some("1")
    })
}

/// `from` / `offset`：缺省 0；负数与非整数都判 `INVALID_QUERY`。
pub fn parse_offset(raw: Option<&str>) -> Result<u64, ErrorCode> {
    match raw {
        None => Ok(0),
        Some(raw) => raw
            .trim()
            .parse::<u64>()
            .map_err(|_| ErrorCode::InvalidQuery),
    }
}

/// `frame_rows`：缺省取 `default`；越界或非整数判 `INVALID_QUERY`。
pub fn parse_frame_rows(raw: Option<&str>, default: Option<usize>) -> Result<usize, ErrorCode> {
    match raw {
        None => default.ok_or(ErrorCode::InvalidQuery),
        Some(raw) => {
            let rows = raw
                .trim()
                .parse::<usize>()
                .map_err(|_| ErrorCode::InvalidQuery)?;
            validate_frame_rows(rows).map_err(|error| match error {
                PlannerError::FrameRowsOutOfRange(_) => ErrorCode::InvalidQuery,
            })
        }
    }
}

pub fn parse_max_schema_version(raw: Option<&str>) -> Result<Option<u32>, ErrorCode> {
    match raw {
        None => Ok(None),
        Some(raw) => raw
            .trim()
            .parse::<u32>()
            .map(Some)
            .map_err(|_| ErrorCode::InvalidQuery),
    }
}

/// 请求头 hash 与当前 hash 是否一致（16 位或非补零的十六进制均可）。
pub fn schema_hash_matches(raw: Option<&str>, current: SchemaHash) -> bool {
    let Some(raw) = raw else { return false };
    let normalized = raw.trim().trim_start_matches("0x");
    u64::from_str_radix(normalized, 16).is_ok_and(|value| value == current.0)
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
    fn offset_and_frame_rows_validation() {
        assert_eq!(parse_offset(None).unwrap(), 0);
        assert_eq!(parse_offset(Some("42")).unwrap(), 42);
        assert_eq!(
            parse_offset(Some("-1")).unwrap_err(),
            ErrorCode::InvalidQuery
        );
        assert_eq!(
            parse_offset(Some("1.5")).unwrap_err(),
            ErrorCode::InvalidQuery
        );

        assert_eq!(parse_frame_rows(None, Some(2_000)).unwrap(), 2_000);
        assert_eq!(parse_frame_rows(Some("500"), None).unwrap(), 500);
        assert_eq!(parse_frame_rows(Some("4000"), None).unwrap(), 4_000);
        for invalid in ["499", "4001", "abc", "-1"] {
            assert_eq!(
                parse_frame_rows(Some(invalid), None).unwrap_err(),
                ErrorCode::InvalidQuery
            );
        }
        assert_eq!(
            parse_frame_rows(None, None).unwrap_err(),
            ErrorCode::InvalidQuery
        );
    }

    #[test]
    fn schema_hash_header_comparison() {
        let hash = SchemaHash(0x02df_8508_7430_02e8);
        assert!(schema_hash_matches(Some("02df8508743002e8"), hash));
        assert!(schema_hash_matches(Some("2df8508743002e8"), hash));
        assert!(schema_hash_matches(Some("0x02df8508743002e8"), hash));
        assert!(!schema_hash_matches(Some("02df8508743002e9"), hash));
        assert!(!schema_hash_matches(None, hash));
    }

    #[test]
    fn http_statuses_match_contract() {
        assert_eq!(http_status(ErrorCode::InvalidQuery), Some(400));
        assert_eq!(http_status(ErrorCode::DatasetNotFound), Some(404));
        assert_eq!(http_status(ErrorCode::SchemaVersionUnsupported), Some(409));
        assert_eq!(http_status(ErrorCode::DatasetUnavailable), Some(503));
        assert_eq!(http_status(ErrorCode::InternalError), Some(500));
        assert_eq!(http_status(ErrorCode::ChecksumMismatch), None);
        assert_eq!(http_status(ErrorCode::DatasetReadError), None);
    }
}

//! 统一响应头与开流前 JSON 错误响应。

use axum::http::{header, HeaderMap, HeaderName, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use speedteam_protocol::{ErrorBody, ErrorCode};

use crate::routes::negotiate::{
    ACCEL_BUFFERING, CODEC_PROFILE_VALUE, HEADER_CODEC_PROFILE, HEADER_ROWS_TOTAL,
    HEADER_ROW_OFFSET, HEADER_SCHEMA_HASH, HEADER_SCHEMA_VERSION, STREAM_CONTENT_TYPE,
};
use crate::session::Prepared;

/// 开流前错误：JSON `ErrorBody` + 对应 HTTP 状态码。
pub fn error_response(code: ErrorCode, dataset: &str, message: impl Into<String>) -> Response {
    let status = code
        .http_status()
        .and_then(|value| StatusCode::from_u16(value).ok())
        .unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    let body = ErrorBody::new(code, message, dataset);
    let mut response = Json(body).into_response();
    *response.status_mut() = status;
    response
}

/// 两个端点统一的 `X-Speedteam-*` 响应头。
pub fn session_headers(prepared: &Prepared, rows_total: u64, row_offset: Option<u64>) -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(STREAM_CONTENT_TYPE),
    );
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(
        HeaderName::from_static(ACCEL_BUFFERING),
        HeaderValue::from_static("no"),
    );
    headers.insert(
        HeaderName::from_static(HEADER_SCHEMA_HASH),
        HeaderValue::from_str(&prepared.schema_hash.to_hex()).expect("hex hash is a valid header"),
    );
    headers.insert(
        HeaderName::from_static(HEADER_SCHEMA_VERSION),
        HeaderValue::from_str(&prepared.schema_version.to_string())
            .expect("schema version is a valid header"),
    );
    headers.insert(
        HeaderName::from_static(HEADER_CODEC_PROFILE),
        HeaderValue::from_static(CODEC_PROFILE_VALUE),
    );
    headers.insert(
        HeaderName::from_static(HEADER_ROWS_TOTAL),
        HeaderValue::from_str(&rows_total.to_string()).expect("rows total is a valid header"),
    );
    if let Some(offset) = row_offset {
        headers.insert(
            HeaderName::from_static(HEADER_ROW_OFFSET),
            HeaderValue::from_str(&offset.to_string()).expect("offset is a valid header"),
        );
    }
    headers
}

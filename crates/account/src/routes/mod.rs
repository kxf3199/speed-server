pub mod admin;
pub mod auth;
pub mod dev;
pub mod health;
pub mod me;

use axum::http::header::SET_COOKIE;
use axum::http::{HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::Value;

pub fn json_with_cookie(status: StatusCode, body: Value, cookie: &str) -> Response {
    let mut resp = (status, Json(body)).into_response();
    if let Ok(value) = HeaderValue::from_str(cookie) {
        resp.headers_mut().insert(SET_COOKIE, value);
    }
    resp
}

pub fn json_no_cookie(status: StatusCode, body: Value) -> Response {
    (status, Json(body)).into_response()
}

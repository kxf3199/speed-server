//! `GET /api/v2/datasets/{dataset}/stream`：chunked 连续流。

use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use speedteam_protocol::ErrorCode;
use tracing::warn;

use crate::routes::error::{error_response, session_headers};
use crate::routes::negotiate::{
    parse_frame_rows, parse_max_schema_version, parse_offset, schema_hash_matches,
    HEADER_SCHEMA_HASH,
};
use crate::session;
use crate::stream::{stream_body, StreamBodyArgs};
use crate::AppState;

/// 并发流排队上限：超过 `max_concurrent_streams` 时最多等这么久，再回 503。
const STREAM_QUEUE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

#[derive(Debug, Default, Deserialize)]
pub struct StreamQuery {
    pub from: Option<String>,
    pub frame_rows: Option<String>,
    pub max_schema_version: Option<String>,
}

pub async fn stream(
    State(app): State<AppState>,
    Path(dataset): Path<String>,
    Query(query): Query<StreamQuery>,
    headers: HeaderMap,
) -> Response {
    if !app.config.table_stream_enabled {
        return error_response(
            ErrorCode::DatasetUnavailable,
            &dataset,
            "table stream is disabled",
        );
    }

    let from = match parse_offset(query.from.as_deref()) {
        Ok(from) => from,
        Err(code) => return error_response(code, &dataset, "invalid `from`"),
    };
    let requested = match query.frame_rows.as_deref() {
        None => None,
        Some(raw) => match parse_frame_rows(Some(raw), None) {
            Ok(rows) => Some(rows),
            Err(code) => return error_response(code, &dataset, "invalid `frame_rows`"),
        },
    };
    let max_schema_version = match parse_max_schema_version(query.max_schema_version.as_deref()) {
        Ok(version) => version,
        Err(code) => {
            return error_response(code, &dataset, "invalid `max_schema_version`");
        }
    };

    let Some(source) = app.registry.get(&dataset) else {
        return error_response(ErrorCode::DatasetNotFound, &dataset, "dataset not found");
    };

    let sample_rows = app.config.sample_rows;
    let env_frame_rows = app.config.frame_rows;
    let prepare_source = Arc::clone(&source);
    let prepared = match tokio::task::spawn_blocking(move || {
        session::prepare(
            prepare_source.as_ref(),
            sample_rows,
            requested,
            env_frame_rows,
        )
    })
    .await
    {
        Ok(Ok(prepared)) => prepared,
        Ok(Err(error)) => {
            warn!(dataset = %dataset, %error, "session prepare failed");
            return error_response(error.code(), &dataset, error.public_message());
        }
        Err(error) => {
            warn!(dataset = %dataset, %error, "session prepare task failed");
            return error_response(
                ErrorCode::InternalError,
                &dataset,
                "session prepare task failed",
            );
        }
    };

    if max_schema_version.is_some_and(|max| max < prepared.0.schema_version) {
        return error_response(
            ErrorCode::SchemaVersionUnsupported,
            &dataset,
            "requested max_schema_version is below the dataset schema_version",
        );
    }

    let include_schema = !schema_hash_matches(
        headers
            .get(HEADER_SCHEMA_HASH)
            .and_then(|value| value.to_str().ok()),
        prepared.0.schema_hash,
    );
    let rows_total = source.row_count();
    let response_headers = session_headers(&prepared.0, rows_total, None);
    let permit = match tokio::time::timeout(
        STREAM_QUEUE_TIMEOUT,
        Arc::clone(&app.stream_slots).acquire_owned(),
    )
    .await
    {
        Ok(Ok(permit)) => permit,
        Ok(Err(_)) => {
            return error_response(
                ErrorCode::DatasetUnavailable,
                &dataset,
                "stream slot closed",
            );
        }
        Err(_) => {
            return error_response(
                ErrorCode::DatasetUnavailable,
                &dataset,
                "stream concurrency limit reached, queue timeout",
            );
        }
    };

    let body = stream_body(StreamBodyArgs {
        source,
        prepared: prepared.0,
        plan: prepared.1,
        from,
        include_schema,
        heartbeat_interval: app.config.heartbeat_interval,
        shutdown: app.shutdown.clone(),
        shutdown_keepalive: app.shutdown_sender(),
        zstd_levels: (
            app.config.zstd_bootstrap_level,
            app.config.zstd_steady_level,
        ),
        stream_permit: Some(permit),
    });

    let mut response = body.into_response();
    *response.status_mut() = StatusCode::OK;
    *response.headers_mut() = response_headers;
    response
}

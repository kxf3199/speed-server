//! `GET /api/v2/datasets/{dataset}/frames`：单帧分页（跳转与降级）。

use std::sync::Arc;

use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use speedteam_protocol::{encode_data_frame, encode_end_frame, EndBody, EndReason, ErrorCode};
use tracing::warn;

use crate::routes::error::{error_response, session_headers};
use crate::routes::negotiate::{
    parse_frame_rows, parse_offset, schema_hash_matches, DEFAULT_FRAMES_ROWS, HEADER_SCHEMA_HASH,
};
use crate::session;
use crate::AppState;

#[derive(Debug, Default, Deserialize)]
pub struct FramesQuery {
    pub offset: Option<String>,
    pub frame_rows: Option<String>,
}

pub async fn frames(
    State(app): State<AppState>,
    Path(dataset): Path<String>,
    Query(query): Query<FramesQuery>,
    headers: HeaderMap,
) -> Response {
    if !app.config.table_stream_enabled {
        return error_response(
            ErrorCode::DatasetUnavailable,
            &dataset,
            "table stream is disabled",
        );
    }

    let offset = match parse_offset(query.offset.as_deref()) {
        Ok(offset) => offset,
        Err(code) => return error_response(code, &dataset, "invalid `offset`"),
    };
    let frame_rows = match parse_frame_rows(query.frame_rows.as_deref(), Some(DEFAULT_FRAMES_ROWS))
    {
        Ok(rows) => rows,
        Err(code) => return error_response(code, &dataset, "invalid `frame_rows`"),
    };

    let Some(source) = app.registry.get(&dataset) else {
        return error_response(ErrorCode::DatasetNotFound, &dataset, "dataset not found");
    };

    let sample_rows = app.config.sample_rows;
    let prepare_source = Arc::clone(&source);
    let prepared = match tokio::task::spawn_blocking(move || {
        session::prepare(prepare_source.as_ref(), sample_rows, Some(frame_rows), None)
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

    let include_schema = !schema_hash_matches(
        headers
            .get(HEADER_SCHEMA_HASH)
            .and_then(|value| value.to_str().ok()),
        prepared.0.schema_hash,
    );
    let rows_total = source.row_count();

    let read_source = Arc::clone(&source);
    let batch =
        match tokio::task::spawn_blocking(move || read_source.read_batch(offset, frame_rows)).await
        {
            Ok(Ok(batch)) => batch,
            Ok(Err(error)) => {
                warn!(dataset = %dataset, %error, "dataset read failed");
                return error_response(
                    ErrorCode::InternalError,
                    &dataset,
                    format!("dataset read failed: {error}"),
                );
            }
            Err(error) => {
                warn!(dataset = %dataset, %error, "dataset read task failed");
                return error_response(
                    ErrorCode::InternalError,
                    &dataset,
                    "dataset read task failed",
                );
            }
        };

    let mut body = Vec::new();
    if include_schema {
        body.extend_from_slice(&prepared.0.schema_frame);
    }

    let frames_sent = if batch.num_rows() > 0 {
        match encode_data_frame(
            &batch,
            &prepared.0.profile,
            prepared.0.schema_hash.0,
            0,
            offset,
        ) {
            Ok(frame) => {
                body.extend_from_slice(&frame);
                1
            }
            Err(error) => {
                warn!(dataset = %dataset, %error, "data frame encode failed");
                return error_response(
                    ErrorCode::InternalError,
                    &dataset,
                    "data frame encode failed",
                );
            }
        }
    } else {
        0
    };

    match encode_end_frame(
        &EndBody::new(rows_total, frames_sent, EndReason::Complete),
        prepared.0.schema_hash.0,
    ) {
        Ok(frame) => body.extend_from_slice(&frame),
        Err(error) => {
            warn!(dataset = %dataset, %error, "end frame encode failed");
            return error_response(
                ErrorCode::InternalError,
                &dataset,
                "end frame encode failed",
            );
        }
    }

    let response_headers = session_headers(&prepared.0, rows_total, Some(offset));
    let mut response = Body::from(body).into_response();
    *response.status_mut() = StatusCode::OK;
    *response.headers_mut() = response_headers;
    response
}

//! M2 端到端验收：`/stream` 与 `/frames` 的帧序列、响应头与边界语义。

use std::sync::Arc;

use arrow::array::{ArrayRef, Float64Array, Int64Array, StringArray, TimestampMillisecondArray};
use arrow::datatypes::{DataType, Field, Schema, SchemaRef, TimeUnit};
use arrow::record_batch::RecordBatch;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use parquet::arrow::ArrowWriter;
use speedteam_dataset::DatasetRegistry;
use speedteam_protocol::{
    decode_frame_body_with_schema_message, decode_schema_body, decode_schema_message, EndBody,
    EndReason, ErrorBody, FrameDecoder, FrameType, RawFrame, SchemaHash,
};
use speedteam_server::{
    build_router, routes::negotiate::STREAM_CONTENT_TYPE, AppState, ServerConfig,
};
use std::fs::File;
use tower::ServiceExt;

const ROWS: i64 = 5_000;

fn fixture_schema() -> SchemaRef {
    Arc::new(Schema::new(vec![
        Field::new("id", DataType::Int64, false),
        Field::new("category", DataType::Utf8, true),
        Field::new("ts", DataType::Timestamp(TimeUnit::Millisecond, None), true),
        Field::new("score", DataType::Float64, true),
    ]))
}

fn write_fixture(path: &std::path::Path, rows: i64) {
    let schema = fixture_schema();
    let ids: ArrayRef = Arc::new(Int64Array::from_iter_values(0..rows));
    let categories: ArrayRef = Arc::new(StringArray::from(
        (0..rows)
            .map(|index| match index % 4 {
                0 => Some("alpha"),
                1 => Some("beta"),
                2 => Some("gamma"),
                _ => None,
            })
            .collect::<Vec<_>>(),
    ));
    let timestamps: ArrayRef = Arc::new(TimestampMillisecondArray::from(
        (0..rows)
            .map(|index| Some(1_700_000_000_000 + index * 1_000))
            .collect::<Vec<_>>(),
    ));
    let scores: ArrayRef = Arc::new(Float64Array::from(
        (0..rows)
            .map(|index| index as f64 / 7.0)
            .collect::<Vec<_>>(),
    ));
    let batch =
        RecordBatch::try_new(schema.clone(), vec![ids, categories, timestamps, scores]).unwrap();

    let mut writer = ArrowWriter::try_new(File::create(path).unwrap(), schema, None).unwrap();
    let mut start = 0i64;
    while start < rows {
        let len = (rows - start).min(1_200) as usize;
        writer.write(&batch.slice(start as usize, len)).unwrap();
        writer.flush().unwrap();
        start += len as i64;
    }
    writer.close().unwrap();
}

fn state(dir: &std::path::Path) -> AppState {
    let registry = DatasetRegistry::load(dir).unwrap();
    AppState::from_registry(registry, ServerConfig::for_tests(dir))
}

fn state_with(dir: &std::path::Path, config: ServerConfig) -> AppState {
    let registry = DatasetRegistry::load(dir).unwrap();
    let (shutdown_tx, shutdown) = tokio::sync::watch::channel(false);
    AppState::from_registry_with_shutdown(registry, config, shutdown, shutdown_tx)
}

async fn get(app: Router, uri: &str, headers: &[(&str, &str)]) -> axum::response::Response {
    let mut builder = Request::builder().uri(uri);
    for (key, value) in headers {
        builder = builder.header(*key, *value);
    }
    app.oneshot(builder.body(Body::empty()).unwrap())
        .await
        .unwrap()
}

fn header(response: &axum::response::Response, name: &str) -> String {
    response
        .headers()
        .get(name)
        .unwrap_or_else(|| panic!("missing header {name}"))
        .to_str()
        .unwrap()
        .to_string()
}

struct Collected {
    frames: Vec<RawFrame>,
    schema: Option<SchemaRef>,
    schema_message: Option<Vec<u8>>,
    schema_stats_present: bool,
    data: Vec<(u64, u64, u32)>,
    end: Option<EndBody>,
    error: Option<ErrorBody>,
}

fn collect(bytes: &[u8]) -> Collected {
    collect_with_schema(bytes, None)
}

fn collect_with_schema(bytes: &[u8], initial: Option<(SchemaRef, Vec<u8>)>) -> Collected {
    let mut decoder = FrameDecoder::new();
    decoder.push(bytes);
    let (schema, schema_message) = match initial {
        Some((schema, message)) => (Some(schema), Some(message)),
        None => (None, None),
    };
    let mut collected = Collected {
        frames: Vec::new(),
        schema,
        schema_message,
        schema_stats_present: false,
        data: Vec::new(),
        end: None,
        error: None,
    };

    while let Some(frame) = decoder.next_frame().unwrap() {
        let frame_type = frame.header.known_type().expect("known frame type");
        match frame_type {
            FrameType::Schema => {
                let (_prefix, body) = speedteam_protocol::decode_payload(&frame.payload).unwrap();
                let body = decode_schema_body(&body).unwrap();
                collected.schema_stats_present = body.stats.is_some();
                collected.schema = Some(decode_schema_message(&body.schema_message).unwrap());
                collected.schema_message = Some(body.schema_message);
            }
            FrameType::Data => {
                let schema = collected.schema.as_ref().expect("SCHEMA before DATA");
                let decoded = decode_frame_body_with_schema_message(
                    &frame,
                    schema,
                    collected.schema_message.as_deref(),
                )
                .unwrap();
                match decoded {
                    speedteam_protocol::DecodedFrameBody::Data(batch) => {
                        assert_eq!(batch.num_rows() as u32, frame.header.row_count);
                        collected.data.push((
                            frame.header.row_offset,
                            frame.header.frame_index,
                            frame.header.row_count,
                        ));
                    }
                    other => panic!("unexpected body: {other:?}"),
                }
            }
            FrameType::End | FrameType::Error => {
                let schema = collected
                    .schema
                    .clone()
                    .unwrap_or_else(|| Arc::new(Schema::empty()));
                match decode_frame_body_with_schema_message(&frame, &schema, None).unwrap() {
                    speedteam_protocol::DecodedFrameBody::End(body) => collected.end = Some(body),
                    speedteam_protocol::DecodedFrameBody::Error(body) => {
                        collected.error = Some(body)
                    }
                    other => panic!("unexpected body: {other:?}"),
                }
            }
            FrameType::Heartbeat => {}
        }
        collected.frames.push(frame);
    }
    collected
}

async fn body_bytes(response: axum::response::Response) -> Vec<u8> {
    response
        .into_body()
        .collect()
        .await
        .unwrap()
        .to_bytes()
        .to_vec()
}

#[tokio::test]
async fn stream_emits_schema_data_end_with_contiguous_offsets() {
    let dir = tempfile::tempdir().unwrap();
    write_fixture(&dir.path().join("sales.parquet"), ROWS);
    let app = build_router(state(dir.path()));

    let response = get(
        app,
        "/api/v2/datasets/sales/stream",
        &[("accept", STREAM_CONTENT_TYPE)],
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(header(&response, "content-type"), STREAM_CONTENT_TYPE);
    assert_eq!(header(&response, "cache-control"), "no-store");
    assert_eq!(header(&response, "x-accel-buffering"), "no");
    assert_eq!(header(&response, "x-speedteam-codec-profile"), "v3");
    assert_eq!(
        header(&response, "x-speedteam-rows-total"),
        ROWS.to_string()
    );
    assert_eq!(header(&response, "x-speedteam-schema-version"), "1");
    assert!(response.headers().get("content-length").is_none());

    let hash =
        SchemaHash(u64::from_str_radix(&header(&response, "x-speedteam-schema-hash"), 16).unwrap());
    let bytes = body_bytes(response).await;
    let collected = collect(&bytes);

    assert!(collected.schema_stats_present, "SCHEMA 帧必须带 stats");
    assert_eq!(
        collected.frames[0].header.known_type(),
        Some(FrameType::Schema)
    );
    let schema_frame = &collected.frames[0];
    assert_eq!(
        u64::from_le_bytes(schema_frame.payload[0..8].try_into().unwrap()),
        hash.0
    );

    assert!(collected.data.len() >= 2, "5,000 行至少两帧");
    assert_eq!(collected.data[0].2, 1_000, "首帧固定 1,000 行");
    let session_rows = collected.data[1].2;
    assert!((500..=4_000).contains(&session_rows));

    let mut expected_offset = 0;
    for (index, (offset, frame_index, row_count)) in collected.data.iter().enumerate() {
        assert_eq!(*offset, expected_offset, "rowOffset 必须首尾相接");
        assert_eq!(*frame_index, index as u64, "frameIndex 从 0 连续");
        if index > 1 {
            assert_eq!(*row_count, session_rows, "会话内帧行数固定");
        }
        expected_offset += *row_count as u64;
    }
    assert_eq!(expected_offset, ROWS as u64);

    let end = collected.end.expect("END frame");
    assert_eq!(end.reason, EndReason::Complete);
    assert_eq!(end.rows_total, ROWS as u64);
    assert_eq!(end.frames_sent, collected.data.len() as u64);
    assert!(collected.error.is_none());
}

#[tokio::test]
async fn matching_hash_omits_schema_on_stream() {
    let dir = tempfile::tempdir().unwrap();
    write_fixture(&dir.path().join("sales.parquet"), ROWS);
    let app = build_router(state(dir.path()));

    let first = get(
        app.clone(),
        "/api/v2/datasets/sales/stream",
        &[("accept", STREAM_CONTENT_TYPE)],
    )
    .await;
    let hash = header(&first, "x-speedteam-schema-hash");
    let first_frames = collect(&body_bytes(first).await);
    let schema = first_frames.schema.expect("schema frame");
    let message = first_frames.schema_message.expect("schema message");

    let response = get(
        app,
        "/api/v2/datasets/sales/stream",
        &[
            ("accept", STREAM_CONTENT_TYPE),
            ("x-speedteam-schema-hash", hash.as_str()),
        ],
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let collected = collect_with_schema(&body_bytes(response).await, Some((schema, message)));
    assert_eq!(
        collected.frames[0].header.known_type(),
        Some(FrameType::Data),
        "hash 命中时首个帧必须是 DATA"
    );
    assert!(collected.end.is_some());
}

#[tokio::test]
async fn frames_returns_single_frame_and_optional_schema() {
    let dir = tempfile::tempdir().unwrap();
    write_fixture(&dir.path().join("sales.parquet"), ROWS);
    let app = build_router(state(dir.path()));
    let uri = "/api/v2/datasets/sales/frames?offset=1500&frame_rows=500";

    let response = get(app.clone(), uri, &[]).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(header(&response, "x-speedteam-row-offset"), "1500");
    let hash = header(&response, "x-speedteam-schema-hash");
    let collected = collect(&body_bytes(response).await);
    let schema = collected.schema.clone().expect("schema frame");
    let message = collected.schema_message.clone().expect("schema message");

    assert_eq!(
        collected.frames[0].header.known_type(),
        Some(FrameType::Schema)
    );
    assert_eq!(collected.data.len(), 1);
    assert_eq!(collected.data[0], (1_500, 0, 500));
    let end = collected.end.unwrap();
    assert_eq!(end.reason, EndReason::Complete);
    assert_eq!(end.frames_sent, 1);

    let response = get(app, uri, &[("x-speedteam-schema-hash", hash.as_str())]).await;
    assert_eq!(response.status(), StatusCode::OK);
    let collected = collect_with_schema(&body_bytes(response).await, Some((schema, message)));
    assert_eq!(
        collected.frames[0].header.known_type(),
        Some(FrameType::Data),
        "hash 命中时必须省略 SCHEMA"
    );
    assert_eq!(collected.frames.len(), 2, "DATA + END");
    assert_eq!(collected.data[0], (1_500, 0, 500));
}

#[tokio::test]
async fn offset_past_end_returns_end_only() {
    let dir = tempfile::tempdir().unwrap();
    write_fixture(&dir.path().join("sales.parquet"), ROWS);
    let app = build_router(state(dir.path()));

    let response = get(
        app.clone(),
        "/api/v2/datasets/sales/stream",
        &[("accept", STREAM_CONTENT_TYPE)],
    )
    .await;
    let hash = header(&response, "x-speedteam-schema-hash");
    drop(response);

    let uri = "/api/v2/datasets/sales/frames?offset=999999&frame_rows=2000";
    let response = get(
        app.clone(),
        uri,
        &[("x-speedteam-schema-hash", hash.as_str())],
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let collected = collect(&body_bytes(response).await);
    assert_eq!(collected.frames.len(), 1);
    assert_eq!(
        collected.frames[0].header.known_type(),
        Some(FrameType::End)
    );
    assert!(collected.data.is_empty());
    assert_eq!(collected.end.unwrap().reason, EndReason::Complete);

    let response = get(app, uri, &[]).await;
    let collected = collect(&body_bytes(response).await);
    assert_eq!(
        collected.frames[0].header.known_type(),
        Some(FrameType::Schema)
    );
    assert_eq!(collected.frames.len(), 2, "SCHEMA + END");
    assert!(collected.data.is_empty());
}

#[tokio::test]
async fn empty_dataset_returns_schema_then_end() {
    let dir = tempfile::tempdir().unwrap();
    write_fixture(&dir.path().join("empty.parquet"), 0);
    let app = build_router(state(dir.path()));

    let response = get(
        app,
        "/api/v2/datasets/empty/stream",
        &[("accept", STREAM_CONTENT_TYPE)],
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(header(&response, "x-speedteam-rows-total"), "0");
    let collected = collect(&body_bytes(response).await);
    assert_eq!(
        collected.frames[0].header.known_type(),
        Some(FrameType::Schema)
    );
    assert!(collected.data.is_empty());
    let end = collected.end.unwrap();
    assert_eq!(end.rows_total, 0);
    assert_eq!(end.frames_sent, 0);
    assert_eq!(end.reason, EndReason::Complete);

    // `/frames` 对空数据集同样只发 SCHEMA（未命中 hash）+ END。
    let app = build_router(state(dir.path()));
    let response = get(
        app,
        "/api/v2/datasets/empty/frames?offset=0&frame_rows=2000",
        &[],
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let collected = collect(&body_bytes(response).await);
    assert_eq!(
        collected.frames[0].header.known_type(),
        Some(FrameType::Schema)
    );
    assert!(collected.data.is_empty());
    assert_eq!(collected.frames.len(), 2, "SCHEMA + END");
}

#[tokio::test]
async fn stream_from_unaligned_offset_starts_there() {
    let dir = tempfile::tempdir().unwrap();
    write_fixture(&dir.path().join("sales.parquet"), ROWS);
    let app = build_router(state(dir.path()));

    let response = get(
        app,
        "/api/v2/datasets/sales/stream?from=1500",
        &[("accept", STREAM_CONTENT_TYPE)],
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let collected = collect(&body_bytes(response).await);
    assert_eq!(collected.data[0], (1_500, 0, 1_000));
    let expected_end = collected
        .data
        .last()
        .map(|(offset, _, rows)| offset + *rows as u64);
    assert_eq!(expected_end, Some(ROWS as u64));
}

#[tokio::test]
async fn query_and_dataset_errors() {
    let dir = tempfile::tempdir().unwrap();
    write_fixture(&dir.path().join("sales.parquet"), 100);
    let app = build_router(state(dir.path()));

    let response = get(
        app.clone(),
        "/api/v2/datasets/sales/frames?frame_rows=499",
        &[],
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let body: serde_json::Value = serde_json::from_slice(&body_bytes(response).await).unwrap();
    assert_eq!(body["code"], "INVALID_QUERY");

    let response = get(app.clone(), "/api/v2/datasets/sales/frames?offset=-1", &[]).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);

    let response = get(
        app.clone(),
        "/api/v2/datasets/missing/stream",
        &[("accept", STREAM_CONTENT_TYPE)],
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let body: serde_json::Value = serde_json::from_slice(&body_bytes(response).await).unwrap();
    assert_eq!(body["code"], "DATASET_NOT_FOUND");

    let response = get(
        app.clone(),
        "/api/v2/datasets/sales/stream?max_schema_version=0",
        &[("accept", STREAM_CONTENT_TYPE)],
    )
    .await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    let body: serde_json::Value = serde_json::from_slice(&body_bytes(response).await).unwrap();
    assert_eq!(body["code"], "SCHEMA_VERSION_UNSUPPORTED");

    let mut config = ServerConfig::for_tests(dir.path());
    config.table_stream_enabled = false;
    let registry = DatasetRegistry::load(dir.path()).unwrap();
    let disabled = build_router(AppState::from_registry(registry, config));
    let response = get(
        disabled,
        "/api/v2/datasets/sales/stream",
        &[("accept", STREAM_CONTENT_TYPE)],
    )
    .await;
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    let body: serde_json::Value = serde_json::from_slice(&body_bytes(response).await).unwrap();
    assert_eq!(body["code"], "DATASET_UNAVAILABLE");
}

#[tokio::test]
async fn graceful_shutdown_ends_active_stream() {
    let dir = tempfile::tempdir().unwrap();
    write_fixture(&dir.path().join("sales.parquet"), ROWS);
    let app_state = state_with(dir.path(), ServerConfig::for_tests(dir.path()));
    let shutdown_tx = app_state.shutdown_sender();
    let app = build_router(app_state);

    let response = get(
        app,
        "/api/v2/datasets/sales/stream",
        &[("accept", STREAM_CONTENT_TYPE)],
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);

    // 响应体尚未消费时触发停机，流必须以 END(server_shutdown) 收尾。
    shutdown_tx.send(true).unwrap();
    let collected = collect(&body_bytes(response).await);
    let end = collected.end.expect("shutdown END frame");
    assert_eq!(end.reason, EndReason::ServerShutdown);
    assert_eq!(end.rows_total, ROWS as u64);
}

#[tokio::test]
async fn requested_frame_rows_is_fixed_for_the_session() {
    let dir = tempfile::tempdir().unwrap();
    write_fixture(&dir.path().join("sales.parquet"), ROWS);
    let app = build_router(state(dir.path()));

    let response = get(
        app,
        "/api/v2/datasets/sales/stream?frame_rows=500",
        &[("accept", STREAM_CONTENT_TYPE)],
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let collected = collect(&body_bytes(response).await);
    assert_eq!(collected.data[0].2, 1_000);
    for (_, _, row_count) in &collected.data[1..] {
        assert_eq!(*row_count, 500, "请求的 frame_rows 会话内固定");
    }
    let end = collected.end.unwrap();
    assert_eq!(end.reason, EndReason::Complete);
}

#[tokio::test]
async fn frames_default_frame_rows_is_2000() {
    let dir = tempfile::tempdir().unwrap();
    write_fixture(&dir.path().join("sales.parquet"), ROWS);
    let app = build_router(state(dir.path()));

    let response = get(app, "/api/v2/datasets/sales/frames?offset=0", &[]).await;
    assert_eq!(response.status(), StatusCode::OK);
    let collected = collect(&body_bytes(response).await);
    assert_eq!(collected.data[0], (0, 0, 2_000));
}

fn write_out_of_range_fixture(path: &std::path::Path) {
    use arrow::array::Int32Array;

    let schema = Arc::new(Schema::new(vec![Field::new("n", DataType::Int32, true)]));
    let values: Vec<i32> = (0..ROWS)
        .map(|index| {
            if index == 1_000 {
                // 让第二帧同时包含 0 与 i32::MAX，极差正好触达 2^31-1 上限。
                0
            } else if index < 2_000 {
                index as i32
            } else {
                i32::MAX
            }
        })
        .collect();
    let array: ArrayRef = Arc::new(Int32Array::from(values));
    let batch = RecordBatch::try_new(schema.clone(), vec![array]).unwrap();
    let mut writer = ArrowWriter::try_new(File::create(path).unwrap(), schema, None).unwrap();
    writer.write(&batch).unwrap();
    writer.close().unwrap();
}

#[tokio::test]
async fn encode_failure_mid_stream_emits_error_frame() {
    let dir = tempfile::tempdir().unwrap();
    write_out_of_range_fixture(&dir.path().join("range.parquet"));
    let app = build_router(state(dir.path()));

    let response = get(
        app,
        "/api/v2/datasets/range/stream",
        &[("accept", STREAM_CONTENT_TYPE)],
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let collected = collect(&body_bytes(response).await);
    let error = collected.error.expect("ERROR frame");
    assert_eq!(error.code, speedteam_protocol::ErrorCode::InternalError);
    assert!(!error.retryable);
    assert!(
        collected.end.is_none(),
        "ERROR 帧后不再发 END，由客户端按可重试/降级处理"
    );
    assert!(!collected.data.is_empty(), "首帧应已成功写出");
}

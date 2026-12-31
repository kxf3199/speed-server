//! Speedteam SDK 最小示例服务端。
//!
//! 只做三件事：
//! 1. 用固定公式合成一张 20,000 行的表（不读文件、不依赖数据集注册表）；
//! 2. 按协议对外提供 `GET /api/v2/datasets/{dataset}/stream` 与 `.../frames`；
//! 3. 托管 `web/dist` 里的示例页面（构建后同源访问，页面无需配置 baseUrl）。
//!
//! 编码侧只用 SDK 的公共 API：`plan_profile` / `build_codec_schema` /
//! `SchemaHandle` / `StreamWriter`，不直接拼帧。

use std::path::{Path as FsPath, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use arrow::array::{ArrayRef, Float64Array, Int64Array, StringArray};
use arrow::datatypes::{DataType, Field, Schema};
use arrow::record_batch::RecordBatch;
use axum::body::{Body, Bytes};
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, HeaderName, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use speed_stream::{
    FrameConfig, FrameHeader, SchemaHandle, StreamConfig, StreamWriter, FRAME_HEADER_LEN,
};
use speedteam_protocol::{build_codec_schema, plan_profile, ErrorBody, ErrorCode, ProfileConfig};
use tokio::io::AsyncReadExt;

/// 合成的总行数。
const ROWS: usize = 20_000;
/// profile 规划的样本行数（规则表需要 NDV / 单调比例）。
const SAMPLE_ROWS: usize = 2_000;
/// `/frames` 的默认单帧行数（与协议的默认值一致）。
const DEFAULT_FRAME_ROWS: usize = 2_000;
/// `frame_rows` 合法区间，两端含。
const FRAME_ROWS_RANGE: std::ops::RangeInclusive<usize> = 500..=4_000;
/// 每行字节数估算值，仅用于 `FrameConfig::plan` 的分帧决策。
/// 生产环境按列宽估算（定宽位宽 / Utf8 采样平均长度 + 4 B offset / Bool 1 bit）。
const ESTIMATED_ROW_BYTES: u32 = 96;
/// 模拟慢速数据源：每帧之间的间隔，仅用于让流式过程肉眼可见。
const FRAME_INTERVAL: Duration = Duration::from_millis(20);

#[derive(Clone)]
struct AppState {
    dataset: Arc<Dataset>,
}

/// 合成数据集：逻辑 schema、物理 schema、sample 规划出的 profile。
struct Dataset {
    batch: RecordBatch,
    schema: SchemaHandle,
    profile: speedteam_protocol::CodecProfile,
    rows: u64,
}

impl Dataset {
    fn build() -> Result<Self, Box<dyn std::error::Error>> {
        let logical = Arc::new(Schema::new(vec![
            Field::new("id", DataType::Int64, false),
            Field::new("region", DataType::Utf8, false),
            Field::new("channel", DataType::Utf8, false),
            Field::new("amount", DataType::Float64, false),
            Field::new("ts", DataType::Int64, false),
        ]));

        let regions = ["cn-east", "cn-north", "us-west", "eu-central"];
        let channels = ["web", "app", "store", "partner"];
        let ids: Vec<i64> = (0..ROWS as i64).collect();
        let region: Vec<&str> = (0..ROWS).map(|i| regions[i % regions.len()]).collect();
        let channel: Vec<&str> = (0..ROWS)
            .map(|i| channels[(i / 7) % channels.len()])
            .collect();
        let amount: Vec<f64> = (0..ROWS).map(|i| ((i * 37) % 10_000) as f64 / 100.0).collect();
        let ts: Vec<i64> = (0..ROWS as i64)
            .map(|i| 1_735_689_600 + i * 60)
            .collect();

        let batch = RecordBatch::try_new(
            Arc::clone(&logical),
            vec![
                Arc::new(Int64Array::from(ids)) as ArrayRef,
                Arc::new(StringArray::from(region)) as ArrayRef,
                Arc::new(StringArray::from(channel)) as ArrayRef,
                Arc::new(Float64Array::from(amount)) as ArrayRef,
                Arc::new(Int64Array::from(ts)) as ArrayRef,
            ],
        )?;

        // 用样本行规划 codec profile，再把 profile 写进物理 schema 的 metadata。
        let sample = batch.slice(0, SAMPLE_ROWS.min(ROWS));
        let profile = plan_profile(&sample, &ProfileConfig::default());
        let physical = build_codec_schema(&logical, 1, &profile)?;
        let schema = SchemaHandle::from_schema(physical)?;

        Ok(Self {
            rows: batch.num_rows() as u64,
            batch,
            schema,
            profile,
        })
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let bind = std::env::var("EXAMPLE_BIND").unwrap_or_else(|_| "127.0.0.1:18090".to_string());
    let state = AppState {
        dataset: Arc::new(Dataset::build()?),
    };

    println!(
        "sdk-minimal-server: rows={} schema_hash={} codec_profile=v{}",
        state.dataset.rows,
        state.dataset.schema.schema_hash().to_hex(),
        state.dataset.schema.codec_profile_version()
    );
    println!("  stream : http://{bind}/api/v2/datasets/sales/stream?from=0");
    println!("  frames : http://{bind}/api/v2/datasets/sales/frames?offset=0&frame_rows=2000");
    println!("  page   : http://{bind}/");

    let app = Router::new()
        .route("/api/v2/datasets/{dataset}/stream", get(stream))
        .route("/api/v2/datasets/{dataset}/frames", get(frames))
        .fallback(get(static_file))
        .with_state(state);

    let listener = tokio::net::TcpListener::bind(&bind).await?;
    axum::serve(listener, app).await?;
    Ok(())
}

// ---------------------------------------------------------------- /stream

#[derive(Debug, Default, serde::Deserialize)]
struct StreamQuery {
    from: Option<String>,
    frame_rows: Option<String>,
}

async fn stream(
    State(app): State<AppState>,
    Path(dataset): Path<String>,
    Query(query): Query<StreamQuery>,
    headers: HeaderMap,
) -> Response {
    let Some(dataset) = app.find(&dataset) else {
        return error_response(ErrorCode::DatasetNotFound, "dataset not found", "sales");
    };

    let from = match parse_u64(query.from.as_deref(), "from") {
        Ok(value) => value,
        Err(response) => return response,
    };
    let steady_rows = match query.frame_rows.as_deref() {
        None => FrameConfig::default().steady_rows,
        Some(raw) => match parse_frame_rows(raw) {
            Ok(rows) => rows,
            Err(response) => return response,
        },
    };

    let rows_total = dataset.rows;
    let include_schema = !schema_hash_matches(&headers, dataset.schema.schema_hash().0);
    let response_headers = session_headers(&dataset, rows_total, None);

    // 编码在独立任务里写进 duplex，读端再转发到响应体：写阻塞即背压。
    let (sink, mut reader) = tokio::io::duplex(64 * 1024);
    let (tx, mut rx) = tokio::sync::mpsc::channel::<Bytes>(4);

    tokio::spawn(async move {
        let mut buffer = vec![0u8; 16 * 1024];
        loop {
            match reader.read(&mut buffer).await {
                Ok(0) | Err(_) => break,
                Ok(read) => {
                    if tx.send(Bytes::copy_from_slice(&buffer[..read])).await.is_err() {
                        break;
                    }
                }
            }
        }
    });

    tokio::spawn(async move {
        produce_stream(dataset, from, steady_rows, include_schema, sink).await;
    });

    let body = Body::from_stream(async_stream::stream! {
        while let Some(chunk) = rx.recv().await {
            yield Ok::<Bytes, std::io::Error>(chunk);
        }
    });

    let mut response = body.into_response();
    *response.status_mut() = StatusCode::OK;
    *response.headers_mut() = response_headers;
    response
}

/// 生产者：`StreamWriter` 逐帧写出 SCHEMA → DATA… → END。
async fn produce_stream(
    dataset: Arc<Dataset>,
    from: u64,
    steady_rows: u32,
    include_schema: bool,
    sink: tokio::io::DuplexStream,
) {
    let config = StreamConfig {
        frame: FrameConfig {
            steady_rows,
            ..FrameConfig::default()
        },
        ..StreamConfig::default()
    };
    let Ok(mut writer) =
        StreamWriter::new(sink, dataset.schema.clone(), config.clone(), dataset.profile.clone())
            .await
    else {
        return;
    };

    if include_schema && writer.write_schema().await.is_err() {
        return;
    }

    let mut offset = from;
    let mut is_first = true;
    while offset < dataset.rows {
        let Ok(plan) = config.frame.plan(ESTIMATED_ROW_BYTES, is_first) else {
            break;
        };
        let rows = u64::from(plan.rows).min(dataset.rows - offset);
        let batch = dataset.batch.slice(offset as usize, rows as usize);
        if writer.write_batch(&batch).await.is_err() {
            // 客户端断开：直接结束，不再写 END。
            return;
        }
        offset += rows;
        is_first = false;
        tokio::time::sleep(FRAME_INTERVAL).await;
    }

    let _ = writer.finish().await;
}

// ---------------------------------------------------------------- /frames

#[derive(Debug, Default, serde::Deserialize)]
struct FramesQuery {
    offset: Option<String>,
    frame_rows: Option<String>,
}

async fn frames(
    State(app): State<AppState>,
    Path(dataset): Path<String>,
    Query(query): Query<FramesQuery>,
    headers: HeaderMap,
) -> Response {
    let name = dataset.clone();
    let Some(dataset) = app.find(&dataset) else {
        return error_response(ErrorCode::DatasetNotFound, "dataset not found", &name);
    };

    let offset = match parse_u64(query.offset.as_deref(), "offset") {
        Ok(value) => value,
        Err(response) => return response,
    };
    let frame_rows = match query.frame_rows.as_deref() {
        None => DEFAULT_FRAME_ROWS,
        Some(raw) => match parse_frame_rows(raw) {
            Ok(rows) => rows as usize,
            Err(response) => return response,
        },
    };

    let include_schema = !schema_hash_matches(&headers, dataset.schema.schema_hash().0);
    let rows_total = dataset.rows;

    // 单帧响应恒为「SCHEMA（可选）+ 1 个 DATA + END」。
    let mut body: Vec<u8> = Vec::new();
    {
        let mut writer = match StreamWriter::new(
            &mut body,
            dataset.schema.clone(),
            StreamConfig::default(),
            dataset.profile.clone(),
        )
        .await
        {
            Ok(writer) => writer,
            Err(error) => {
                return error_response(
                    ErrorCode::InternalError,
                    &format!("writer init failed: {}", error.detail),
                    &name,
                );
            }
        };

        // StreamWriter 要求先写 SCHEMA；hash 命中时再把这帧从响应体头部裁掉。
        if writer.write_schema().await.is_err() {
            return error_response(ErrorCode::InternalError, "write schema failed", &name);
        }
        if offset < rows_total {
            let rows = (frame_rows as u64).min(rows_total - offset) as usize;
            let batch = dataset.batch.slice(offset as usize, rows);
            if writer.write_batch(&batch).await.is_err() {
                return error_response(ErrorCode::InternalError, "write batch failed", &name);
            }
        }
        if writer.finish().await.is_err() {
            return error_response(ErrorCode::InternalError, "write end failed", &name);
        }
    }

    if !include_schema {
        match strip_first_frame(&body) {
            Some(rest) => body = rest.to_vec(),
            None => {
                return error_response(ErrorCode::InternalError, "malformed frame body", &name);
            }
        }
    }

    let mut response = Body::from(body).into_response();
    *response.status_mut() = StatusCode::OK;
    *response.headers_mut() = session_headers(&dataset, rows_total, Some(offset));
    response
}

/// 跳过开头的第一个帧，返回剩余字节（用于省略 SCHEMA 帧）。
fn strip_first_frame(body: &[u8]) -> Option<&[u8]> {
    let header = FrameHeader::decode(body.get(..FRAME_HEADER_LEN)?).ok()?;
    body.get(header.total_len()..)
}

// ---------------------------------------------------------------- 公共辅助

impl AppState {
    fn find(&self, name: &str) -> Option<Arc<Dataset>> {
        (name == "sales").then(|| Arc::clone(&self.dataset))
    }
}

fn parse_u64(raw: Option<&str>, field: &str) -> Result<u64, Response> {
    match raw {
        None => Ok(0),
        Some(raw) => raw.trim().parse::<u64>().map_err(|_| {
            error_response(
                ErrorCode::InvalidQuery,
                &format!("`{field}` must be a non-negative integer"),
                "sales",
            )
        }),
    }
}

fn parse_frame_rows(raw: &str) -> Result<u32, Response> {
    let rows = raw.trim().parse::<usize>().map_err(|_| {
        error_response(
            ErrorCode::InvalidQuery,
            "`frame_rows` must be an integer in [500, 4000]",
            "sales",
        )
    })?;
    if !FRAME_ROWS_RANGE.contains(&rows) {
        return Err(error_response(
            ErrorCode::InvalidQuery,
            "`frame_rows` must be an integer in [500, 4000]",
            "sales",
        ));
    }
    Ok(rows as u32)
}

fn schema_hash_matches(headers: &HeaderMap, current: u64) -> bool {
    let Some(raw) = headers
        .get("x-speedteam-schema-hash")
        .and_then(|value| value.to_str().ok())
    else {
        return false;
    };
    let normalized = raw.trim().trim_start_matches("0x");
    u64::from_str_radix(normalized, 16).is_ok_and(|value| value == current)
}

/// 两个端点统一的响应头（与协议文档一致，缺一不可）。
fn session_headers(dataset: &Dataset, rows_total: u64, row_offset: Option<u64>) -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/vnd.speedteam.arrow-stream;v=1"),
    );
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(
        HeaderName::from_static("x-accel-buffering"),
        HeaderValue::from_static("no"),
    );
    headers.insert(
        HeaderName::from_static("x-speedteam-schema-hash"),
        HeaderValue::from_str(&dataset.schema.schema_hash().to_hex()).expect("hex hash"),
    );
    headers.insert(
        HeaderName::from_static("x-speedteam-schema-version"),
        HeaderValue::from_str(&dataset.schema.schema_version().to_string()).expect("version"),
    );
    headers.insert(
        HeaderName::from_static("x-speedteam-codec-profile"),
        HeaderValue::from_static("v3"),
    );
    headers.insert(
        HeaderName::from_static("x-speedteam-rows-total"),
        HeaderValue::from_str(&rows_total.to_string()).expect("rows total"),
    );
    if let Some(offset) = row_offset {
        headers.insert(
            HeaderName::from_static("x-speedteam-row-offset"),
            HeaderValue::from_str(&offset.to_string()).expect("row offset"),
        );
    }
    headers
}

/// 开流前错误：HTTP 状态码 + JSON `ErrorBody`。
fn error_response(code: ErrorCode, message: &str, dataset: &str) -> Response {
    let status = code
        .http_status()
        .and_then(|value| StatusCode::from_u16(value).ok())
        .unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    let mut response = Json(ErrorBody::new(code, message, dataset)).into_response();
    *response.status_mut() = status;
    response
}

// ---------------------------------------------------------------- 静态页面

/// 托管 `examples/sdk-minimal/web/dist`（`pnpm build` 的产物）。
async fn static_file(uri: axum::http::Uri) -> Response {
    let root: PathBuf = FsPath::new(env!("CARGO_MANIFEST_DIR")).join("../web/dist");
    let path = uri.path();
    let relative = if path == "/" {
        "index.html"
    } else {
        path.trim_start_matches('/')
    };
    if relative.contains("..") {
        return (StatusCode::NOT_FOUND, "not found").into_response();
    }
    let file = root.join(relative);
    match tokio::fs::read(&file).await {
        Ok(bytes) => {
            let mime = match file.extension().and_then(|value| value.to_str()) {
                Some("html") => "text/html; charset=utf-8",
                Some("js") | Some("mjs") => "text/javascript; charset=utf-8",
                Some("css") => "text/css; charset=utf-8",
                Some("json") | Some("map") => "application/json",
                Some("svg") => "image/svg+xml",
                Some("png") => "image/png",
                Some("wasm") => "application/wasm",
                _ => "application/octet-stream",
            };
            ([(header::CONTENT_TYPE, mime)], bytes).into_response()
        }
        Err(_) => (
            StatusCode::NOT_FOUND,
            "web/dist 不存在：先在 examples/sdk-minimal/web 执行 `pnpm build`",
        )
            .into_response(),
    }
}

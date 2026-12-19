//! 健康检查：`/healthz`（存活）与 `/readyz`（夹具已加载且全部非空）。

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::Json;
use serde::Serialize;

use crate::AppState;

#[derive(Debug, Serialize)]
pub struct HealthBody {
    pub status: &'static str,
}

#[derive(Debug, Serialize)]
pub struct ReadyBody {
    pub status: &'static str,
    pub datasets: usize,
    pub total_rows: u64,
    pub empty_datasets: Vec<String>,
}

/// 进程存活即 200，不检查数据。
pub async fn healthz() -> impl IntoResponse {
    (StatusCode::OK, Json(HealthBody { status: "ok" }))
}

/// 至少一个数据集且全部 `row_count > 0` 才 200。
pub async fn readyz(State(state): State<AppState>) -> impl IntoResponse {
    let stats = state.registry.stats();
    if state.registry.is_ready() {
        (
            StatusCode::OK,
            Json(ReadyBody {
                status: "ready",
                datasets: stats.datasets,
                total_rows: stats.total_rows,
                empty_datasets: stats.empty_datasets,
            }),
        )
    } else {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(ReadyBody {
                status: "not_ready",
                datasets: stats.datasets,
                total_rows: stats.total_rows,
                empty_datasets: stats.empty_datasets,
            }),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{build_router, ServerConfig};
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use http_body_util::BodyExt;
    use speedteam_dataset::DatasetRegistry;
    use tower::ServiceExt;

    fn state_with(root: &std::path::Path) -> AppState {
        let registry = DatasetRegistry::load(root).expect("registry loads");
        AppState::from_registry(registry, ServerConfig::for_tests(root))
    }

    async fn get(app: axum::Router, uri: &str) -> (StatusCode, serde_json::Value) {
        let response = app
            .oneshot(Request::builder().uri(uri).body(Body::empty()).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        let json = serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null);
        (status, json)
    }

    #[tokio::test]
    async fn healthz_is_always_ok() {
        let dir = tempfile::tempdir().unwrap();
        let app = build_router(state_with(dir.path()));
        let (status, body) = get(app, "/healthz").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["status"], "ok");
    }

    #[tokio::test]
    async fn readyz_is_503_without_datasets() {
        let dir = tempfile::tempdir().unwrap();
        let app = build_router(state_with(dir.path()));
        let (status, body) = get(app, "/readyz").await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(body["status"], "not_ready");
        assert_eq!(body["datasets"], 0);
    }

    #[tokio::test]
    async fn readyz_is_200_when_all_datasets_have_rows() {
        let dir = tempfile::tempdir().unwrap();
        write_parquet(&dir.path().join("sales.parquet"), 2_500);
        let app = build_router(state_with(dir.path()));
        let (status, body) = get(app, "/readyz").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["status"], "ready");
        assert_eq!(body["datasets"], 1);
        assert_eq!(body["total_rows"], 2_500);
        assert_eq!(body["empty_datasets"].as_array().unwrap().len(), 0);
    }

    #[tokio::test]
    async fn readyz_is_503_when_a_dataset_is_empty() {
        let dir = tempfile::tempdir().unwrap();
        write_parquet(&dir.path().join("sales.parquet"), 10);
        write_parquet(&dir.path().join("empty.parquet"), 0);
        let app = build_router(state_with(dir.path()));
        let (status, body) = get(app, "/readyz").await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(body["empty_datasets"], serde_json::json!(["empty"]));
    }

    fn write_parquet(path: &std::path::Path, rows: i64) {
        use arrow::array::{ArrayRef, Int64Array};
        use arrow::datatypes::{DataType, Field, Schema};
        use arrow::record_batch::RecordBatch;
        use parquet::arrow::ArrowWriter;
        use std::fs::File;
        use std::sync::Arc;

        let schema = Arc::new(Schema::new(vec![Field::new("id", DataType::Int64, false)]));
        let ids: ArrayRef = Arc::new(Int64Array::from_iter_values(0..rows));
        let batch = RecordBatch::try_new(schema.clone(), vec![ids]).unwrap();
        let mut writer = ArrowWriter::try_new(File::create(path).unwrap(), schema, None).unwrap();
        if rows > 0 {
            writer.write(&batch).unwrap();
        }
        writer.close().unwrap();
    }
}

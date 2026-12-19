//! Speedteam HTTP 服务。
//!
//! 首期骨架只暴露 `/healthz` 与 `/readyz`；流式接口在 ADR v1.1 定稿后接入。

pub mod config;
pub mod routes;

use std::sync::Arc;

use axum::routing::get;
use axum::Router;
use speedteam_dataset::{DatasetError, DatasetRegistry};

pub use config::{ConfigError, ServerConfig};

/// 进程级共享状态。
#[derive(Clone)]
pub struct AppState {
    pub registry: Arc<DatasetRegistry>,
    pub config: Arc<ServerConfig>,
}

impl AppState {
    /// 按配置加载数据集注册表；数据根目录非法时启动失败（fail fast）。
    pub fn new(config: ServerConfig) -> Result<Self, DatasetError> {
        let registry = DatasetRegistry::load(&config.data_root)?;
        Ok(Self::from_registry(registry, config))
    }

    pub fn from_registry(registry: DatasetRegistry, config: ServerConfig) -> Self {
        Self {
            registry: Arc::new(registry),
            config: Arc::new(config),
        }
    }
}

pub fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(routes::health::healthz))
        .route("/readyz", get(routes::health::readyz))
        .with_state(state)
}

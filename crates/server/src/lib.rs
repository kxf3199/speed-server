//! Speedteam HTTP 服务。
//!
//! 已实现：`/healthz`、`/readyz`、`/api/v2/datasets/{dataset}/stream`、
//! `/api/v2/datasets/{dataset}/frames`。

pub mod config;
pub mod routes;
pub mod session;
pub mod stream;

use std::sync::Arc;

use axum::routing::get;
use axum::Router;
use speedteam_dataset::{DatasetError, DatasetRegistry};
use tokio::sync::watch;

pub use config::{ConfigError, ServerConfig};

/// 进程级共享状态。
#[derive(Clone)]
pub struct AppState {
    pub registry: Arc<DatasetRegistry>,
    pub config: Arc<ServerConfig>,
    /// 优雅停机信号：置 `true` 后所有活跃流用 END(`server_shutdown`) 收尾。
    pub shutdown: watch::Receiver<bool>,
    /// 持有发送端，避免 `changed()` 因发送端提前释放而立即返回。
    shutdown_tx: watch::Sender<bool>,
    /// `/stream` 并发上限（ADR v1.5 §8.2），许可随响应体释放。
    pub stream_slots: Arc<tokio::sync::Semaphore>,
}

impl AppState {
    /// 按配置加载数据集注册表；数据根目录非法时启动失败（fail fast）。
    pub fn new(config: ServerConfig) -> Result<Self, DatasetError> {
        let (shutdown_tx, shutdown) = watch::channel(false);
        let registry = DatasetRegistry::load(&config.data_root)?;
        Ok(Self::from_registry_with_shutdown(
            registry,
            config,
            shutdown,
            shutdown_tx,
        ))
    }

    pub fn from_registry(registry: DatasetRegistry, config: ServerConfig) -> Self {
        let (shutdown_tx, shutdown) = watch::channel(false);
        Self::from_registry_with_shutdown(registry, config, shutdown, shutdown_tx)
    }

    pub fn from_registry_with_shutdown(
        registry: DatasetRegistry,
        config: ServerConfig,
        shutdown: watch::Receiver<bool>,
        shutdown_tx: watch::Sender<bool>,
    ) -> Self {
        let stream_slots = Arc::new(tokio::sync::Semaphore::new(config.max_concurrent_streams));
        Self {
            registry: Arc::new(registry),
            config: Arc::new(config),
            shutdown,
            shutdown_tx,
            stream_slots,
        }
    }

    /// 供入口/测试触发优雅停机。
    pub fn shutdown_sender(&self) -> watch::Sender<bool> {
        self.shutdown_tx.clone()
    }
}

pub fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(routes::health::healthz))
        .route("/readyz", get(routes::health::readyz))
        .route(
            "/api/v2/datasets/{dataset}/stream",
            get(routes::stream::stream),
        )
        .route(
            "/api/v2/datasets/{dataset}/frames",
            get(routes::frames::frames),
        )
        .with_state(state)
}

//! 服务入口：环境变量配置 + 结构化 JSON 日志 + 优雅停机。

use std::error::Error;

use speedteam_server::{build_router, AppState, ServerConfig};
use tracing_subscriber::EnvFilter;

fn main() -> Result<(), Box<dyn Error>> {
    init_tracing();

    let config = ServerConfig::from_env()?;
    // ADR v1.6 §8.2：async reactor 固定 2 线程；压缩一律在阻塞池执行，不占 reactor。
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .worker_threads(ASYNC_WORKER_THREADS)
        .max_blocking_threads(config.blocking_threads)
        .build()?;
    runtime.block_on(run(config))
}

async fn run(config: ServerConfig) -> Result<(), Box<dyn Error>> {
    let bind = config.bind;
    let data_root = config.data_root.clone();
    let table_stream_enabled = config.table_stream_enabled;

    let state = AppState::new(config)?;
    let shutdown_tx = state.shutdown_sender();
    let stats = state.registry.stats();

    let listener = tokio::net::TcpListener::bind(bind).await?;
    tracing::info!(
        bind = %bind,
        data_root = %data_root.display(),
        datasets = stats.datasets,
        total_rows = stats.total_rows,
        table_stream_enabled,
        "speedteam-server listening"
    );

    axum::serve(listener, build_router(state))
        .with_graceful_shutdown(async move {
            shutdown_signal().await;
            // 先通知活跃流写 END(server_shutdown)，再停止接收新连接。
            let _ = shutdown_tx.send(true);
        })
        .await?;

    tracing::info!("speedteam-server stopped");
    Ok(())
}

/// async reactor 固定 2 线程（ADR v1.6 §8.2）。
const ASYNC_WORKER_THREADS: usize = 2;

fn init_tracing() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt()
        .json()
        .with_env_filter(filter)
        .with_target(true)
        .init();
}

/// SIGTERM / SIGINT 触发优雅停机；活跃流由 `AppState.shutdown` 收尾。
async fn shutdown_signal() {
    let ctrl_c = async {
        tokio::signal::ctrl_c()
            .await
            .expect("failed to install Ctrl+C handler");
    };

    #[cfg(unix)]
    let terminate = async {
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("failed to install SIGTERM handler")
            .recv()
            .await;
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => tracing::info!("received SIGINT"),
        _ = terminate => tracing::info!("received SIGTERM"),
    }
}

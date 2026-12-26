//! speedteam-account 服务入口：迁移 → 可选种子 → HTTP 服务。

use std::error::Error;

use speedteam_account::config::Config;
use speedteam_account::{seed, AppState};
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    init_tracing();
    let mut do_seed = false;
    let mut demo_users = 0usize;
    let mut migrate_only = false;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--seed" => do_seed = true,
            "--demo-users" => {
                demo_users = args.next().and_then(|v| v.parse().ok()).unwrap_or(0);
            }
            "--migrate-only" => migrate_only = true,
            "--help" | "-h" => {
                println!(
                    "用法: speedteam-account [--seed] [--demo-users N] [--migrate-only]\n\
                     环境变量见 deploy/account/env.example"
                );
                return Ok(());
            }
            other => {
                eprintln!("未知参数: {other}");
                std::process::exit(2);
            }
        }
    }

    let config = Config::from_env()?;
    let bind = config.bind;
    let state = AppState::new(config).await?;
    tracing::info!(%bind, "数据库迁移完成");

    if do_seed {
        let report = seed::seed(&state.pool, demo_users).await?;
        tracing::info!(special = report.special, demo = report.demo, "种子数据完成");
    }
    if migrate_only {
        return Ok(());
    }

    let listener = tokio::net::TcpListener::bind(bind).await?;
    tracing::info!(%bind, mail_mode = state.mailer.mode(), "speedteam-account listening");
    axum::serve(listener, speedteam_account::build_router(state))
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    Ok(())
}

fn init_tracing() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(true)
        .init();
}

async fn shutdown_signal() {
    let ctrl_c = async {
        tokio::signal::ctrl_c().await.expect("安装 Ctrl+C 处理失败");
    };
    #[cfg(unix)]
    let terminate = async {
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("安装 SIGTERM 处理失败")
            .recv()
            .await;
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        _ = ctrl_c => tracing::info!("收到 SIGINT"),
        _ = terminate => tracing::info!("收到 SIGTERM"),
    }
}

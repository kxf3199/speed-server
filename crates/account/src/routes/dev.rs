//! 仅开发模式：查看 outbox 最近邮件（生产环境 404）。

use axum::extract::State;
use axum::Json;
use serde_json::json;

use crate::error::{AppError, AppResult};
use crate::mail;
use crate::AppState;

pub async fn outbox(State(state): State<AppState>) -> AppResult<Json<serde_json::Value>> {
    if !state.cfg.dev_outbox_enabled() {
        return Err(AppError::not_found("页面不存在"));
    }
    let mails = mail::list_outbox(&state.cfg.outbox_dir, 20)
        .await
        .map_err(|err| AppError::internal(err.to_string()))?;
    Ok(Json(json!({
        "mode": "outbox",
        "dir": state.cfg.outbox_dir.display().to_string(),
        "mails": mails,
    })))
}

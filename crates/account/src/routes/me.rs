//! 个人中心：资料、改密、我的会话（P1）。

use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::Json;
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

use crate::audit::{self, NewAudit};
use crate::error::{AppError, AppResult};
use crate::routes::json_no_cookie;
use crate::security;
use crate::service;
use crate::{client_ip, user_agent, AppState, AuthUser};

pub async fn get_me(
    State(state): State<AppState>,
    auth: AuthUser,
) -> AppResult<Json<serde_json::Value>> {
    let active = service::active_session_count(&state.pool, auth.user.id).await?;
    let mut body = auth.user.me_json();
    body["active_sessions"] = json!(active);
    body["mail_mode"] = json!(state.mailer.mode());
    Ok(Json(body))
}

#[derive(Deserialize)]
pub struct ChangePasswordReq {
    pub current_password: String,
    pub new_password: String,
}

pub async fn change_password(
    State(state): State<AppState>,
    auth: AuthUser,
    headers: HeaderMap,
    Json(req): Json<ChangePasswordReq>,
) -> AppResult<axum::response::Response> {
    let ok = security::verify_password(
        &state.password_sem,
        &req.current_password,
        &auth.user.password_hash,
    )
    .await;
    if !ok {
        return Err(
            AppError::bad_request("WRONG_CURRENT_PASSWORD", "当前密码不正确")
                .field("current_password", "当前密码不正确"),
        );
    }
    if req.new_password == req.current_password {
        return Err(
            AppError::bad_request("SAME_AS_OLD", "新密码不能与当前密码相同")
                .field("new_password", "新密码不能与当前密码相同"),
        );
    }
    if let Some(msg) = security::validate_password(&req.new_password, &auth.user.email) {
        return Err(AppError::bad_request("WEAK_PASSWORD", msg).field("new_password", msg));
    }
    let password_hash = security::hash_password(&state.password_sem, &req.new_password).await?;

    let mut tx = state.pool.begin().await?;
    let new_version: i64 = sqlx::query_scalar(
        "UPDATE users SET password_hash = $2, password_updated_at = now(), \
                token_version = token_version + 1 WHERE id = $1 RETURNING token_version",
    )
    .bind(auth.user.id)
    .bind(&password_hash)
    .fetch_one(&mut *tx)
    .await?;
    let revoked = service::revoke_other_sessions(&mut tx, auth.user.id, auth.session_id).await?;
    sqlx::query("UPDATE sessions SET token_version = $2 WHERE id = $1")
        .bind(auth.session_id)
        .bind(new_version)
        .execute(&mut *tx)
        .await?;
    let ip = client_ip(&headers);
    let ua = user_agent(&headers);
    let mut entry = NewAudit::new("user.password.change");
    entry.actor_id = Some(auth.user.id);
    entry.actor_email = &auth.user.email;
    entry.actor_name = &auth.user.display_name;
    entry.target_type = "user";
    entry.target_id = Some(auth.user.id);
    entry.target_label = &auth.user.email;
    entry.ip = &ip;
    entry.user_agent = &ua;
    entry.detail = json!({ "sessions_revoked": revoked });
    audit::append_tx(&mut tx, entry).await?;
    tx.commit().await?;

    Ok(json_no_cookie(
        StatusCode::OK,
        json!({ "message": "密码已修改，其他设备已退出", "other_sessions_revoked": revoked }),
    ))
}

#[derive(sqlx::FromRow)]
struct MySession {
    id: Uuid,
    ip: String,
    user_agent: String,
    created_at: DateTime<Utc>,
    last_seen_at: DateTime<Utc>,
    expires_at: DateTime<Utc>,
}

pub async fn list_sessions(
    State(state): State<AppState>,
    auth: AuthUser,
) -> AppResult<Json<serde_json::Value>> {
    let rows: Vec<MySession> = sqlx::query_as(
        "SELECT id, ip, user_agent, created_at, last_seen_at, expires_at FROM sessions \
         WHERE user_id = $1 AND revoked_at IS NULL AND expires_at > now() \
         ORDER BY last_seen_at DESC",
    )
    .bind(auth.user.id)
    .fetch_all(&state.pool)
    .await?;
    let body = rows
        .into_iter()
        .map(|s| {
            json!({
                "id": s.id,
                "ip": s.ip,
                "user_agent": s.user_agent,
                "created_at": s.created_at,
                "last_seen_at": s.last_seen_at,
                "expires_at": s.expires_at,
                "current": s.id == auth.session_id,
            })
        })
        .collect::<Vec<_>>();
    Ok(Json(json!({ "sessions": body })))
}

pub async fn delete_session(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id): Path<Uuid>,
) -> AppResult<StatusCode> {
    let owner: Option<i64> = sqlx::query_scalar("SELECT user_id FROM sessions WHERE id = $1")
        .bind(id)
        .fetch_optional(&state.pool)
        .await?;
    match owner {
        Some(owner) if owner == auth.user.id => {
            service::revoke_session(&state.pool, id).await?;
            Ok(StatusCode::NO_CONTENT)
        }
        Some(_) => Err(AppError::forbidden("FORBIDDEN", "不能操作他人的会话")),
        None => Err(AppError::not_found("会话不存在")),
    }
}

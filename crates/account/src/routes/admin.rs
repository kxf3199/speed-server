//! 管理后台：用户列表/详情/状态/批量/重置密码/强制下线/角色/审计/导出。

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use chrono::{DateTime, Duration, Utc};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::audit::{self, NewAudit};
use crate::error::{AppError, AppResult};
use crate::mail;
use crate::permissions::{Role, MATRIX};
use crate::service;
use crate::{client_ip, require_admin, require_staff, user_agent, AppState, AuthUser};

const ADMIN_LOCK_KEY: i64 = 774_411;

// ---------------- 用户列表 ----------------

#[derive(Debug, Deserialize)]
pub struct UserListQuery {
    pub q: Option<String>,
    pub status: Option<String>,
    pub role: Option<String>,
    pub range: Option<i64>,
    pub page: Option<i64>,
    pub page_size: Option<i64>,
}

pub struct ListFilters {
    pub q: Option<String>,
    pub status: Option<String>,
    pub role: Option<String>,
    pub range_days: Option<i64>,
}

impl UserListQuery {
    fn filters(&self) -> AppResult<ListFilters> {
        let status = match self.status.as_deref() {
            None | Some("") => None,
            Some(v @ ("active" | "pending" | "disabled")) => Some(v.to_string()),
            Some(_) => return Err(AppError::bad_request("INVALID_QUERY", "状态筛选非法")),
        };
        let role = match self.role.as_deref() {
            None | Some("") => None,
            Some(v @ ("user" | "operator" | "admin")) => Some(v.to_string()),
            Some(_) => return Err(AppError::bad_request("INVALID_QUERY", "角色筛选非法")),
        };
        let range_days = match self.range {
            None | Some(0) => None,
            Some(v @ (7 | 30 | 90 | 180)) => Some(v),
            Some(_) => return Err(AppError::bad_request("INVALID_QUERY", "时间范围非法")),
        };
        Ok(ListFilters {
            q: self
                .q
                .as_deref()
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .map(str::to_string),
            status,
            role,
            range_days,
        })
    }
}

fn page_size(raw: Option<i64>, default: i64) -> AppResult<i64> {
    match raw {
        None => Ok(default),
        Some(v @ (25 | 200)) => Ok(v),
        Some(_) => Err(AppError::bad_request(
            "INVALID_QUERY",
            "page_size 仅支持 25 或 200",
        )),
    }
}

#[derive(sqlx::FromRow)]
struct UserListRow {
    id: i64,
    email: String,
    display_name: String,
    status: String,
    role: String,
    created_at: DateTime<Utc>,
    last_login_at: Option<DateTime<Utc>>,
    email_verified_at: Option<DateTime<Utc>>,
    require_password_reset: bool,
    failed_login_count: i32,
}

pub async fn list_users(
    State(state): State<AppState>,
    auth: AuthUser,
    Query(query): Query<UserListQuery>,
) -> AppResult<Json<Value>> {
    require_staff(&auth)?;
    let filters = query.filters()?;
    let page = query.page.unwrap_or(1).max(1);
    let size = page_size(query.page_size, 25)?;
    let offset = (page - 1) * size;

    let total: i64 = sqlx::query_scalar(
        r#"SELECT count(*) FROM users
           WHERE ($1::text IS NULL OR email ILIKE '%' || $1 || '%' OR display_name ILIKE '%' || $1 || '%' OR id::text = $1)
             AND ($2::text IS NULL OR status = $2)
             AND ($3::text IS NULL OR role = $3)
             AND ($4::bigint IS NULL OR created_at >= now() - make_interval(days => $4::int))"#,
    )
    .bind(filters.q.as_deref())
    .bind(filters.status.as_deref())
    .bind(filters.role.as_deref())
    .bind(filters.range_days)
    .fetch_one(&state.pool)
    .await?;

    let users_total: i64 = sqlx::query_scalar("SELECT count(*) FROM users")
        .fetch_one(&state.pool)
        .await?;

    let rows: Vec<UserListRow> = sqlx::query_as(
        r#"SELECT id, email, display_name, status, role, created_at, last_login_at,
                  email_verified_at, require_password_reset, failed_login_count
           FROM users
           WHERE ($1::text IS NULL OR email ILIKE '%' || $1 || '%' OR display_name ILIKE '%' || $1 || '%' OR id::text = $1)
             AND ($2::text IS NULL OR status = $2)
             AND ($3::text IS NULL OR role = $3)
             AND ($4::bigint IS NULL OR created_at >= now() - make_interval(days => $4::int))
           ORDER BY created_at DESC, id DESC
           LIMIT $5 OFFSET $6"#,
    )
    .bind(filters.q.as_deref())
    .bind(filters.status.as_deref())
    .bind(filters.role.as_deref())
    .bind(filters.range_days)
    .bind(size)
    .bind(offset)
    .fetch_all(&state.pool)
    .await?;

    let rows = rows
        .into_iter()
        .map(|u| {
            let name = if u.display_name.trim().is_empty() {
                u.email.split('@').next().unwrap_or(&u.email).to_string()
            } else {
                u.display_name.clone()
            };
            json!({
                "id": u.id,
                "email": u.email,
                "name": name,
                "status": u.status,
                "role": u.role,
                "created_at": u.created_at,
                "last_login_at": u.last_login_at,
                "email_verified_at": u.email_verified_at,
                "require_password_reset": u.require_password_reset,
                "failed_login_count": u.failed_login_count,
            })
        })
        .collect::<Vec<_>>();

    Ok(Json(json!({
        "rows": rows,
        "total": total,
        "users_total": users_total,
        "page": page,
        "page_size": size,
    })))
}

// ---------------- 用户详情 ----------------

pub async fn get_user(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id): Path<i64>,
) -> AppResult<Json<Value>> {
    require_staff(&auth)?;
    let user = service::find_user_by_id(&state.pool, id)
        .await?
        .ok_or_else(|| AppError::not_found("用户不存在"))?;
    let active = service::active_session_count(&state.pool, user.id).await?;
    let recent: Vec<(i64, String, DateTime<Utc>, String, String, String)> = sqlx::query_as(
        "SELECT seq, action, occurred_at, actor_email, actor_name, result FROM audit_log \
         WHERE target_type = 'user' AND target_id = $1 ORDER BY occurred_at DESC, seq DESC LIMIT 5",
    )
    .bind(user.id)
    .fetch_all(&state.pool)
    .await?;
    let recent = recent
        .into_iter()
        .map(|(seq, action, occurred_at, actor_email, actor_name, result)| {
            json!({
                "seq": seq, "action": action, "occurred_at": occurred_at,
                "actor_email": actor_email,
                "actor_name": if actor_name.is_empty() { actor_email.clone() } else { actor_name },
                "result": result,
            })
        })
        .collect::<Vec<_>>();

    Ok(Json(json!({
        "id": user.id,
        "email": user.email,
        "name": user.display(),
        "status": user.status,
        "role": user.role,
        "created_at": user.created_at,
        "email_verified_at": user.email_verified_at,
        "last_login_at": user.last_login_at,
        "failed_login_count": user.failed_login_count,
        "locked_until": user.locked_until,
        "active_sessions": active,
        "password_updated_at": user.password_updated_at,
        "require_password_reset": user.require_password_reset,
        "recent_audit": recent,
    })))
}

// ---------------- 状态变更 ----------------

#[derive(Debug, Deserialize)]
pub struct StatusReq {
    pub status: String,
    #[serde(default)]
    pub reason: Option<String>,
}

pub async fn update_status(
    State(state): State<AppState>,
    auth: AuthUser,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(req): Json<StatusReq>,
) -> AppResult<Json<Value>> {
    require_admin(&auth)?;
    let reason = req.reason.clone().unwrap_or_default();
    let result = apply_status(
        &state,
        &auth.user,
        id,
        &req.status,
        &reason,
        &client_ip(&headers),
        &user_agent(&headers),
    )
    .await?;
    Ok(Json(result))
}

pub async fn apply_status(
    state: &AppState,
    actor: &crate::models::User,
    target_id: i64,
    status: &str,
    reason: &str,
    ip: &str,
    ua: &str,
) -> AppResult<Value> {
    if !matches!(status, "active" | "disabled") {
        return Err(
            AppError::unprocessable("VALIDATION_FAILED", "状态仅支持 active / disabled")
                .field("status", "状态非法"),
        );
    }
    let target = service::find_user_by_id(&state.pool, target_id)
        .await?
        .ok_or_else(|| AppError::not_found("用户不存在"))?;
    if target.id == actor.id {
        return Err(AppError::conflict(
            "SELF_OPERATION_NOT_ALLOWED",
            "不能停用当前登录账号",
        ));
    }
    if target.status == status {
        return Err(AppError::conflict("NO_CHANGE", "账号已是该状态"));
    }
    if status == "active" && target.status != "disabled" {
        return Err(AppError::conflict("NO_CHANGE", "待激活账号需通过邮件激活"));
    }
    let trimmed_reason = reason.trim();
    if status == "disabled" && !(4..=100).contains(&trimmed_reason.chars().count()) {
        return Err(
            AppError::unprocessable("VALIDATION_FAILED", "请填写 4–100 字的停用原因")
                .field("reason", "请填写 4–100 字的停用原因"),
        );
    }

    let mut tx = state.pool.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock($1)")
        .bind(ADMIN_LOCK_KEY)
        .execute(&mut *tx)
        .await?;
    if status == "disabled" && target.role == "admin" {
        let active_admins: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM users WHERE role = 'admin' AND status = 'active'",
        )
        .fetch_one(&mut *tx)
        .await?;
        if active_admins <= 1 {
            return Err(AppError::conflict(
                "LAST_ADMIN_PROTECTED",
                "至少保留一名管理员",
            ));
        }
    }

    let revoked = if status == "disabled" {
        sqlx::query(
            "UPDATE users SET status = 'disabled', token_version = token_version + 1 WHERE id = $1",
        )
        .bind(target.id)
        .execute(&mut *tx)
        .await?;
        service::revoke_all_sessions(&mut tx, target.id).await?
    } else {
        sqlx::query("UPDATE users SET status = 'active' WHERE id = $1")
            .bind(target.id)
            .execute(&mut *tx)
            .await?;
        0
    };

    let action = if status == "disabled" {
        "admin.user.disable"
    } else {
        "admin.user.enable"
    };
    let mut entry = NewAudit::new(action);
    entry.actor_id = Some(actor.id);
    entry.actor_email = &actor.email;
    entry.actor_name = &actor.display_name;
    entry.target_type = "user";
    entry.target_id = Some(target.id);
    entry.target_label = &target.email;
    entry.ip = ip;
    entry.user_agent = ua;
    entry.reason = trimmed_reason;
    entry.detail = json!({ "from": target.status, "to": status, "sessions_revoked": revoked });
    let record = audit::append_tx(&mut tx, entry).await?;
    tx.commit().await?;

    Ok(json!({
        "id": target.id,
        "status": status,
        "sessions_revoked": revoked,
        "audit_seq": record.seq,
    }))
}

// ---------------- 批量状态 ----------------

#[derive(Debug, Deserialize)]
pub struct BulkStatusReq {
    pub ids: Vec<i64>,
    pub status: String,
    #[serde(default)]
    pub reason: Option<String>,
}

pub async fn bulk_status(
    State(state): State<AppState>,
    auth: AuthUser,
    headers: HeaderMap,
    Json(req): Json<BulkStatusReq>,
) -> AppResult<Response> {
    require_admin(&auth)?;
    if req.ids.is_empty() {
        return Err(AppError::bad_request(
            "EMPTY_SELECTION",
            "请选择至少一个用户",
        ));
    }
    if req.ids.len() > 200 {
        return Err(AppError::bad_request(
            "TOO_MANY_ITEMS",
            "单次最多 200 个用户",
        ));
    }
    if req.status == "disabled" {
        let reason = req.reason.as_deref().unwrap_or("").trim();
        if !(4..=100).contains(&reason.chars().count()) {
            return Err(
                AppError::unprocessable("VALIDATION_FAILED", "请填写 4–100 字的停用原因")
                    .field("reason", "请填写 4–100 字的停用原因"),
            );
        }
    }
    let ip = client_ip(&headers);
    let ua = user_agent(&headers);
    let mut success = Vec::new();
    let mut skipped = Vec::new();
    let mut failed = Vec::new();
    for id in req.ids {
        match apply_status(
            &state,
            &auth.user,
            id,
            &req.status,
            req.reason.as_deref().unwrap_or(""),
            &ip,
            &ua,
        )
        .await
        {
            Ok(_) => success.push(id),
            Err(err) if err.code == "NO_CHANGE" => skipped.push(json!({
                "id": id, "reason": "已是该状态",
            })),
            Err(err) => failed.push(json!({ "id": id, "reason": err.message })),
        }
    }
    Ok((
        StatusCode::MULTI_STATUS,
        Json(json!({ "success": success, "skipped": skipped, "failed": failed })),
    )
        .into_response())
}

// ---------------- 管理员重置密码 ----------------

pub async fn reset_password(
    State(state): State<AppState>,
    auth: AuthUser,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> AppResult<Json<Value>> {
    require_admin(&auth)?;
    let target = service::find_user_by_id(&state.pool, id)
        .await?
        .ok_or_else(|| AppError::not_found("用户不存在"))?;
    if target.status == "pending" {
        return Err(AppError::conflict(
            "PENDING_USER",
            "该账号尚未激活，请先重发激活邮件",
        ));
    }
    let ip = client_ip(&headers);
    let ua = user_agent(&headers);
    let mut tx = state.pool.begin().await?;
    sqlx::query(
        "UPDATE users SET require_password_reset = true, token_version = token_version + 1 WHERE id = $1",
    )
    .bind(target.id)
    .execute(&mut *tx)
    .await?;
    let revoked = service::revoke_all_sessions(&mut tx, target.id).await?;
    let (token, _) = service::issue_token(&mut tx, target.id, "reset", 30, &ip).await?;
    let link = mail::reset_link(&state.cfg.public_base_url, &token);
    if let Err(err) = state
        .mailer
        .send(&mail::reset_mail(&target.email, &link))
        .await
    {
        tx.rollback().await.ok();
        tracing::error!(error = %err, "管理员重置密码邮件发送失败");
        return Err(AppError::bad_gateway(
            "MAIL_SEND_FAILED",
            "邮件发送失败，请检查 SMTP 配置",
        ));
    }
    let mut entry = NewAudit::new("admin.user.password_reset");
    entry.actor_id = Some(auth.user.id);
    entry.actor_email = &auth.user.email;
    entry.actor_name = &auth.user.display_name;
    entry.target_type = "user";
    entry.target_id = Some(target.id);
    entry.target_label = &target.email;
    entry.ip = &ip;
    entry.user_agent = &ua;
    entry.detail =
        json!({ "sessions_revoked": revoked, "ttl_minutes": 30, "require_password_reset": true });
    let record = audit::append_tx(&mut tx, entry).await?;
    tx.commit().await?;

    Ok(Json(json!({
        "email": target.email,
        "sessions_revoked": revoked,
        "ttl_minutes": 30,
        "audit_seq": record.seq,
    })))
}

// ---------------- 强制下线 ----------------

pub async fn revoke_sessions(
    State(state): State<AppState>,
    auth: AuthUser,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> AppResult<Json<Value>> {
    require_admin(&auth)?;
    let target = service::find_user_by_id(&state.pool, id)
        .await?
        .ok_or_else(|| AppError::not_found("用户不存在"))?;
    let mut tx = state.pool.begin().await?;
    let revoked = service::revoke_all_sessions(&mut tx, target.id).await?;
    let ip = client_ip(&headers);
    let ua = user_agent(&headers);
    let mut entry = NewAudit::new("admin.user.sessions_revoke");
    entry.actor_id = Some(auth.user.id);
    entry.actor_email = &auth.user.email;
    entry.actor_name = &auth.user.display_name;
    entry.target_type = "user";
    entry.target_id = Some(target.id);
    entry.target_label = &target.email;
    entry.result = if revoked > 0 { "success" } else { "skipped" };
    entry.ip = &ip;
    entry.user_agent = &ua;
    entry.detail = json!({ "revoked": revoked });
    let record = audit::append_tx(&mut tx, entry).await?;
    tx.commit().await?;
    Ok(Json(json!({ "revoked": revoked, "audit_seq": record.seq })))
}

// ---------------- 变更角色 ----------------

#[derive(Debug, Deserialize)]
pub struct RoleReq {
    pub role: String,
}

pub async fn change_role(
    State(state): State<AppState>,
    auth: AuthUser,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(req): Json<RoleReq>,
) -> AppResult<Json<Value>> {
    require_admin(&auth)?;
    let new_role = Role::parse(&req.role).ok_or_else(|| {
        AppError::unprocessable("VALIDATION_FAILED", "角色非法").field("role", "角色非法")
    })?;
    let target = service::find_user_by_id(&state.pool, id)
        .await?
        .ok_or_else(|| AppError::not_found("用户不存在"))?;
    if target.id == auth.user.id {
        return Err(AppError::conflict(
            "SELF_OPERATION_NOT_ALLOWED",
            "不能修改自己的角色",
        ));
    }
    if target.role == new_role.as_str() {
        return Err(AppError::conflict("NO_CHANGE", "角色未发生变化"));
    }

    let mut tx = state.pool.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock($1)")
        .bind(ADMIN_LOCK_KEY)
        .execute(&mut *tx)
        .await?;
    if target.role == "admin" && new_role != Role::Admin {
        let active_admins: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM users WHERE role = 'admin' AND status = 'active'",
        )
        .fetch_one(&mut *tx)
        .await?;
        if active_admins <= 1 {
            return Err(AppError::conflict(
                "LAST_ADMIN_PROTECTED",
                "至少保留一名管理员",
            ));
        }
    }
    sqlx::query("UPDATE users SET role = $2 WHERE id = $1")
        .bind(target.id)
        .bind(new_role.as_str())
        .execute(&mut *tx)
        .await?;
    let ip = client_ip(&headers);
    let ua = user_agent(&headers);
    let mut entry = NewAudit::new("admin.user.role_change");
    entry.actor_id = Some(auth.user.id);
    entry.actor_email = &auth.user.email;
    entry.actor_name = &auth.user.display_name;
    entry.target_type = "user";
    entry.target_id = Some(target.id);
    entry.target_label = &target.email;
    entry.ip = &ip;
    entry.user_agent = &ua;
    entry.detail = json!({ "from": target.role, "to": new_role.as_str() });
    let record = audit::append_tx(&mut tx, entry).await?;
    tx.commit().await?;
    Ok(Json(json!({
        "id": target.id,
        "role": new_role.as_str(),
        "audit_seq": record.seq,
    })))
}

// ---------------- 角色与权限矩阵 ----------------

pub async fn roles(State(state): State<AppState>, auth: AuthUser) -> AppResult<Json<Value>> {
    require_staff(&auth)?;
    let admin_count: i64 = sqlx::query_scalar("SELECT count(*) FROM users WHERE role = 'admin'")
        .fetch_one(&state.pool)
        .await?;
    let operator_count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM users WHERE role = 'operator'")
            .fetch_one(&state.pool)
            .await?;
    let matrix = MATRIX
        .iter()
        .map(|(perm, label, tone)| {
            json!({
                "permission": format!("{perm:?}"),
                "label": label,
                "tone": tone,
                "admin": Role::Admin.can(*perm),
                "operator": Role::Operator.can(*perm),
            })
        })
        .collect::<Vec<_>>();
    Ok(Json(json!({
        "roles": [
            { "key": "admin", "label": "管理员", "members": admin_count },
            { "key": "operator", "label": "运营（只读）", "members": operator_count },
        ],
        "matrix": matrix,
    })))
}

// ---------------- 审计日志 ----------------

#[derive(Debug, Deserialize)]
pub struct AuditQuery {
    pub action: Option<String>,
    pub actor: Option<String>,
    pub target: Option<String>,
    pub range: Option<i64>,
    pub page: Option<i64>,
    pub page_size: Option<i64>,
}

#[derive(sqlx::FromRow)]
struct AuditListRow {
    id: i64,
    seq: i64,
    occurred_at: DateTime<Utc>,
    actor_email: String,
    actor_name: String,
    action: String,
    target_type: String,
    target_label: String,
    target_id: Option<i64>,
    result: String,
    ip: String,
}

pub async fn list_audit(
    State(state): State<AppState>,
    auth: AuthUser,
    Query(query): Query<AuditQuery>,
) -> AppResult<Json<Value>> {
    require_staff(&auth)?;
    let page = query.page.unwrap_or(1).max(1);
    let size = query.page_size.unwrap_or(20).clamp(1, 200);
    let action = query.action.as_deref().filter(|v| !v.is_empty());
    let actor = query.actor.as_deref().filter(|v| !v.is_empty());
    let target = query.target.as_deref().filter(|v| !v.is_empty());
    let from = query
        .range
        .filter(|v| *v > 0)
        .map(|days| Utc::now() - Duration::days(days));

    let total: i64 = sqlx::query_scalar(
        r#"SELECT count(*) FROM audit_log
           WHERE ($1::text IS NULL OR action = $1)
             AND ($2::text IS NULL OR actor_email = $2)
             AND ($3::text IS NULL OR target_label = $3)
             AND ($4::timestamptz IS NULL OR occurred_at >= $4)"#,
    )
    .bind(action)
    .bind(actor)
    .bind(target)
    .bind(from)
    .fetch_one(&state.pool)
    .await?;

    let rows: Vec<AuditListRow> = sqlx::query_as(
        r#"SELECT id, seq, occurred_at, actor_email, actor_name, action,
                  target_type, target_label, target_id, result, ip
           FROM audit_log
           WHERE ($1::text IS NULL OR action = $1)
             AND ($2::text IS NULL OR actor_email = $2)
             AND ($3::text IS NULL OR target_label = $3)
             AND ($4::timestamptz IS NULL OR occurred_at >= $4)
           ORDER BY occurred_at DESC, seq DESC
           LIMIT $5 OFFSET $6"#,
    )
    .bind(action)
    .bind(actor)
    .bind(target)
    .bind(from)
    .bind(size)
    .bind((page - 1) * size)
    .fetch_all(&state.pool)
    .await?;

    let rows = rows
        .into_iter()
        .map(|row| {
            let actor_name = if row.actor_name.is_empty() {
                row.actor_email.clone()
            } else {
                row.actor_name
            };
            json!({
                "id": row.id,
                "seq": row.seq,
                "occurred_at": row.occurred_at,
                "actor_email": row.actor_email,
                "actor_name": actor_name,
                "action": row.action,
                "target_type": row.target_type,
                "target_id": row.target_id,
                "target": row.target_label,
                "result": row.result,
                "ip": row.ip,
            })
        })
        .collect::<Vec<_>>();

    Ok(Json(json!({
        "rows": rows,
        "total": total,
        "page": page,
        "page_size": size,
    })))
}

pub async fn get_audit(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id): Path<i64>,
) -> AppResult<Json<Value>> {
    require_staff(&auth)?;
    let row = sqlx::query_as::<_, crate::models::AuditRow>(
        r#"SELECT id, seq, occurred_at, actor_id, actor_email, actor_name, action,
                  target_type, target_id, target_label, result, ip, user_agent,
                  reason, detail, prev_hash, hash
           FROM audit_log WHERE id = $1"#,
    )
    .bind(id)
    .fetch_optional(&state.pool)
    .await?
    .ok_or_else(|| AppError::not_found("审计记录不存在"))?;
    Ok(Json(json!(row)))
}

// ---------------- 导出 ----------------

#[derive(Debug, Deserialize)]
pub struct ExportReq {
    pub scope: String,
    pub fields: Vec<String>,
    #[serde(default)]
    pub filters: Option<ExportFiltersReq>,
}

#[derive(Debug, Deserialize, Default)]
pub struct ExportFiltersReq {
    pub q: Option<String>,
    pub status: Option<String>,
    pub role: Option<String>,
    pub range: Option<i64>,
}

pub async fn export_users(
    State(state): State<AppState>,
    auth: AuthUser,
    headers: HeaderMap,
    Json(req): Json<ExportReq>,
) -> AppResult<Response> {
    require_admin(&auth)?;
    let filters = req.filters.unwrap_or_default();
    let filters = ListFilters {
        q: filters
            .q
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_string),
        status: filters.status.filter(|v| !v.is_empty()),
        role: filters.role.filter(|v| !v.is_empty()),
        range_days: filters.range.filter(|v| *v > 0),
    };
    crate::export::export_users(
        &state,
        &auth.user,
        &req.scope,
        &req.fields,
        &filters,
        &client_ip(&headers),
        &user_agent(&headers),
    )
    .await
}

//! 注册站点接口：注册、激活、重发、登录、退出、忘记/重置密码。

use std::collections::HashMap;

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use chrono::{DateTime, Duration, Utc};
use serde::Deserialize;
use serde_json::json;
use sqlx::PgPool;

use crate::audit::{self, NewAudit};
use crate::error::{AppError, AppResult};
use crate::mail;
use crate::models::User;
use crate::routes::{json_no_cookie, json_with_cookie};
use crate::security;
use crate::service;
use crate::{client_ip, normalize_scope, session_cookie, user_agent, AppState};

#[derive(Deserialize)]
pub struct RegisterReq {
    pub email: String,
    pub password: String,
}

#[derive(Deserialize)]
pub struct TokenReq {
    pub token: String,
}

#[derive(Deserialize)]
pub struct EmailReq {
    pub email: String,
}

#[derive(Deserialize)]
pub struct LoginReq {
    pub email: String,
    pub password: String,
    #[serde(default)]
    pub remember: bool,
    #[serde(default)]
    pub scope: Option<String>,
}

#[derive(Deserialize)]
pub struct ResetReq {
    pub token: String,
    pub password: String,
}

fn validation_error(field: &'static str, message: &'static str) -> AppError {
    AppError::unprocessable("VALIDATION_FAILED", "请检查表单").field(field, message)
}

pub async fn register(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<RegisterReq>,
) -> AppResult<Response> {
    let ip = client_ip(&headers);
    let email = security::normalize_email(&req.email);
    let email_error = security::validate_email(&email);
    let password_error = security::validate_password(&req.password, &email);
    if email_error.is_some() || password_error.is_some() {
        let mut error = AppError::unprocessable("VALIDATION_FAILED", "请检查表单");
        if let Some(msg) = email_error {
            error = error.field("email", msg);
        }
        if let Some(msg) = password_error {
            error = error.field("password", msg);
        }
        return Err(error);
    }

    // 注册限流：IP 5 次/小时、20 次/天（Q-04）。
    if !state.limiter.hit(
        &format!("register:h:{ip}"),
        5,
        std::time::Duration::from_secs(3600),
    ) {
        return Err(AppError::too_many("操作过于频繁，请 1 分钟后再试", 60));
    }
    if !state.limiter.hit(
        &format!("register:d:{ip}"),
        20,
        std::time::Duration::from_secs(86400),
    ) {
        return Err(AppError::too_many("操作过于频繁，请 1 分钟后再试", 60));
    }

    if service::find_user_by_email(&state.pool, &email)
        .await?
        .is_some()
    {
        return Err(
            AppError::conflict("EMAIL_TAKEN", "该邮箱已注册，可直接登录")
                .field("email", "该邮箱已注册，可直接登录"),
        );
    }

    let password_hash = security::hash_password(&state.password_sem, &req.password).await?;
    let mut tx = state.pool.begin().await?;
    let user_id: i64 = sqlx::query_scalar(
        r#"INSERT INTO users (email, password_hash, status, role, failed_login_count)
           VALUES ($1,$2,'pending','user',0) RETURNING id"#,
    )
    .bind(&email)
    .bind(&password_hash)
    .fetch_one(&mut *tx)
    .await
    .or_else(|err| {
        if matches!(
            &err,
            sqlx::Error::Database(db) if db.constraint() == Some("users_email_lower_key")
        ) {
            Ok(0)
        } else {
            Err(err)
        }
    })?;
    if user_id == 0 {
        return Err(
            AppError::conflict("EMAIL_TAKEN", "该邮箱已注册，可直接登录")
                .field("email", "该邮箱已注册，可直接登录"),
        );
    }
    let (token, _expires) =
        service::issue_token(&mut tx, user_id, "activate", 24 * 60, &ip).await?;
    let mut entry = NewAudit::new("user.register");
    entry.actor_id = Some(user_id);
    entry.actor_email = &email;
    entry.actor_name = email.split('@').next().unwrap_or("");
    entry.target_type = "user";
    entry.target_id = Some(user_id);
    entry.target_label = &email;
    entry.ip = &ip;
    let ua = user_agent(&headers);
    entry.user_agent = &ua;
    entry.detail = json!({ "source": "self-register" });
    audit::append_tx(&mut tx, entry).await?;
    tx.commit().await?;

    let link = mail::activation_link(&state.cfg.public_base_url, &token);
    if let Err(err) = state
        .mailer
        .send(&mail::activation_mail(&email, &link))
        .await
    {
        tracing::warn!(error = %err, "激活邮件发送失败（注册仍成功）");
    }

    Ok(json_no_cookie(
        StatusCode::CREATED,
        json!({
            "user_id": user_id,
            "status": "pending",
            "email": email,
            "mail_mode": state.mailer.mode(),
        }),
    ))
}

pub async fn activate(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<TokenReq>,
) -> AppResult<Response> {
    let token = req.token.trim();
    if token.is_empty() {
        return Err(AppError::bad_request("INVALID_TOKEN", "链接无效或已被使用"));
    }
    let ip = client_ip(&headers);
    let Some(row) = service::find_token(&state.pool, token, "activate").await? else {
        return Err(AppError::bad_request("INVALID_TOKEN", "链接无效或已被使用"));
    };
    let user = service::find_user_by_id(&state.pool, row.user_id)
        .await?
        .ok_or_else(|| AppError::bad_request("INVALID_TOKEN", "链接无效或已被使用"))?;

    if row.used_at.is_some() {
        if user.status == "active" {
            return Ok(json_no_cookie(
                StatusCode::OK,
                json!({ "status": "active", "already_active": true, "email": user.email }),
            ));
        }
        return Err(AppError::bad_request("INVALID_TOKEN", "链接无效或已被使用"));
    }
    if row.superseded_at.is_some() || row.expires_at <= Utc::now() {
        return Err(AppError::new(
            StatusCode::GONE,
            "TOKEN_EXPIRED",
            "激活链接已过期",
        ));
    }
    if user.status == "active" {
        sqlx::query("UPDATE auth_tokens SET used_at = now() WHERE id = $1")
            .bind(row.id)
            .execute(&state.pool)
            .await?;
        return Ok(json_no_cookie(
            StatusCode::OK,
            json!({ "status": "active", "already_active": true, "email": user.email }),
        ));
    }
    if user.status == "disabled" {
        return Err(AppError::forbidden(
            "ACCOUNT_DISABLED",
            "账号已停用，请联系管理员",
        ));
    }

    let mut tx = state.pool.begin().await?;
    sqlx::query("UPDATE users SET status = 'active', email_verified_at = now() WHERE id = $1")
        .bind(user.id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE auth_tokens SET used_at = now() WHERE id = $1")
        .bind(row.id)
        .execute(&mut *tx)
        .await?;
    let mut entry = NewAudit::new("user.activate");
    entry.actor_id = Some(user.id);
    entry.actor_email = &user.email;
    entry.actor_name = &user.display_name;
    entry.target_type = "user";
    entry.target_id = Some(user.id);
    entry.target_label = &user.email;
    entry.ip = &ip;
    let ua = user_agent(&headers);
    entry.user_agent = &ua;
    entry.detail = json!({ "source": "email-link" });
    audit::append_tx(&mut tx, entry).await?;
    tx.commit().await?;

    Ok(json_no_cookie(
        StatusCode::OK,
        json!({ "status": "active", "already_active": false, "email": user.email }),
    ))
}

pub async fn resend_activation(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<EmailReq>,
) -> AppResult<Response> {
    let email = security::normalize_email(&req.email);
    if let Some(msg) = security::validate_email(&email) {
        return Err(validation_error("email", msg));
    }
    let ip = client_ip(&headers);
    let Some(user) = service::find_user_by_email(&state.pool, &email).await? else {
        return Ok(resend_ok(&state));
    };
    if user.status != "pending" {
        return Ok(resend_ok(&state));
    }
    if let Some(created) =
        service::latest_token_created_at(&state.pool, user.id, "activate").await?
    {
        let elapsed = Utc::now().signed_duration_since(created).num_seconds();
        if elapsed < 60 {
            return Err(AppError::new(
                StatusCode::TOO_MANY_REQUESTS,
                "RESEND_COOLDOWN",
                "操作过于频繁，请稍后再试",
            )
            .retry_after((60 - elapsed) as u64));
        }
    }
    let since = Utc::now() - Duration::hours(24);
    if service::tokens_created_since(&state.pool, user.id, "activate", since).await? >= 10 {
        return Err(AppError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "DAILY_LIMIT",
            "今日发送次数过多，请明天再试",
        ));
    }

    let mut tx = state.pool.begin().await?;
    let (token, _) = service::issue_token(&mut tx, user.id, "activate", 24 * 60, &ip).await?;
    let link = mail::activation_link(&state.cfg.public_base_url, &token);
    if let Err(err) = state
        .mailer
        .send(&mail::activation_mail(&email, &link))
        .await
    {
        tracing::warn!(error = %err, "重发激活邮件失败");
        tx.rollback().await.ok();
        return Err(AppError::bad_gateway(
            "MAIL_SEND_FAILED",
            "发送失败，请稍后重试",
        ));
    }
    tx.commit().await?;
    Ok(resend_ok(&state))
}

fn resend_ok(state: &AppState) -> Response {
    json_no_cookie(
        StatusCode::ACCEPTED,
        json!({
            "message": "如果该邮箱已注册且待激活，我们已重新发送激活邮件。",
            "mail_mode": state.mailer.mode(),
        }),
    )
}

#[derive(Debug, Clone)]
struct GuardState {
    fail_count: i32,
    window_started_at: DateTime<Utc>,
    locked_until: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, sqlx::FromRow)]
struct GuardRow {
    guard_key: String,
    fail_count: i32,
    window_started_at: DateTime<Utc>,
    locked_until: Option<DateTime<Utc>>,
}

async fn fetch_guards(pool: &PgPool, keys: &[String]) -> sqlx::Result<HashMap<String, GuardState>> {
    let rows: Vec<GuardRow> = sqlx::query_as(
        "SELECT guard_key, fail_count, window_started_at, locked_until \
         FROM login_guards WHERE guard_key = ANY($1)",
    )
    .bind(keys)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| {
            (
                row.guard_key,
                GuardState {
                    fail_count: row.fail_count,
                    window_started_at: row.window_started_at,
                    locked_until: row.locked_until,
                },
            )
        })
        .collect())
}

async fn bump_guard(
    pool: &PgPool,
    key: &str,
    window: Duration,
    threshold: i32,
    lock: Duration,
) -> sqlx::Result<i32> {
    let window_start = Utc::now() - window;
    let count: i32 = sqlx::query_scalar(
        r#"INSERT INTO login_guards (guard_key, fail_count, window_started_at, locked_until, updated_at)
           VALUES ($1, 1, now(), NULL, now())
           ON CONFLICT (guard_key) DO UPDATE SET
             fail_count = CASE WHEN login_guards.window_started_at < $2 THEN 1
                               ELSE login_guards.fail_count + 1 END,
             window_started_at = CASE WHEN login_guards.window_started_at < $2 THEN now()
                                      ELSE login_guards.window_started_at END,
             updated_at = now()
           RETURNING fail_count"#,
    )
    .bind(key)
    .bind(window_start)
    .fetch_one(pool)
    .await?;
    if count >= threshold {
        sqlx::query("UPDATE login_guards SET locked_until = $2 WHERE guard_key = $1")
            .bind(key)
            .bind(Utc::now() + lock)
            .execute(pool)
            .await?;
    }
    Ok(count)
}

fn locked_error() -> AppError {
    AppError::locked("尝试次数过多，请 15 分钟后再试，或重置密码")
}

pub async fn login(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<LoginReq>,
) -> AppResult<Response> {
    let ip = client_ip(&headers);
    let ua = user_agent(&headers);
    let email = security::normalize_email(&req.email);
    let scope = normalize_scope(req.scope.as_deref());
    let _remember = req.remember; // P1：记住我 30 天，首期默认关闭

    // IP 维度 20 次/小时（明显洪泛用 429）。
    if !state.limiter.hit(
        &format!("login:ip:{ip}"),
        20,
        std::time::Duration::from_secs(3600),
    ) {
        return Err(AppError::too_many("操作过于频繁，请稍后再试", 60));
    }

    let email_key = format!("email:{email}");
    let ipemail_key = format!("ipemail:{ip}|{email}");
    let guards = fetch_guards(&state.pool, &[email_key.clone(), ipemail_key.clone()]).await?;
    let now = Utc::now();
    for key in [&email_key, &ipemail_key] {
        if let Some(guard) = guards.get(key) {
            if guard.locked_until.map(|t| t > now).unwrap_or(false) {
                return Err(locked_error());
            }
        }
    }
    if let Some(guard) = guards.get(&ipemail_key) {
        if guard.fail_count >= 10 && guard.window_started_at + Duration::hours(1) > now {
            return Err(locked_error());
        }
    }

    let user = service::find_user_by_email(&state.pool, &email).await?;
    if let Some(u) = &user {
        if u.locked_until.map(|t| t > now).unwrap_or(false) {
            return Err(locked_error());
        }
    }

    // 邮箱格式非法时也走统一失败路径，不暴露差异。
    let email_valid = security::validate_email(&email).is_none();
    let password_ok = match &user {
        Some(u) if email_valid && !req.password.is_empty() => {
            security::verify_password(&state.password_sem, &req.password, &u.password_hash).await
        }
        _ => {
            security::dummy_verify(&state.password_sem, &state.dummy_hash, &req.password).await;
            false
        }
    };

    if !password_ok {
        let new_count = bump_guard(
            &state.pool,
            &email_key,
            Duration::minutes(15),
            5,
            Duration::minutes(15),
        )
        .await?;
        bump_guard(
            &state.pool,
            &ipemail_key,
            Duration::hours(1),
            10,
            Duration::minutes(15),
        )
        .await?;
        bump_guard(
            &state.pool,
            &format!("ip:{ip}"),
            Duration::hours(1),
            20,
            Duration::minutes(15),
        )
        .await?;

        if let Some(u) = &user {
            let base = if u.locked_until.map(|t| t <= now).unwrap_or(true) {
                0
            } else {
                u.failed_login_count
            };
            let next = base + 1;
            let locked = if next >= 5 {
                Some(now + Duration::minutes(15))
            } else {
                None
            };
            sqlx::query(
                "UPDATE users SET failed_login_count = $2, locked_until = $3 WHERE id = $1",
            )
            .bind(u.id)
            .bind(next)
            .bind(locked)
            .execute(&state.pool)
            .await?;
        }

        let mut entry = NewAudit::new("auth.login.failed");
        entry.actor_id = user.as_ref().map(|u| u.id);
        entry.actor_email = &email;
        let actor_name = user
            .as_ref()
            .map(|u| u.display_name.clone())
            .unwrap_or_default();
        entry.actor_name = &actor_name;
        entry.target_type = "user";
        entry.target_id = user.as_ref().map(|u| u.id);
        entry.target_label = &email;
        entry.result = "failed";
        entry.ip = &ip;
        entry.user_agent = &ua;
        entry.reason = if user.is_some() {
            "密码错误"
        } else {
            "账号或密码不正确"
        };
        audit::append(&state.pool, entry).await.ok();

        if new_count >= 5 {
            let mut locked = NewAudit::new("auth.login.locked");
            locked.actor_id = user.as_ref().map(|u| u.id);
            locked.actor_email = &email;
            locked.target_type = "user";
            locked.target_id = user.as_ref().map(|u| u.id);
            locked.target_label = &email;
            locked.result = "failed";
            locked.ip = &ip;
            locked.reason = "连续 5 次密码错误";
            audit::append(&state.pool, locked).await.ok();
            return Err(locked_error());
        }
        return Err(AppError::new(
            StatusCode::UNAUTHORIZED,
            "INVALID_CREDENTIALS",
            "邮箱或密码不正确",
        ));
    }

    let user = user.expect("password ok implies user exists");
    if user.status == "pending" {
        return Err(AppError::forbidden(
            "EMAIL_NOT_VERIFIED",
            "邮箱尚未激活，请查收激活邮件",
        ));
    }
    if user.status == "disabled" {
        return Err(AppError::forbidden(
            "ACCOUNT_DISABLED",
            "账号已停用，请联系管理员",
        ));
    }
    if user.require_password_reset {
        return Err(AppError::forbidden(
            "PASSWORD_RESET_REQUIRED",
            "该账号需要重置密码，请使用邮件中的链接设置新密码",
        ));
    }
    let role =
        crate::permissions::Role::parse(&user.role).unwrap_or(crate::permissions::Role::User);
    if scope == "admin" && !role.is_staff() {
        return Err(AppError::forbidden("FORBIDDEN_ROLE", "无后台访问权限"));
    }

    // 参数低于基线则登录成功时 rehash（AC-30）。
    let rehash = security::needs_rehash(&user.password_hash);
    let new_hash = if rehash {
        Some(security::hash_password(&state.password_sem, &req.password).await?)
    } else {
        None
    };

    let mut tx = state.pool.begin().await?;
    if let Some(hash) = &new_hash {
        sqlx::query("UPDATE users SET password_hash = $2 WHERE id = $1")
            .bind(user.id)
            .bind(hash)
            .execute(&mut *tx)
            .await?;
    }
    sqlx::query(
        "UPDATE users SET last_login_at = now(), failed_login_count = 0, locked_until = NULL \
         WHERE id = $1",
    )
    .bind(user.id)
    .execute(&mut *tx)
    .await?;
    sqlx::query("DELETE FROM login_guards WHERE guard_key = $1 OR guard_key = $2")
        .bind(&email_key)
        .bind(&ipemail_key)
        .execute(&mut *tx)
        .await?;

    let (token, session_id) = service::create_session(&mut tx, &user, scope, &ip, &ua).await?;
    let mut entry = NewAudit::new("auth.login.success");
    entry.actor_id = Some(user.id);
    entry.actor_email = &user.email;
    entry.actor_name = &user.display_name;
    entry.target_type = "user";
    entry.target_id = Some(user.id);
    entry.target_label = &user.email;
    entry.ip = &ip;
    entry.user_agent = &ua;
    entry.detail = json!({ "scope": scope, "session_id": session_id });
    audit::append_tx(&mut tx, entry).await?;
    if scope == "admin" {
        let mut admin_entry = NewAudit::new("admin.login");
        admin_entry.actor_id = Some(user.id);
        admin_entry.actor_email = &user.email;
        admin_entry.actor_name = &user.display_name;
        admin_entry.target_type = "user";
        admin_entry.target_id = Some(user.id);
        admin_entry.target_label = &user.email;
        admin_entry.ip = &ip;
        admin_entry.user_agent = &ua;
        admin_entry.detail = json!({ "role": user.role });
        audit::append_tx(&mut tx, admin_entry).await?;
    }
    tx.commit().await?;

    let (absolute, _) = crate::session_ttls(scope);
    let expires_at = Utc::now() + Duration::seconds(absolute.as_secs() as i64);
    Ok(json_with_cookie(
        StatusCode::OK,
        json!({
            "user": user.public_json(),
            "session": { "id": session_id, "scope": scope, "expires_at": expires_at },
            "mail_mode": state.mailer.mode(),
        }),
        &session_cookie(&token, absolute),
    ))
}

pub async fn logout(State(state): State<AppState>, headers: HeaderMap) -> AppResult<Response> {
    if let Some(token) = crate::cookie_token(&headers) {
        let hash = security::token_hash(&token);
        if let Some(session) = service::load_session(&state.pool, &hash).await? {
            service::revoke_session(&state.pool, session.id).await.ok();
        }
    }
    let mut resp = StatusCode::NO_CONTENT.into_response();
    resp.headers_mut().insert(
        axum::http::header::SET_COOKIE,
        axum::http::HeaderValue::from_str(&crate::clear_cookie())
            .map_err(|_| AppError::internal("cookie 生成失败"))?,
    );
    Ok(resp)
}

pub async fn forgot_password(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<EmailReq>,
) -> AppResult<Response> {
    let email = security::normalize_email(&req.email);
    if let Some(msg) = security::validate_email(&email) {
        return Err(validation_error("email", msg));
    }
    let ip = client_ip(&headers);

    // 同一邮箱 3 次/小时，同一 IP 10 次/小时；超限统一文案，不泄露账号是否存在。
    let email_allowed = state.limiter.hit(
        &format!("forgot:email:{email}"),
        3,
        std::time::Duration::from_secs(3600),
    );
    let ip_allowed = state.limiter.hit(
        &format!("forgot:ip:{ip}"),
        10,
        std::time::Duration::from_secs(3600),
    );
    if !email_allowed || !ip_allowed {
        return Err(AppError::too_many("操作过于频繁，请稍后再试", 60));
    }

    let user = service::find_user_by_email(&state.pool, &email).await?;
    match user {
        Some(user) if user.status == "active" => {
            let mut tx = state.pool.begin().await?;
            let (token, _) = service::issue_token(&mut tx, user.id, "reset", 30, &ip).await?;
            let link = mail::reset_link(&state.cfg.public_base_url, &token);
            if let Err(err) = state.mailer.send(&mail::reset_mail(&email, &link)).await {
                tracing::warn!(error = %err, "重置邮件发送失败");
            }
            tx.commit().await?;
        }
        _ => {
            // 等价耗时占位，减少枚举（AC-07/AC-30）。
            security::dummy_verify(
                &state.password_sem,
                &state.dummy_hash,
                "placeholder-password",
            )
            .await;
        }
    }
    Ok(json_no_cookie(
        StatusCode::ACCEPTED,
        json!({
            "message": "如果该邮箱已注册，我们已发送重置链接。请检查收件箱与垃圾邮件。",
            "mail_mode": state.mailer.mode(),
        }),
    ))
}

pub async fn reset_password(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<ResetReq>,
) -> AppResult<Response> {
    let token = req.token.trim();
    if token.is_empty() {
        return Err(AppError::bad_request(
            "INVALID_TOKEN",
            "重置链接已过期或已被使用",
        ));
    }
    let row = service::find_token(&state.pool, token, "reset")
        .await?
        .ok_or_else(|| AppError::bad_request("INVALID_TOKEN", "重置链接已过期或已被使用"))?;
    if row.used_at.is_some() || row.superseded_at.is_some() || row.expires_at <= Utc::now() {
        return Err(AppError::new(
            StatusCode::GONE,
            "TOKEN_EXPIRED",
            "重置链接已过期或已被使用",
        ));
    }
    let user = service::find_user_by_id(&state.pool, row.user_id)
        .await?
        .ok_or_else(|| AppError::bad_request("INVALID_TOKEN", "重置链接已过期或已被使用"))?;
    if let Some(msg) = security::validate_password(&req.password, &user.email) {
        return Err(AppError::bad_request("WEAK_PASSWORD", msg).field("password", msg));
    }
    let password_hash = security::hash_password(&state.password_sem, &req.password).await?;

    let mut tx = state.pool.begin().await?;
    sqlx::query(
        r#"UPDATE users SET password_hash = $2, require_password_reset = false,
                  password_updated_at = now(), failed_login_count = 0, locked_until = NULL,
                  token_version = token_version + 1
           WHERE id = $1"#,
    )
    .bind(user.id)
    .bind(&password_hash)
    .execute(&mut *tx)
    .await?;
    let revoked = service::revoke_all_sessions(&mut tx, user.id).await?;
    sqlx::query(
        "UPDATE auth_tokens SET used_at = now() \
         WHERE user_id = $1 AND purpose = 'reset' AND used_at IS NULL",
    )
    .bind(user.id)
    .execute(&mut *tx)
    .await?;
    sqlx::query("UPDATE auth_tokens SET used_at = now() WHERE id = $1")
        .bind(row.id)
        .execute(&mut *tx)
        .await?;
    service::clear_login_guards_for_email(&mut tx, &user.email).await?;

    let ip = client_ip(&headers);
    let ua = user_agent(&headers);
    let mut entry = NewAudit::new("password.reset");
    entry.actor_id = Some(user.id);
    entry.actor_email = &user.email;
    entry.actor_name = &user.display_name;
    entry.target_type = "user";
    entry.target_id = Some(user.id);
    entry.target_label = &user.email;
    entry.ip = &ip;
    entry.user_agent = &ua;
    entry.detail = json!({ "sessions_revoked": revoked, "source": "email-link" });
    audit::append_tx(&mut tx, entry).await?;
    tx.commit().await?;

    Ok(json_no_cookie(
        StatusCode::OK,
        json!({ "email": user.email, "message": "密码已重置" }),
    ))
}

/// 供 me 模块复用的用户资料辅助。
pub async fn load_user_or_401(state: &AppState, id: i64) -> AppResult<User> {
    service::find_user_by_id(&state.pool, id)
        .await?
        .ok_or_else(AppError::unauthorized)
}

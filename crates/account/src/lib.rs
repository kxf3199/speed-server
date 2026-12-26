//! Speedteam 用户注册与账号管理：应用状态、鉴权提取器、路由与通用中间件。

pub mod archive;
pub mod audit;
pub mod config;
pub mod error;
pub mod export;
pub mod mail;
pub mod models;
pub mod object_store;
pub mod permissions;
pub mod routes;
pub mod security;
pub mod seed;
pub mod service;

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::extract::{FromRequestParts, State};
use axum::http::header::{HeaderValue, ORIGIN};
use axum::http::{request::Parts, HeaderMap, Method, Request, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::Router;
use chrono::{DateTime, Utc};
use sqlx::postgres::PgPoolOptions;
use sqlx::PgPool;
use tokio::sync::Semaphore;
use uuid::Uuid;

use crate::config::Config;
use crate::error::{AppError, AppResult};
use crate::mail::Mailer;
use crate::models::User;
use crate::object_store::ObjectStore;

pub const COOKIE_NAME: &str = "__Host-spsid";
pub const SITE_ABSOLUTE_TTL: Duration = Duration::from_secs(7 * 24 * 3600);
pub const SITE_IDLE_TTL: Duration = Duration::from_secs(2 * 3600);
pub const ADMIN_ABSOLUTE_TTL: Duration = Duration::from_secs(8 * 3600);
pub const ADMIN_IDLE_TTL: Duration = Duration::from_secs(30 * 60);
pub const MAX_SESSIONS_PER_USER: i64 = 5;

#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    pub cfg: Arc<Config>,
    pub mailer: Arc<dyn Mailer>,
    pub password_sem: Arc<Semaphore>,
    pub dummy_hash: Arc<String>,
    pub limiter: Arc<RateLimiter>,
    pub archive_store: Option<Arc<dyn ObjectStore>>,
}

impl AppState {
    pub async fn new(cfg: Config) -> Result<Self, Box<dyn std::error::Error>> {
        let pool = PgPoolOptions::new()
            .max_connections(10)
            .connect(&cfg.database_url)
            .await?;
        sqlx::migrate!("./migrations").run(&pool).await?;
        tokio::fs::create_dir_all(&cfg.outbox_dir).await.ok();
        tokio::fs::create_dir_all(&cfg.export_dir).await.ok();
        let mailer = mail::build_mailer(&cfg)?;
        let password_sem = Arc::new(Semaphore::new(security::PASSWORD_CONCURRENCY));
        let dummy_hash = security::hash_password(&password_sem, "dummy-password-for-timing")
            .await
            .unwrap_or_else(|_| String::new());
        let archive_store = object_store::build_store(&cfg.archive)?;
        if cfg.anchor_scheduler {
            archive::spawn_daily_anchor(
                pool.clone(),
                cfg.audit_hmac_key.clone(),
                archive_store.clone(),
                cfg.archive.total_retention_days,
                cfg.archive.lock_mode,
            );
            tracing::info!("每日审计锚点调度已启用（每小时检查一次，幂等）");
        }
        Ok(Self {
            pool,
            cfg: Arc::new(cfg),
            mailer,
            password_sem,
            dummy_hash: Arc::new(dummy_hash),
            limiter: Arc::new(RateLimiter::default()),
            archive_store,
        })
    }
}

/// 进程内滑动窗口限流（单实例；验证码/设备指纹后置）。
#[derive(Default)]
pub struct RateLimiter {
    buckets: Mutex<HashMap<String, VecDeque<Instant>>>,
}

impl RateLimiter {
    /// 记录一次访问；返回是否仍在限额内。
    pub fn hit(&self, key: &str, limit: usize, window: Duration) -> bool {
        let now = Instant::now();
        let mut buckets = self.buckets.lock().expect("rate limiter lock");
        let entry = buckets.entry(key.to_string()).or_default();
        while entry
            .front()
            .map(|t| now.duration_since(*t) > window)
            .unwrap_or(false)
        {
            entry.pop_front();
        }
        if entry.len() >= limit {
            return false;
        }
        entry.push_back(now);
        true
    }

    pub fn is_limited(&self, key: &str, limit: usize, window: Duration) -> bool {
        let now = Instant::now();
        let mut buckets = self.buckets.lock().expect("rate limiter lock");
        let entry = buckets.entry(key.to_string()).or_default();
        while entry
            .front()
            .map(|t| now.duration_since(*t) > window)
            .unwrap_or(false)
        {
            entry.pop_front();
        }
        entry.len() >= limit
    }
}

#[derive(Debug, Clone)]
pub struct AuthUser {
    pub user: User,
    pub session_id: Uuid,
    pub scope: String,
}

impl AuthUser {
    pub fn role(&self) -> crate::permissions::Role {
        crate::permissions::Role::parse(&self.user.role).unwrap_or(crate::permissions::Role::User)
    }
}

impl FromRequestParts<AppState> for AuthUser {
    type Rejection = AppError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let token = cookie_token(&parts.headers).ok_or_else(AppError::unauthorized)?;
        let hash = security::token_hash(&token);
        let session = service::load_session(&state.pool, &hash)
            .await?
            .ok_or_else(AppError::unauthorized)?;
        let user = service::find_user_by_id(&state.pool, session.user_id)
            .await?
            .ok_or_else(AppError::unauthorized)?;
        let now = Utc::now();
        if session.revoked_at.is_some()
            || session.expires_at <= now
            || session.token_version != user.token_version
            || user.status != "active"
        {
            return Err(AppError::unauthorized());
        }
        let idle = if session.scope == "admin" {
            ADMIN_IDLE_TTL
        } else {
            SITE_IDLE_TTL
        };
        if now
            .signed_duration_since(session.last_seen_at)
            .to_std()
            .unwrap_or_default()
            > idle
        {
            service::revoke_session(&state.pool, session.id).await.ok();
            return Err(AppError::unauthorized());
        }
        if now
            .signed_duration_since(session.last_seen_at)
            .num_seconds()
            >= 30
        {
            service::touch_session(&state.pool, session.id).await.ok();
        }
        Ok(Self {
            user,
            session_id: session.id,
            scope: session.scope,
        })
    }
}

pub fn require_staff(auth: &AuthUser) -> AppResult<()> {
    if auth.role().is_staff() {
        Ok(())
    } else {
        Err(AppError::forbidden("FORBIDDEN_ROLE", "无后台访问权限"))
    }
}

pub fn require_admin(auth: &AuthUser) -> AppResult<()> {
    if auth.role() == crate::permissions::Role::Admin {
        Ok(())
    } else {
        Err(AppError::forbidden(
            "FORBIDDEN_ROLE",
            "运营为只读角色，无法执行该操作",
        ))
    }
}

pub fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/healthz", axum::routing::get(routes::health::healthz))
        .route("/readyz", axum::routing::get(routes::health::readyz))
        .route(
            "/api/auth/register",
            axum::routing::post(routes::auth::register),
        )
        .route(
            "/api/auth/activate",
            axum::routing::post(routes::auth::activate),
        )
        .route(
            "/api/auth/activation/resend",
            axum::routing::post(routes::auth::resend_activation),
        )
        .route("/api/auth/login", axum::routing::post(routes::auth::login))
        .route(
            "/api/auth/logout",
            axum::routing::post(routes::auth::logout),
        )
        .route(
            "/api/auth/password/forgot",
            axum::routing::post(routes::auth::forgot_password),
        )
        .route(
            "/api/auth/password/reset",
            axum::routing::post(routes::auth::reset_password),
        )
        .route("/api/me", axum::routing::get(routes::me::get_me))
        .route(
            "/api/me/password",
            axum::routing::post(routes::me::change_password),
        )
        .route(
            "/api/me/sessions",
            axum::routing::get(routes::me::list_sessions),
        )
        .route(
            "/api/me/sessions/{id}",
            axum::routing::delete(routes::me::delete_session),
        )
        .route(
            "/api/admin/users",
            axum::routing::get(routes::admin::list_users),
        )
        .route(
            "/api/admin/users/bulk-status",
            axum::routing::post(routes::admin::bulk_status),
        )
        .route(
            "/api/admin/users/export",
            axum::routing::post(routes::admin::export_users),
        )
        .route(
            "/api/admin/users/{id}",
            axum::routing::get(routes::admin::get_user),
        )
        .route(
            "/api/admin/users/{id}/status",
            axum::routing::patch(routes::admin::update_status),
        )
        .route(
            "/api/admin/users/{id}/password-reset",
            axum::routing::post(routes::admin::reset_password),
        )
        .route(
            "/api/admin/users/{id}/sessions/revoke",
            axum::routing::post(routes::admin::revoke_sessions),
        )
        .route(
            "/api/admin/users/{id}/role",
            axum::routing::patch(routes::admin::change_role),
        )
        .route("/api/admin/roles", axum::routing::get(routes::admin::roles))
        .route(
            "/api/admin/audit",
            axum::routing::get(routes::admin::list_audit),
        )
        .route(
            "/api/admin/audit/{id}",
            axum::routing::get(routes::admin::get_audit),
        )
        .route("/api/_dev/outbox", axum::routing::get(routes::dev::outbox))
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            origin_guard,
        ))
        .layer(axum::middleware::from_fn(security_headers))
        .with_state(state)
}

async fn security_headers(req: Request<axum::body::Body>, next: Next) -> Response {
    let mut resp = next.run(req).await;
    let headers = resp.headers_mut();
    headers.insert("referrer-policy", HeaderValue::from_static("no-referrer"));
    headers.insert(
        "x-content-type-options",
        HeaderValue::from_static("nosniff"),
    );
    headers.insert("x-frame-options", HeaderValue::from_static("DENY"));
    headers.insert(
        "cache-control",
        HeaderValue::from_static("no-store, private"),
    );
    resp
}

/// 写操作校验 Origin（ac-31）；GET/HEAD/OPTIONS 不受影响。
async fn origin_guard(
    State(state): State<AppState>,
    req: Request<axum::body::Body>,
    next: Next,
) -> Response {
    let method = req.method();
    let mutating = matches!(
        *method,
        Method::POST | Method::PUT | Method::PATCH | Method::DELETE
    );
    let is_api = req.uri().path().starts_with("/api/");
    let is_dev = req.uri().path().starts_with("/api/_dev/");
    if mutating && is_api && !is_dev {
        let origin = req
            .headers()
            .get(ORIGIN)
            .and_then(|v| v.to_str().ok())
            .map(|v| v.trim_end_matches('/').to_string());
        match origin {
            None => {
                return AppError::forbidden("ORIGIN_REQUIRED", "缺少 Origin，写请求被拒绝")
                    .into_response()
            }
            Some(origin) if !state.cfg.app_origins.iter().any(|o| o == &origin) => {
                return AppError::forbidden("ORIGIN_NOT_ALLOWED", "Origin 校验失败").into_response()
            }
            _ => {}
        }
    }
    next.run(req).await
}

pub fn cookie_token(headers: &HeaderMap) -> Option<String> {
    let raw = headers.get(axum::http::header::COOKIE)?.to_str().ok()?;
    raw.split(';')
        .filter_map(|part| part.trim().split_once('='))
        .find_map(|(name, value)| (name == COOKIE_NAME).then(|| value.to_string()))
}

pub fn session_cookie(token: &str, ttl: Duration) -> String {
    format!(
        "{COOKIE_NAME}={token}; Path=/; HttpOnly; Secure; SameSite=Lax; Max-Age={}",
        ttl.as_secs()
    )
}

pub fn clear_cookie() -> String {
    format!("{COOKIE_NAME}=; Path=/; HttpOnly; Secure; SameSite=Lax; Max-Age=0")
}

pub fn client_ip(headers: &HeaderMap) -> String {
    if let Some(v) = headers.get("x-real-ip").and_then(|v| v.to_str().ok()) {
        return v.trim().to_string();
    }
    if let Some(v) = headers.get("x-forwarded-for").and_then(|v| v.to_str().ok()) {
        if let Some(first) = v.split(',').next() {
            return first.trim().to_string();
        }
    }
    "127.0.0.1".to_string()
}

pub fn user_agent(headers: &HeaderMap) -> String {
    headers
        .get(axum::http::header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .chars()
        .take(300)
        .collect()
}

pub fn session_ttls(scope: &str) -> (Duration, Duration) {
    if scope == "admin" {
        (ADMIN_ABSOLUTE_TTL, ADMIN_IDLE_TTL)
    } else {
        (SITE_ABSOLUTE_TTL, SITE_IDLE_TTL)
    }
}

pub fn normalize_scope(raw: Option<&str>) -> &'static str {
    match raw {
        Some("admin") => "admin",
        _ => "site",
    }
}

pub fn now_utc() -> DateTime<Utc> {
    Utc::now()
}

pub fn bad_request_with_fields(
    code: &'static str,
    message: impl Into<String>,
    fields: impl IntoIterator<Item = (&'static str, &'static str)>,
) -> AppError {
    let mut err = AppError::bad_request(code, message);
    for (name, msg) in fields {
        err = err.field(name, msg);
    }
    err
}

pub fn status_code_from_bool(ok: bool) -> StatusCode {
    if ok {
        StatusCode::OK
    } else {
        StatusCode::INTERNAL_SERVER_ERROR
    }
}

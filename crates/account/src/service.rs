//! 用户 / 会话 / 令牌的数据访问。

use chrono::{Duration, Utc};
use sqlx::{PgPool, Postgres, Transaction};
use uuid::Uuid;

use crate::error::AppResult;
use crate::models::{SessionRow, TokenRow, User};
use crate::security;

pub async fn find_user_by_id(pool: &PgPool, id: i64) -> sqlx::Result<Option<User>> {
    sqlx::query_as::<_, User>("SELECT * FROM users WHERE id = $1")
        .bind(id)
        .fetch_optional(pool)
        .await
}

pub async fn find_user_by_email(pool: &PgPool, email: &str) -> sqlx::Result<Option<User>> {
    sqlx::query_as::<_, User>("SELECT * FROM users WHERE lower(email) = lower($1)")
        .bind(email)
        .fetch_optional(pool)
        .await
}

pub async fn load_session(pool: &PgPool, token_hash: &str) -> sqlx::Result<Option<SessionRow>> {
    sqlx::query_as::<_, SessionRow>(
        "SELECT id, user_id, scope, created_at, last_seen_at, expires_at, revoked_at, ip, user_agent, token_version \
         FROM sessions WHERE token_hash = $1",
    )
    .bind(token_hash)
    .fetch_optional(pool)
    .await
}

pub async fn touch_session(pool: &PgPool, id: Uuid) -> sqlx::Result<()> {
    sqlx::query("UPDATE sessions SET last_seen_at = now() WHERE id = $1")
        .bind(id)
        .execute(pool)
        .await
        .map(|_| ())
}

pub async fn revoke_session(pool: &PgPool, id: Uuid) -> sqlx::Result<()> {
    sqlx::query("UPDATE sessions SET revoked_at = now() WHERE id = $1 AND revoked_at IS NULL")
        .bind(id)
        .execute(pool)
        .await
        .map(|_| ())
}

/// 创建服务端会话：32B 令牌只回传原文，库存 SHA-256。
pub async fn create_session(
    tx: &mut Transaction<'_, Postgres>,
    user: &User,
    scope: &str,
    ip: &str,
    user_agent: &str,
) -> AppResult<(String, Uuid)> {
    let token = security::new_opaque_token();
    let hash = security::token_hash(&token);
    let (absolute, _) = crate::session_ttls(scope);
    let expires_at = Utc::now() + Duration::seconds(absolute.as_secs() as i64);
    let id: Uuid = sqlx::query_scalar(
        r#"INSERT INTO sessions (user_id, token_hash, scope, expires_at, ip, user_agent, token_version)
           VALUES ($1,$2,$3,$4,$5,$6,$7) RETURNING id"#,
    )
    .bind(user.id)
    .bind(hash)
    .bind(scope)
    .bind(expires_at)
    .bind(ip)
    .bind(user_agent.chars().take(300).collect::<String>())
    .bind(user.token_version)
    .fetch_one(&mut **tx)
    .await?;

    // 同一账号最多 5 个活跃会话，超出撤销最旧（Q-02）。
    sqlx::query(
        r#"UPDATE sessions SET revoked_at = now()
           WHERE id IN (
             SELECT id FROM sessions
             WHERE user_id = $1 AND revoked_at IS NULL AND expires_at > now()
             ORDER BY created_at DESC OFFSET $2
           )"#,
    )
    .bind(user.id)
    .bind(crate::MAX_SESSIONS_PER_USER)
    .execute(&mut **tx)
    .await?;
    Ok((token, id))
}

pub async fn revoke_all_sessions(
    tx: &mut Transaction<'_, Postgres>,
    user_id: i64,
) -> sqlx::Result<i64> {
    let result = sqlx::query(
        "UPDATE sessions SET revoked_at = now() WHERE user_id = $1 AND revoked_at IS NULL",
    )
    .bind(user_id)
    .execute(&mut **tx)
    .await?;
    Ok(result.rows_affected() as i64)
}

pub async fn revoke_other_sessions(
    tx: &mut Transaction<'_, Postgres>,
    user_id: i64,
    keep: Uuid,
) -> sqlx::Result<i64> {
    let result = sqlx::query(
        "UPDATE sessions SET revoked_at = now() \
         WHERE user_id = $1 AND id <> $2 AND revoked_at IS NULL",
    )
    .bind(user_id)
    .bind(keep)
    .execute(&mut **tx)
    .await?;
    Ok(result.rows_affected() as i64)
}

pub async fn active_session_count(pool: &PgPool, user_id: i64) -> sqlx::Result<i64> {
    sqlx::query_scalar(
        "SELECT count(*) FROM sessions \
         WHERE user_id = $1 AND revoked_at IS NULL AND expires_at > now()",
    )
    .bind(user_id)
    .fetch_one(pool)
    .await
}

/// 生成一次性令牌：同 purpose 旧令牌立即失效（保留行用于「过期」分支展示）。
pub async fn issue_token(
    tx: &mut Transaction<'_, Postgres>,
    user_id: i64,
    purpose: &str,
    ttl_minutes: i64,
    request_ip: &str,
) -> sqlx::Result<(String, chrono::DateTime<Utc>)> {
    sqlx::query(
        "UPDATE auth_tokens SET superseded_at = now() \
         WHERE user_id = $1 AND purpose = $2 AND used_at IS NULL AND superseded_at IS NULL",
    )
    .bind(user_id)
    .bind(purpose)
    .execute(&mut **tx)
    .await?;
    let token = security::new_opaque_token();
    let hash = security::token_hash(&token);
    let expires_at = Utc::now() + Duration::minutes(ttl_minutes);
    sqlx::query(
        r#"INSERT INTO auth_tokens (user_id, purpose, token_hash, expires_at, request_ip)
           VALUES ($1,$2,$3,$4,$5)"#,
    )
    .bind(user_id)
    .bind(purpose)
    .bind(hash)
    .bind(expires_at)
    .bind(request_ip)
    .execute(&mut **tx)
    .await?;
    Ok((token, expires_at))
}

pub async fn find_token(
    pool: &PgPool,
    token: &str,
    purpose: &str,
) -> sqlx::Result<Option<TokenRow>> {
    sqlx::query_as::<_, TokenRow>(
        "SELECT id, user_id, purpose, expires_at, used_at, superseded_at, created_at \
         FROM auth_tokens WHERE token_hash = $1 AND purpose = $2",
    )
    .bind(security::token_hash(token))
    .bind(purpose)
    .fetch_optional(pool)
    .await
}

pub async fn latest_token_created_at(
    pool: &PgPool,
    user_id: i64,
    purpose: &str,
) -> sqlx::Result<Option<chrono::DateTime<Utc>>> {
    sqlx::query_scalar(
        "SELECT created_at FROM auth_tokens \
         WHERE user_id = $1 AND purpose = $2 ORDER BY created_at DESC LIMIT 1",
    )
    .bind(user_id)
    .bind(purpose)
    .fetch_optional(pool)
    .await
}

pub async fn tokens_created_since(
    pool: &PgPool,
    user_id: i64,
    purpose: &str,
    since: chrono::DateTime<Utc>,
) -> sqlx::Result<i64> {
    sqlx::query_scalar(
        "SELECT count(*) FROM auth_tokens \
         WHERE user_id = $1 AND purpose = $2 AND created_at >= $3",
    )
    .bind(user_id)
    .bind(purpose)
    .bind(since)
    .fetch_one(pool)
    .await
}

pub async fn clear_login_guards_for_email(
    tx: &mut Transaction<'_, Postgres>,
    email: &str,
) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM login_guards WHERE guard_key = $1 OR guard_key LIKE $2")
        .bind(format!("email:{email}"))
        .bind(format!("ipemail:%|{email}"))
        .execute(&mut **tx)
        .await?;
    Ok(())
}

//! 密码、令牌与输入校验。

use std::sync::Arc;

use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::{Algorithm, Argon2, Params, Version};
use rand::rngs::OsRng;
use rand::RngCore;
use sha2::{Digest, Sha256};
use tokio::sync::Semaphore;

pub const ARGON_M_COST: u32 = 32 * 1024; // 32 MiB
pub const ARGON_T_COST: u32 = 3;
pub const ARGON_P_COST: u32 = 1;
pub const ARGON_OUTPUT_LEN: usize = 32;
pub const ARGON_SALT_LEN: usize = 16;
/// 并发验证上限 4（Q-08，峰值约 128 MiB）。
pub const PASSWORD_CONCURRENCY: usize = 4;

const WEAK_PASSWORDS: &[&str] = &[
    "password",
    "password1",
    "12345678",
    "123456789",
    "qwerty123",
    "abc12345",
    "11111111",
    "speedteam",
    "admin123",
    "iloveyou",
];

fn argon2() -> Argon2<'static> {
    let params = Params::new(
        ARGON_M_COST,
        ARGON_T_COST,
        ARGON_P_COST,
        Some(ARGON_OUTPUT_LEN),
    )
    .expect("argon2 params are valid");
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
}

pub fn normalize_email(raw: &str) -> String {
    raw.trim().to_ascii_lowercase()
}

/// 与原型/需求 §5.1 一致的邮箱校验文案。
pub fn validate_email(email: &str) -> Option<&'static str> {
    if email.is_empty() {
        return Some("请输入邮箱地址");
    }
    if email.len() > 254 {
        return Some("邮箱过长，请确认后重试");
    }
    let mut parts = email.split('@');
    let local = parts.next().unwrap_or("");
    let domain = parts.next().unwrap_or("");
    if parts.next().is_some()
        || local.is_empty()
        || domain.is_empty()
        || !domain.contains('.')
        || domain.starts_with('.')
        || domain.ends_with('.')
        || email.chars().any(|c| c.is_whitespace())
    {
        return Some("邮箱格式不正确，请检查 @ 与域名");
    }
    None
}

/// 与原型/需求一致的密码校验：8 位、字母+数字、弱口令、不得包含邮箱前缀。
pub fn validate_password(password: &str, email: &str) -> Option<&'static str> {
    if password.is_empty() {
        return Some("请设置密码");
    }
    if password.chars().count() < 8 {
        return Some("密码至少 8 位");
    }
    let has_alpha = password.chars().any(|c| c.is_ascii_alphabetic());
    let has_digit = password.chars().any(|c| c.is_ascii_digit());
    if !has_alpha || !has_digit {
        return Some("密码需同时包含字母和数字");
    }
    if WEAK_PASSWORDS.contains(&password.to_ascii_lowercase().as_str()) {
        return Some("该密码过于常见，请更换");
    }
    let local = email.split('@').next().unwrap_or("").to_ascii_lowercase();
    if local.chars().count() >= 3 && password.to_ascii_lowercase().contains(&local) {
        return Some("密码不能包含邮箱地址的一部分");
    }
    None
}

pub async fn hash_password(
    sem: &Arc<Semaphore>,
    password: &str,
) -> Result<String, crate::error::AppError> {
    let permit = sem
        .clone()
        .acquire_owned()
        .await
        .map_err(|_| crate::error::AppError::internal("密码服务不可用"))?;
    let password = password.to_string();
    let result = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        hash_password_blocking(&password)
    })
    .await
    .map_err(|_| crate::error::AppError::internal("密码服务不可用"))?;
    result.map_err(Into::into)
}

fn hash_password_blocking(password: &str) -> Result<String, argon2::password_hash::Error> {
    let mut salt = [0u8; ARGON_SALT_LEN];
    OsRng.fill_bytes(&mut salt);
    let salt = SaltString::encode_b64(&salt)?;
    Ok(argon2()
        .hash_password(password.as_bytes(), &salt)?
        .to_string())
}

pub async fn verify_password(sem: &Arc<Semaphore>, password: &str, phc: &str) -> bool {
    let Ok(permit) = sem.clone().acquire_owned().await else {
        return false;
    };
    let password = password.to_string();
    let phc = phc.to_string();
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let Ok(parsed) = PasswordHash::new(&phc) else {
            return false;
        };
        Argon2::default()
            .verify_password(password.as_bytes(), &parsed)
            .is_ok()
    })
    .await
    .unwrap_or(false)
}

/// 不存在的邮箱执行等价耗时验证，降低枚举风险（AC-30）。
pub async fn dummy_verify(sem: &Arc<Semaphore>, dummy_hash: &str, password: &str) {
    let _ = verify_password(sem, password, dummy_hash).await;
}

pub fn needs_rehash(phc: &str) -> bool {
    let Ok(parsed) = PasswordHash::new(phc) else {
        return true;
    };
    let get = |key: &str| {
        parsed
            .params
            .get(key)
            .and_then(|v| v.decimal().ok())
            .unwrap_or(0)
    };
    get("m") < ARGON_M_COST
        || get("t") < ARGON_T_COST
        || get("p") < ARGON_P_COST
        || parsed
            .hash
            .as_ref()
            .map(|h| h.len() < ARGON_OUTPUT_LEN)
            .unwrap_or(true)
}

/// 32B CSPRNG 不透明令牌（hex 编码，64 字符）。
pub fn new_opaque_token() -> String {
    let mut bytes = [0u8; 32];
    OsRng.fill_bytes(&mut bytes);
    hex::encode(bytes)
}

pub fn sha256_hex(input: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(input);
    hex::encode(hasher.finalize())
}

pub fn token_hash(token: &str) -> String {
    sha256_hex(token.as_bytes())
}

/// 密码强度（仅前端使用；后端二次校验规则）。
pub fn password_level(password: &str) -> u8 {
    let mut level = 0;
    if password.chars().count() >= 8 {
        level += 1;
    }
    if password.chars().count() >= 12 {
        level += 1;
    }
    if password.chars().any(|c| c.is_ascii_alphabetic())
        && password.chars().any(|c| c.is_ascii_digit())
    {
        level += 1;
    }
    if password.chars().any(|c| !c.is_ascii_alphanumeric()) {
        level += 1;
    }
    level.min(3)
}

//! 配置：全部来自环境变量，启动即校验（生产环境 outbox 直接失败，AC-27）。

use std::net::SocketAddr;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MailMode {
    /// 未配置 SMTP：邮件写入本地目录，不真实发送。
    Outbox,
    /// 生产：真实 SMTP。
    Smtp,
    /// 非生产：只给白名单收件人真实发信，其余落 outbox。
    Whitelist,
}

impl MailMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Outbox => "outbox",
            Self::Smtp => "smtp",
            Self::Whitelist => "whitelist",
        }
    }
}

#[derive(Debug, Clone)]
pub struct SmtpConfig {
    pub host: String,
    pub port: u16,
    pub username: Option<String>,
    pub password: Option<String>,
    pub from: String,
    pub from_name: String,
}

#[derive(Debug, Clone)]
pub struct Config {
    pub bind: SocketAddr,
    pub database_url: String,
    pub app_env: String,
    pub app_origins: Vec<String>,
    pub public_base_url: String,
    pub mail_mode: MailMode,
    pub outbox_dir: PathBuf,
    pub export_dir: PathBuf,
    pub smtp: Option<SmtpConfig>,
    pub mail_whitelist: Vec<String>,
    pub audit_hmac_key: Vec<u8>,
}

const DEFAULT_BIND: &str = "127.0.0.1:18090";
const DEFAULT_PUBLIC_BASE_URL: &str = "http://localhost:5174";
const DEFAULT_OUTBOX: &str = "var/mail-outbox";
const DEFAULT_EXPORT_DIR: &str = "var/exports";
const DEV_HMAC_KEY: &str = "dev-only-audit-hmac-key-change-me";

impl Config {
    pub fn from_env() -> Result<Self, ConfigError> {
        Self::from_lookup(|key| std::env::var(key).ok())
    }

    pub fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> Result<Self, ConfigError> {
        let app_env = lookup("APP_ENV").unwrap_or_else(|| "development".into());
        let production = app_env.eq_ignore_ascii_case("production");

        let bind_raw = lookup("ACCOUNT_BIND").unwrap_or_else(|| DEFAULT_BIND.into());
        let bind = bind_raw
            .parse::<SocketAddr>()
            .map_err(|_| ConfigError::Invalid {
                key: "ACCOUNT_BIND",
                value: bind_raw,
                expected: "ip:port",
            })?;

        let database_url = lookup("DATABASE_URL").ok_or(ConfigError::Missing("DATABASE_URL"))?;

        let public_base_url = lookup("PUBLIC_BASE_URL")
            .unwrap_or_else(|| DEFAULT_PUBLIC_BASE_URL.into())
            .trim_end_matches('/')
            .to_string();

        let app_origins = lookup("APP_ORIGINS")
            .unwrap_or_else(|| {
                "http://localhost:5174,http://127.0.0.1:5174,http://localhost:18090,http://127.0.0.1:18090"
                    .into()
            })
            .split(',')
            .map(|v| v.trim().trim_end_matches('/').to_string())
            .filter(|v| !v.is_empty())
            .collect::<Vec<_>>();

        let mail_mode_raw = lookup("MAIL_MODE").unwrap_or_else(|| {
            if production {
                "smtp".into()
            } else {
                "outbox".into()
            }
        });
        let mail_mode = match mail_mode_raw.to_ascii_lowercase().as_str() {
            "outbox" => MailMode::Outbox,
            "smtp" => MailMode::Smtp,
            "whitelist" => MailMode::Whitelist,
            other => {
                return Err(ConfigError::Invalid {
                    key: "MAIL_MODE",
                    value: other.into(),
                    expected: "outbox|smtp|whitelist",
                })
            }
        };

        if production && mail_mode == MailMode::Outbox {
            return Err(ConfigError::ProductionOutbox);
        }
        if !production && mail_mode == MailMode::Smtp {
            return Err(ConfigError::NonProductionSmtp);
        }

        let smtp = if matches!(mail_mode, MailMode::Smtp | MailMode::Whitelist) {
            let host = lookup("SMTP_HOST").ok_or(ConfigError::Missing("SMTP_HOST"))?;
            let port = lookup("SMTP_PORT")
                .unwrap_or_else(|| "587".into())
                .parse::<u16>()
                .map_err(|_| ConfigError::Invalid {
                    key: "SMTP_PORT",
                    value: "invalid".into(),
                    expected: "1..=65535",
                })?;
            let username = lookup("SMTP_USERNAME").filter(|v| !v.is_empty());
            let password = lookup("SMTP_PASSWORD").filter(|v| !v.is_empty());
            let from = lookup("SMTP_FROM").unwrap_or_else(|| "no-reply@mail.speedteam.dev".into());
            let from_name = lookup("SMTP_FROM_NAME").unwrap_or_else(|| "speedteam".into());
            Some(SmtpConfig {
                host,
                port,
                username,
                password,
                from,
                from_name,
            })
        } else {
            None
        };

        let mail_whitelist = lookup("MAIL_WHITELIST")
            .unwrap_or_default()
            .split(',')
            .map(|v| v.trim().to_ascii_lowercase())
            .filter(|v| !v.is_empty())
            .collect::<Vec<_>>();
        if mail_mode == MailMode::Whitelist && mail_whitelist.is_empty() {
            return Err(ConfigError::Missing("MAIL_WHITELIST"));
        }

        let outbox_dir = lookup("MAIL_OUTBOX_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(DEFAULT_OUTBOX));
        let export_dir = lookup("EXPORT_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(DEFAULT_EXPORT_DIR));

        let audit_hmac_key = match lookup("AUDIT_HMAC_KEY") {
            Some(key) if key.len() >= 16 => key.into_bytes(),
            Some(_) => {
                return Err(ConfigError::Invalid {
                    key: "AUDIT_HMAC_KEY",
                    value: "too-short".into(),
                    expected: ">= 16 chars",
                })
            }
            None if production => return Err(ConfigError::Missing("AUDIT_HMAC_KEY")),
            None => {
                tracing::warn!("AUDIT_HMAC_KEY 未配置，使用开发默认值（仅非生产）");
                DEV_HMAC_KEY.as_bytes().to_vec()
            }
        };

        Ok(Self {
            bind,
            database_url,
            app_env,
            app_origins,
            public_base_url,
            mail_mode,
            outbox_dir,
            export_dir,
            smtp,
            mail_whitelist,
            audit_hmac_key,
        })
    }

    pub fn is_production(&self) -> bool {
        self.app_env.eq_ignore_ascii_case("production")
    }

    pub fn dev_outbox_enabled(&self) -> bool {
        !self.is_production() && self.mail_mode == MailMode::Outbox
    }
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ConfigError {
    #[error("missing required env: {0}")]
    Missing(&'static str),
    #[error("invalid value for {key}: `{value}` (expected {expected})")]
    Invalid {
        key: &'static str,
        value: String,
        expected: &'static str,
    },
    #[error("production 环境禁止以 outbox 模式启动（APP_ENV=production + MAIL_MODE=outbox）")]
    ProductionOutbox,
    #[error("非生产环境禁止 MAIL_MODE=smtp，请使用 outbox 或 whitelist")]
    NonProductionSmtp,
}

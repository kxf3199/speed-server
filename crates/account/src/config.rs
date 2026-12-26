//! 配置：全部来自环境变量，启动即校验（生产环境 outbox 直接失败，AC-27）。

use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

use crate::object_store::{LockMode, S3Config};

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
pub enum ArchiveStoreConfig {
    File { dir: PathBuf },
    S3(S3Config),
}

#[derive(Debug, Clone)]
pub struct ArchiveSettings {
    pub store: Option<ArchiveStoreConfig>,
    /// 在线保留天数（AC-32：满 180 天的月分区才可归档/下线）。
    pub retention_days: i64,
    /// 归档总保留天数（默认 2 年），用于 Object Lock 到期时间。
    pub total_retention_days: i64,
    pub lock_mode: LockMode,
}

#[derive(Debug, Clone)]
pub struct Config {
    pub bind: SocketAddr,
    pub database_url: String,
    /// 维护连接（归档/删档/DETACH 分区），缺省时复用 DATABASE_URL。
    pub maintenance_database_url: Option<String>,
    pub app_env: String,
    pub app_origins: Vec<String>,
    pub public_base_url: String,
    pub mail_mode: MailMode,
    pub outbox_dir: PathBuf,
    pub export_dir: PathBuf,
    pub export_timeout: Duration,
    pub smtp: Option<SmtpConfig>,
    pub mail_whitelist: Vec<String>,
    pub audit_hmac_key: Vec<u8>,
    pub archive: ArchiveSettings,
    /// 每日 Merkle 锚点进程内调度（生产默认开启，测试/开发默认关闭）。
    pub anchor_scheduler: bool,
}

const DEFAULT_BIND: &str = "127.0.0.1:18090";
const DEFAULT_PUBLIC_BASE_URL: &str = "http://localhost:5174";
const DEFAULT_OUTBOX: &str = "var/mail-outbox";
const DEFAULT_EXPORT_DIR: &str = "var/exports";
const DEFAULT_ARCHIVE_DIR: &str = "var/archive-objects";
const DEV_HMAC_KEY: &str = "dev-only-audit-hmac-key-change-me";
pub const DEFAULT_EXPORT_TIMEOUT_SECS: u64 = 30;
pub const DEFAULT_RETENTION_DAYS: i64 = 180;
pub const DEFAULT_TOTAL_RETENTION_DAYS: i64 = 730;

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

        let export_timeout_secs = match lookup("EXPORT_TIMEOUT_SECS") {
            Some(raw) => raw.parse::<u64>().map_err(|_| ConfigError::Invalid {
                key: "EXPORT_TIMEOUT_SECS",
                value: raw.clone(),
                expected: "0..=300",
            })?,
            None => DEFAULT_EXPORT_TIMEOUT_SECS,
        };
        if export_timeout_secs > 300 {
            return Err(ConfigError::Invalid {
                key: "EXPORT_TIMEOUT_SECS",
                value: export_timeout_secs.to_string(),
                expected: "0..=300",
            });
        }

        let archive = load_archive_settings(|key| lookup(key))?;

        let anchor_scheduler = match lookup("AUDIT_ANCHOR_SCHEDULER")
            .map(|v| v.to_ascii_lowercase())
            .as_deref()
        {
            Some("on" | "true" | "1") => true,
            Some("off" | "false" | "0") => false,
            Some(other) => {
                return Err(ConfigError::Invalid {
                    key: "AUDIT_ANCHOR_SCHEDULER",
                    value: other.into(),
                    expected: "on|off",
                })
            }
            None => production,
        };

        if production && archive.store.is_none() {
            tracing::warn!("未配置 ARCHIVE_STORE，生产环境请为审计归档与锚点对象存储进行配置");
        }

        Ok(Self {
            bind,
            database_url,
            maintenance_database_url: lookup("MAINT_DATABASE_URL").filter(|v| !v.is_empty()),
            app_env,
            app_origins,
            public_base_url,
            mail_mode,
            outbox_dir,
            export_dir,
            export_timeout: Duration::from_secs(export_timeout_secs),
            smtp,
            mail_whitelist,
            audit_hmac_key,
            archive,
            anchor_scheduler,
        })
    }

    pub fn is_production(&self) -> bool {
        self.app_env.eq_ignore_ascii_case("production")
    }

    /// 维护操作（归档、DETACH/DROP 月分区）必须使用独立的高权限连接。
    pub fn maintenance_url(&self) -> &str {
        self.maintenance_database_url
            .as_deref()
            .unwrap_or(&self.database_url)
    }

    pub fn dev_outbox_enabled(&self) -> bool {
        !self.is_production() && self.mail_mode == MailMode::Outbox
    }
}

/// 归档相关配置可被服务端与 audit-cli 复用（CLI 不依赖邮件等其它必填项）。
pub fn load_archive_settings(
    lookup: impl Fn(&str) -> Option<String>,
) -> Result<ArchiveSettings, ConfigError> {
    let retention_days = parse_days(
        lookup("AUDIT_RETENTION_DAYS"),
        DEFAULT_RETENTION_DAYS,
        "AUDIT_RETENTION_DAYS",
    )?;
    let total_retention_days = parse_days(
        lookup("AUDIT_TOTAL_RETENTION_DAYS"),
        DEFAULT_TOTAL_RETENTION_DAYS,
        "AUDIT_TOTAL_RETENTION_DAYS",
    )?;

    let lock_mode = match lookup("S3_LOCK_MODE")
        .unwrap_or_else(|| "COMPLIANCE".into())
        .to_ascii_uppercase()
        .as_str()
    {
        "COMPLIANCE" => LockMode::Compliance,
        "GOVERNANCE" => LockMode::Governance,
        other => {
            return Err(ConfigError::Invalid {
                key: "S3_LOCK_MODE",
                value: other.into(),
                expected: "COMPLIANCE|GOVERNANCE",
            })
        }
    };

    let store = match lookup("ARCHIVE_STORE").map(|v| v.to_ascii_lowercase()) {
        None => None,
        Some(ref v) if v.is_empty() => None,
        Some(ref v) if v == "file" => Some(ArchiveStoreConfig::File {
            dir: lookup("ARCHIVE_DIR")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from(DEFAULT_ARCHIVE_DIR)),
        }),
        Some(ref v) if v == "s3" => {
            let endpoint = lookup("S3_ENDPOINT").ok_or(ConfigError::Missing("S3_ENDPOINT"))?;
            let bucket = lookup("S3_BUCKET").ok_or(ConfigError::Missing("S3_BUCKET"))?;
            let access_key =
                lookup("S3_ACCESS_KEY").ok_or(ConfigError::Missing("S3_ACCESS_KEY"))?;
            let secret_key =
                lookup("S3_SECRET_KEY").ok_or(ConfigError::Missing("S3_SECRET_KEY"))?;
            Some(ArchiveStoreConfig::S3(S3Config {
                endpoint,
                region: lookup("S3_REGION").unwrap_or_else(|| "us-east-1".into()),
                bucket,
                access_key,
                secret_key,
                session_token: lookup("S3_SESSION_TOKEN").filter(|v| !v.is_empty()),
                force_path_style: lookup("S3_FORCE_PATH_STYLE")
                    .map(|v| !matches!(v.as_str(), "0" | "false" | "no"))
                    .unwrap_or(true),
            }))
        }
        Some(v) => {
            return Err(ConfigError::Invalid {
                key: "ARCHIVE_STORE",
                value: v,
                expected: "file|s3",
            })
        }
    };

    Ok(ArchiveSettings {
        store,
        retention_days,
        total_retention_days,
        lock_mode,
    })
}

fn parse_days(raw: Option<String>, default: i64, key: &'static str) -> Result<i64, ConfigError> {
    match raw {
        None => Ok(default),
        Some(value) => match value.parse::<i64>() {
            Ok(days) if (1..=3650).contains(&days) => Ok(days),
            _ => Err(ConfigError::Invalid {
                key,
                value,
                expected: "1..=3650",
            }),
        },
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

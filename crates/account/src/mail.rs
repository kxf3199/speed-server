//! 邮件抽象：SMTP / 本地 outbox / 白名单（非生产）。

use std::path::{Path, PathBuf};
use std::time::Duration;

use async_trait::async_trait;
use lettre::message::header::ContentType;
use lettre::message::Mailbox;
use lettre::transport::smtp::authentication::Credentials;
use lettre::transport::smtp::client::{Tls, TlsParameters};
use lettre::{AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};
use serde::Serialize;

use crate::config::{Config, MailMode};

#[derive(Debug, Clone)]
pub struct MailMessage {
    pub to: String,
    pub subject: String,
    pub kind: String,
    pub link: Option<String>,
    pub text: String,
    pub html: String,
}

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct MailError(pub String);

#[async_trait]
pub trait Mailer: Send + Sync {
    fn mode(&self) -> &'static str;
    async fn send(&self, msg: &MailMessage) -> Result<(), MailError>;
}

/// 未配置 SMTP：写 `.eml` 到本地目录，不真实发送。
pub struct OutboxMailer {
    dir: PathBuf,
}

impl OutboxMailer {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }
}

#[async_trait]
impl Mailer for OutboxMailer {
    fn mode(&self) -> &'static str {
        "outbox"
    }

    async fn send(&self, msg: &MailMessage) -> Result<(), MailError> {
        tokio::fs::create_dir_all(&self.dir)
            .await
            .map_err(|e| MailError(format!("创建 outbox 目录失败: {e}")))?;
        let now = chrono::Utc::now();
        let safe_to = msg
            .to
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '.' || c == '@' {
                    c
                } else {
                    '_'
                }
            })
            .collect::<String>();
        let file = self.dir.join(format!(
            "{}-{}-{}.eml",
            now.timestamp_millis(),
            safe_to,
            &crate::security::sha256_hex(msg.to.as_bytes())[..8]
        ));
        let mut raw = String::new();
        raw.push_str(&format!("To: {}\n", msg.to));
        raw.push_str("From: speedteam <no-reply@mail.speedteam.dev>\n");
        raw.push_str(&format!("Subject: {}\n", msg.subject));
        raw.push_str(&format!("Date: {}\n", now.to_rfc2822()));
        raw.push_str(&format!(
            "Message-ID: <{}@speedteam.dev>\n",
            uuid::Uuid::new_v4()
        ));
        raw.push_str("MIME-Version: 1.0\n");
        raw.push_str("Content-Type: text/html; charset=utf-8\n");
        raw.push_str(&format!("X-Speedteam-Kind: {}\n", msg.kind));
        raw.push_str(&format!(
            "X-Speedteam-Link: {}\n",
            msg.link.as_deref().unwrap_or("")
        ));
        raw.push('\n');
        raw.push_str(&msg.html);
        tokio::fs::write(&file, raw)
            .await
            .map_err(|e| MailError(format!("写入 outbox 失败: {e}")))?;
        Ok(())
    }
}

pub struct SmtpMailer {
    transport: AsyncSmtpTransport<Tokio1Executor>,
    from: Mailbox,
}

impl SmtpMailer {
    pub fn from_config(cfg: &crate::config::SmtpConfig) -> Result<Self, MailError> {
        let from = format!("{} <{}>", cfg.from_name, cfg.from)
            .parse::<Mailbox>()
            .map_err(|e| MailError(format!("发件人格式非法: {e}")))?;
        let mut builder = AsyncSmtpTransport::<Tokio1Executor>::relay(&cfg.host)
            .map_err(|e| MailError(format!("SMTP 配置失败: {e}")))?
            .port(cfg.port)
            .timeout(Some(Duration::from_secs(5)));
        if cfg.port == 465 {
            let tls = TlsParameters::new(cfg.host.clone())
                .map_err(|e| MailError(format!("TLS 配置失败: {e}")))?;
            builder = builder.tls(Tls::Wrapper(tls));
        }
        if let (Some(user), Some(pass)) = (&cfg.username, &cfg.password) {
            builder = builder.credentials(Credentials::new(user.clone(), pass.clone()));
        }
        Ok(Self {
            transport: builder.build(),
            from,
        })
    }

    async fn deliver(&self, msg: &MailMessage) -> Result<(), MailError> {
        let email = Message::builder()
            .from(self.from.clone())
            .to(msg
                .to
                .parse::<Mailbox>()
                .map_err(|e| MailError(format!("收件人格式非法: {e}")))?)
            .subject(msg.subject.clone())
            .header(ContentType::TEXT_HTML)
            .body(msg.html.clone())
            .map_err(|e| MailError(format!("构造邮件失败: {e}")))?;
        // 总超时 10s，失败重试 1 次（Q-03）。
        for attempt in 0..2 {
            match tokio::time::timeout(Duration::from_secs(10), self.transport.send(email.clone()))
                .await
            {
                Ok(Ok(_)) => return Ok(()),
                Ok(Err(e)) => {
                    tracing::warn!(attempt, error = %e, "SMTP 发送失败");
                }
                Err(_) => tracing::warn!(attempt, "SMTP 发送超时"),
            }
        }
        Err(MailError("邮件发送失败，请检查 SMTP 配置".into()))
    }
}

#[async_trait]
impl Mailer for SmtpMailer {
    fn mode(&self) -> &'static str {
        "smtp"
    }

    async fn send(&self, msg: &MailMessage) -> Result<(), MailError> {
        self.deliver(msg).await
    }
}

/// 非生产白名单：仅白名单收件人真实发送，其余落 outbox 便于联调。
pub struct WhitelistMailer {
    inner: SmtpMailer,
    fallback: OutboxMailer,
    allowed: Vec<String>,
}

impl WhitelistMailer {
    pub fn new(
        cfg: &crate::config::SmtpConfig,
        outbox_dir: PathBuf,
        allowed: Vec<String>,
    ) -> Result<Self, MailError> {
        Ok(Self {
            inner: SmtpMailer::from_config(cfg)?,
            fallback: OutboxMailer::new(outbox_dir),
            allowed,
        })
    }
}

#[async_trait]
impl Mailer for WhitelistMailer {
    fn mode(&self) -> &'static str {
        "whitelist"
    }

    async fn send(&self, msg: &MailMessage) -> Result<(), MailError> {
        if self
            .allowed
            .iter()
            .any(|v| v == &msg.to.to_ascii_lowercase())
        {
            self.inner.send(msg).await
        } else {
            self.fallback.send(msg).await
        }
    }
}

pub fn build_mailer(cfg: &Config) -> Result<std::sync::Arc<dyn Mailer>, MailError> {
    match cfg.mail_mode {
        MailMode::Outbox => Ok(std::sync::Arc::new(OutboxMailer::new(
            cfg.outbox_dir.clone(),
        ))),
        MailMode::Smtp => {
            let smtp = cfg
                .smtp
                .as_ref()
                .ok_or_else(|| MailError("缺少 SMTP 配置".into()))?;
            Ok(std::sync::Arc::new(SmtpMailer::from_config(smtp)?))
        }
        MailMode::Whitelist => {
            let smtp = cfg
                .smtp
                .as_ref()
                .ok_or_else(|| MailError("缺少 SMTP 配置".into()))?;
            Ok(std::sync::Arc::new(WhitelistMailer::new(
                smtp,
                cfg.outbox_dir.clone(),
                cfg.mail_whitelist.clone(),
            )?))
        }
    }
}

pub fn activation_link(base: &str, token: &str) -> String {
    format!("{base}/#/activate/{token}")
}

pub fn reset_link(base: &str, token: &str) -> String {
    format!("{base}/#/reset-password/{token}")
}

pub fn activation_mail(to: &str, link: &str) -> MailMessage {
    MailMessage {
        to: to.to_string(),
        subject: "激活你的 speedteam 账号".into(),
        kind: "activate".into(),
        link: Some(link.to_string()),
        text: format!(
            "欢迎加入 speedteam！请在 24 小时内打开以下链接激活账号：{link}\n如非本人操作请忽略本邮件。"
        ),
        html: format!(
            "<p>欢迎加入 speedteam！</p><p>请在 24 小时内点击下方按钮激活账号：</p>\
             <p><a href=\"{link}\" style=\"display:inline-block;background:#2f52d0;color:#fff;padding:10px 18px;\
             border-radius:8px;text-decoration:none\">激活账号</a></p>\
             <p>或复制链接到浏览器：{link}</p><p>激活链接 24 小时内有效且仅可使用一次；重新发送会使旧链接失效。</p>\
             <p>如非本人操作，请忽略本邮件。</p>"
        ),
    }
}

pub fn reset_mail(to: &str, link: &str) -> MailMessage {
    MailMessage {
        to: to.to_string(),
        subject: "重置你的 speedteam 密码".into(),
        kind: "reset".into(),
        link: Some(link.to_string()),
        text: format!(
            "我们收到了重置 speedteam 密码的请求。请在 30 分钟内打开以下链接设置新密码：{link}\n如非本人操作请忽略本邮件。"
        ),
        html: format!(
            "<p>我们收到了重置 speedteam 密码的请求。</p><p>请在 30 分钟内点击下方按钮设置新密码：</p>\
             <p><a href=\"{link}\" style=\"display:inline-block;background:#2f52d0;color:#fff;padding:10px 18px;\
             border-radius:8px;text-decoration:none\">设置新密码</a></p>\
             <p>或复制链接到浏览器：{link}</p><p>重置链接 30 分钟内有效且仅可使用一次；重置成功后其他设备将退出登录。</p>\
             <p>如非本人操作，请忽略本邮件，你的密码不会被修改。</p>"
        ),
    }
}

#[derive(Debug, Serialize)]
pub struct OutboxEntry {
    pub file: String,
    pub to: String,
    pub subject: String,
    pub kind: String,
    pub link: String,
    pub created_at: String,
}

/// 读取最近 N 封 outbox 邮件（仅开发模式接口使用）。
pub async fn list_outbox(dir: &Path, limit: usize) -> Result<Vec<OutboxEntry>, MailError> {
    let mut entries: Vec<(chrono::DateTime<chrono::Utc>, PathBuf)> = Vec::new();
    let mut rd = match tokio::fs::read_dir(dir).await {
        Ok(rd) => rd,
        Err(_) => return Ok(Vec::new()),
    };
    while let Ok(Some(entry)) = rd.next_entry().await {
        let path = entry.path();
        if path.extension().and_then(|v| v.to_str()) != Some("eml") {
            continue;
        }
        let meta = entry.metadata().await.ok();
        let modified = meta
            .and_then(|m| m.modified().ok())
            .map(chrono::DateTime::<chrono::Utc>::from)
            .unwrap_or_else(chrono::Utc::now);
        entries.push((modified, path));
    }
    entries.sort_by_key(|a| std::cmp::Reverse(a.0));
    entries.truncate(limit);

    let mut out = Vec::new();
    for (modified, path) in entries {
        let Ok(raw) = tokio::fs::read_to_string(&path).await else {
            continue;
        };
        let header = |name: &str| {
            raw.lines()
                .take_while(|l| !l.trim().is_empty())
                .find_map(|l| l.strip_prefix(&format!("{name}: ")))
                .unwrap_or("")
                .to_string()
        };
        out.push(OutboxEntry {
            file: path
                .file_name()
                .and_then(|v| v.to_str())
                .unwrap_or("")
                .to_string(),
            to: header("To"),
            subject: header("Subject"),
            kind: header("X-Speedteam-Kind"),
            link: header("X-Speedteam-Link"),
            created_at: modified.to_rfc3339(),
        });
    }
    Ok(out)
}

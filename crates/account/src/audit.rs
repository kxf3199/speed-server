//! 审计：逐条哈希链（seq + prev_hash + hash）+ 每日 Merkle 根与 HMAC 锚点。

use chrono::{DateTime, NaiveDate, SecondsFormat, TimeZone, Utc};
use hmac::{Hmac, Mac};
use serde_json::Value;
use sha2::{Digest, Sha256};
use sqlx::{PgPool, Postgres, Transaction};

pub const GENESIS_HASH: &str = "0000000000000000000000000000000000000000000000000000000000000000";

#[derive(Debug, Clone)]
pub struct NewAudit<'a> {
    pub actor_id: Option<i64>,
    pub actor_email: &'a str,
    pub actor_name: &'a str,
    pub action: &'a str,
    pub target_type: &'a str,
    pub target_id: Option<i64>,
    pub target_label: &'a str,
    pub result: &'a str,
    pub ip: &'a str,
    pub user_agent: &'a str,
    pub reason: &'a str,
    pub detail: Value,
}

impl<'a> NewAudit<'a> {
    pub fn new(action: &'a str) -> Self {
        Self {
            actor_id: None,
            actor_email: "",
            actor_name: "",
            action,
            target_type: "",
            target_id: None,
            target_label: "",
            result: "success",
            ip: "",
            user_agent: "",
            reason: "",
            detail: Value::Object(Default::default()),
        }
    }
}

#[derive(Debug, Clone)]
pub struct AuditRecord {
    pub id: i64,
    pub seq: i64,
    pub occurred_at: DateTime<Utc>,
    pub prev_hash: String,
    pub hash: String,
}

#[allow(clippy::too_many_arguments)]
pub fn canonical_payload(
    seq: i64,
    occurred_at: DateTime<Utc>,
    actor_id: Option<i64>,
    actor_email: &str,
    actor_name: &str,
    action: &str,
    target_type: &str,
    target_id: Option<i64>,
    target_label: &str,
    result: &str,
    ip: &str,
    user_agent: &str,
    reason: &str,
    detail: &Value,
) -> String {
    serde_json::json!({
        "seq": seq,
        "occurred_at": occurred_at.to_rfc3339_opts(SecondsFormat::Micros, true),
        "actor_id": actor_id,
        "actor_email": actor_email,
        "actor_name": actor_name,
        "action": action,
        "target_type": target_type,
        "target_id": target_id,
        "target_label": target_label,
        "result": result,
        "ip": ip,
        "user_agent": user_agent,
        "reason": reason,
        "detail": detail,
    })
    .to_string()
}

fn chain_hash(prev_hash: &str, canonical: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(prev_hash.as_bytes());
    hasher.update(canonical.as_bytes());
    hex::encode(hasher.finalize())
}

pub async fn append(pool: &PgPool, entry: NewAudit<'_>) -> Result<AuditRecord, sqlx::Error> {
    let mut tx = pool.begin().await?;
    let record = append_tx(&mut tx, entry).await?;
    tx.commit().await?;
    Ok(record)
}

/// 在业务事务内追加一条审计：seq 由链头行 `FOR UPDATE` 分配。
pub async fn append_tx(
    tx: &mut Transaction<'_, Postgres>,
    entry: NewAudit<'_>,
) -> Result<AuditRecord, sqlx::Error> {
    let (last_seq, last_hash): (i64, String) =
        sqlx::query_as("SELECT last_seq, last_hash FROM audit_chain_head WHERE id = 1 FOR UPDATE")
            .fetch_one(&mut **tx)
            .await?;
    let seq = last_seq + 1;
    let occurred_at =
        DateTime::from_timestamp_micros(Utc::now().timestamp_micros()).unwrap_or_else(Utc::now);
    let canonical = canonical_payload(
        seq,
        occurred_at,
        entry.actor_id,
        entry.actor_email,
        entry.actor_name,
        entry.action,
        entry.target_type,
        entry.target_id,
        entry.target_label,
        entry.result,
        entry.ip,
        entry.user_agent,
        entry.reason,
        &entry.detail,
    );
    let hash = chain_hash(&last_hash, &canonical);

    let id: i64 = sqlx::query_scalar(
        r#"INSERT INTO audit_log (
            seq, occurred_at, actor_id, actor_email, actor_name, action,
            target_type, target_id, target_label, result, ip, user_agent,
            reason, detail, prev_hash, hash
        ) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16)
        RETURNING id"#,
    )
    .bind(seq)
    .bind(occurred_at)
    .bind(entry.actor_id)
    .bind(entry.actor_email)
    .bind(entry.actor_name)
    .bind(entry.action)
    .bind(entry.target_type)
    .bind(entry.target_id)
    .bind(entry.target_label)
    .bind(entry.result)
    .bind(entry.ip)
    .bind(entry.user_agent)
    .bind(entry.reason)
    .bind(entry.detail)
    .bind(&last_hash)
    .bind(&hash)
    .fetch_one(&mut **tx)
    .await?;

    sqlx::query("UPDATE audit_chain_head SET last_seq = $1, last_hash = $2, updated_at = now() WHERE id = 1")
        .bind(seq)
        .bind(&hash)
        .execute(&mut **tx)
        .await?;

    Ok(AuditRecord {
        id,
        seq,
        occurred_at,
        prev_hash: last_hash,
        hash,
    })
}

#[derive(Debug, Default)]
pub struct VerifyReport {
    pub ok: bool,
    pub checked: i64,
    pub first_seq: Option<i64>,
    pub last_seq: Option<i64>,
    pub first_broken_seq: Option<i64>,
    pub error: Option<String>,
    pub anchors_checked: i64,
    pub anchor_error: Option<String>,
}

impl VerifyReport {
    pub fn summary(&self) -> String {
        if self.ok {
            format!(
                "OK: 链连续，校验 {} 条（seq {}..{}），锚点 {} 个",
                self.checked,
                self.first_seq.unwrap_or(0),
                self.last_seq.unwrap_or(0),
                self.anchors_checked
            )
        } else if let Some(seq) = self.first_broken_seq {
            format!(
                "FAIL: 第一条断链 seq={}（{}）",
                seq,
                self.error.as_deref().unwrap_or("hash mismatch")
            )
        } else {
            format!(
                "FAIL: {}",
                self.anchor_error
                    .as_deref()
                    .or(self.error.as_deref())
                    .unwrap_or("unknown")
            )
        }
    }
}

/// 校验链连续性；返回第一条断链的 seq。
pub async fn verify(
    pool: &PgPool,
    hmac_key: &[u8],
    from_seq: Option<i64>,
    to_seq: Option<i64>,
) -> Result<VerifyReport, sqlx::Error> {
    let mut report = VerifyReport {
        ok: true,
        ..Default::default()
    };
    let rows = sqlx::query_as::<_, crate::models::AuditRow>(
        r#"SELECT id, seq, occurred_at, actor_id, actor_email, actor_name, action,
                  target_type, target_id, target_label, result, ip, user_agent,
                  reason, detail, prev_hash, hash
           FROM audit_log
           WHERE ($1::bigint IS NULL OR seq >= $1)
             AND ($2::bigint IS NULL OR seq <= $2)
           ORDER BY seq ASC"#,
    )
    .bind(from_seq)
    .bind(to_seq)
    .fetch_all(pool)
    .await?;

    let mut expected_prev: Option<String> = None;
    let mut expected_seq: Option<i64> = None;
    for row in &rows {
        if let Some(expect) = expected_seq {
            if row.seq != expect {
                report.ok = false;
                report.first_broken_seq = Some(row.seq);
                report.error = Some(format!("seq 不连续，期望 {expect}"));
                break;
            }
        }
        if let Some(prev) = &expected_prev {
            if row.prev_hash.trim() != prev {
                report.ok = false;
                report.first_broken_seq = Some(row.seq);
                report.error = Some("prev_hash 与上一条 hash 不一致".into());
                break;
            }
        }
        let canonical = canonical_payload(
            row.seq,
            row.occurred_at,
            row.actor_id,
            &row.actor_email,
            &row.actor_name,
            &row.action,
            &row.target_type,
            row.target_id,
            &row.target_label,
            &row.result,
            &row.ip,
            &row.user_agent,
            &row.reason,
            &row.detail,
        );
        let computed = chain_hash(row.prev_hash.trim(), &canonical);
        if computed != row.hash.trim() {
            report.ok = false;
            report.first_broken_seq = Some(row.seq);
            report.error = Some("hash 与规范化载荷不匹配".into());
            break;
        }
        expected_prev = Some(row.hash.trim().to_string());
        expected_seq = Some(row.seq + 1);
    }
    report.checked = rows.len() as i64;
    report.first_seq = rows.first().map(|r| r.seq);
    report.last_seq = rows.last().map(|r| r.seq);

    if report.ok {
        let anchors = sqlx::query_as::<_, (NaiveDate, String, String, String, i64)>(
            "SELECT anchor_date, merkle_root, prev_anchor_hash, hmac, record_count \
             FROM audit_anchor ORDER BY anchor_date ASC",
        )
        .fetch_all(pool)
        .await?;
        let mut prev_hmac = GENESIS_HASH.to_string();
        for (date, root, prev_anchor, stored_hmac, stored_count) in anchors {
            report.anchors_checked += 1;
            let hashes = day_hashes(pool, date).await?;
            let computed_root = merkle_root(&hashes);
            if computed_root != root.trim() {
                report.ok = false;
                report.anchor_error = Some(format!(
                    "锚点 {date} Merkle 根不一致（记录 {} 条，锚点记录 {} 条）",
                    hashes.len(),
                    stored_count
                ));
                break;
            }
            if prev_anchor.trim() != prev_hmac {
                report.ok = false;
                report.anchor_error = Some(format!("锚点 {date} prev_anchor_hash 不一致"));
                break;
            }
            let expected = anchor_hmac(hmac_key, date, &computed_root, &prev_hmac);
            if expected != stored_hmac.trim() {
                report.ok = false;
                report.anchor_error = Some(format!("锚点 {date} HMAC 校验失败"));
                break;
            }
            prev_hmac = stored_hmac.trim().to_string();
        }
    }

    Ok(report)
}

pub fn merkle_root(hashes: &[String]) -> String {
    if hashes.is_empty() {
        return GENESIS_HASH.to_string();
    }
    let mut level: Vec<[u8; 32]> = hashes
        .iter()
        .map(|h| {
            let decoded = hex::decode(h.trim()).unwrap_or_default();
            let mut out = [0u8; 32];
            if decoded.len() == 32 {
                out.copy_from_slice(&decoded);
            } else {
                let mut hasher = Sha256::new();
                hasher.update(h.as_bytes());
                out.copy_from_slice(&hasher.finalize());
            }
            out
        })
        .collect();
    while level.len() > 1 {
        let mut next = Vec::with_capacity(level.len().div_ceil(2));
        let mut i = 0;
        while i < level.len() {
            let left = level[i];
            let right = if i + 1 < level.len() {
                level[i + 1]
            } else {
                level[i]
            };
            let mut hasher = Sha256::new();
            hasher.update(left);
            hasher.update(right);
            let mut out = [0u8; 32];
            out.copy_from_slice(&hasher.finalize());
            next.push(out);
            i += 2;
        }
        level = next;
    }
    hex::encode(level[0])
}

pub fn anchor_hmac(key: &[u8], date: NaiveDate, root: &str, prev: &str) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("HMAC accepts keys of any length");
    mac.update(format!("{date}|{root}|{prev}").as_bytes());
    hex::encode(mac.finalize().into_bytes())
}

async fn day_hashes(pool: &PgPool, date: NaiveDate) -> Result<Vec<String>, sqlx::Error> {
    let start = Utc.from_utc_datetime(&date.and_hms_opt(0, 0, 0).expect("valid date"));
    let end = start + chrono::Duration::days(1);
    sqlx::query_scalar(
        "SELECT hash FROM audit_log WHERE occurred_at >= $1 AND occurred_at < $2 ORDER BY seq ASC",
    )
    .bind(start)
    .bind(end)
    .fetch_all(pool)
    .await
}

#[derive(Debug, Clone)]
pub struct AnchorRecord {
    pub anchor_date: NaiveDate,
    pub merkle_root: String,
    pub prev_anchor_hash: String,
    pub hmac: String,
    pub record_count: i64,
}

pub async fn create_anchor(
    pool: &PgPool,
    key: &[u8],
    date: NaiveDate,
) -> Result<AnchorRecord, String> {
    let hashes = day_hashes(pool, date).await.map_err(|e| e.to_string())?;
    if hashes.is_empty() {
        return Err(format!("{date} 没有审计记录，无法生成锚点"));
    }
    let root = merkle_root(&hashes);
    let prev: String = sqlx::query_scalar(
        "SELECT hmac FROM audit_anchor WHERE anchor_date < $1 ORDER BY anchor_date DESC LIMIT 1",
    )
    .bind(date)
    .fetch_optional(pool)
    .await
    .map_err(|e| e.to_string())?
    .unwrap_or_else(|| GENESIS_HASH.to_string());
    let hmac = anchor_hmac(key, date, &root, &prev);
    sqlx::query(
        r#"INSERT INTO audit_anchor (anchor_date, merkle_root, prev_anchor_hash, hmac, record_count)
           VALUES ($1,$2,$3,$4,$5)
           ON CONFLICT (anchor_date) DO NOTHING"#,
    )
    .bind(date)
    .bind(&root)
    .bind(&prev)
    .bind(&hmac)
    .bind(hashes.len() as i64)
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;
    // 已存在时返回库内原值，保证锚点不可变。
    let stored: (String, String, String, i64) = sqlx::query_as(
        "SELECT merkle_root, prev_anchor_hash, hmac, record_count FROM audit_anchor WHERE anchor_date = $1",
    )
    .bind(date)
    .fetch_one(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(AnchorRecord {
        anchor_date: date,
        merkle_root: stored.0,
        prev_anchor_hash: stored.1,
        hmac: stored.2,
        record_count: stored.3,
    })
}

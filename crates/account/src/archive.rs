//! 审计归档：月分区 → NDJSON + manifest（哈希/行数）→ 对象存储（Object Lock）→ 下线分区；
//! 以及每日 Merkle 锚点的对象存储同步与可调度任务。

use std::sync::Arc;

use chrono::{DateTime, Datelike, Duration, NaiveDate, SecondsFormat, TimeZone, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::{PgPool, Postgres, Transaction};

use crate::audit::{self, AnchorRecord};
use crate::models::AuditRow;
use crate::object_store::{sha256_hex, LockSpec, ObjectStore, StoreError};

pub const ARCHIVE_FORMAT: &str = "speedteam.audit.archive.v1";
pub const ANCHOR_FORMAT: &str = "speedteam.audit.anchor.v1";

const AUDIT_COLUMNS: &str = "id, seq, occurred_at, actor_id, actor_email, actor_name, action, \
     target_type, target_id, target_label, result, ip, user_agent, reason, detail, prev_hash, hash";

#[derive(Debug, thiserror::Error)]
pub enum ArchiveError {
    #[error(transparent)]
    Db(#[from] sqlx::Error),
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error("{0}")]
    Other(String),
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct ArchiveRecord {
    pub month: NaiveDate,
    pub partition_name: String,
    pub first_seq: i64,
    pub last_seq: i64,
    pub row_count: i64,
    pub first_prev_hash: String,
    pub last_hash: String,
    pub data_key: String,
    pub data_sha256: String,
    pub data_bytes: i64,
    pub manifest_key: String,
    pub manifest_sha256: String,
    pub retention_until: DateTime<Utc>,
    pub status: String,
    pub archived_at: DateTime<Utc>,
    pub dropped_at: Option<DateTime<Utc>>,
    pub error: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ManifestObject {
    pub key: String,
    pub sha256: String,
    pub bytes: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArchiveManifest {
    pub format: String,
    pub month: String,
    pub partition: String,
    pub first_seq: i64,
    pub last_seq: i64,
    pub rows: i64,
    pub first_prev_hash: String,
    pub last_hash: String,
    pub data: ManifestObject,
    pub retention_until: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ArchiveOutcome {
    pub month: NaiveDate,
    pub partition: String,
    pub rows: i64,
    pub data_key: String,
    pub data_sha256: String,
    pub manifest_key: String,
    pub retention_until: DateTime<Utc>,
    pub dropped: bool,
    pub skipped: bool,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct PruneOutcome {
    pub month: NaiveDate,
    pub partition: String,
    pub rows: i64,
    pub dropped: bool,
    pub skipped: bool,
    pub message: String,
}

pub fn month_start(date: NaiveDate) -> NaiveDate {
    NaiveDate::from_ymd_opt(date.year(), date.month(), 1).expect("valid month")
}

pub fn next_month(month: NaiveDate) -> NaiveDate {
    if month.month() == 12 {
        NaiveDate::from_ymd_opt(month.year() + 1, 1, 1).expect("valid month")
    } else {
        NaiveDate::from_ymd_opt(month.year(), month.month() + 1, 1).expect("valid month")
    }
}

pub fn partition_name(month: NaiveDate) -> String {
    format!("audit_log_{}", month.format("%Y%m"))
}

pub fn parse_partition_month(name: &str) -> Option<NaiveDate> {
    let raw = name.strip_prefix("audit_log_")?;
    if raw.len() != 6 || !raw.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let year = raw[..4].parse::<i32>().ok()?;
    let month = raw[4..].parse::<u32>().ok()?;
    NaiveDate::from_ymd_opt(year, month, 1)
}

/// 在线保留截止日：早于该日的整月分区才可以归档/下线。
pub fn cutoff_date(now: DateTime<Utc>, retention_days: i64) -> NaiveDate {
    (now - Duration::days(retention_days)).date_naive()
}

pub fn month_eligible(month: NaiveDate, cutoff: NaiveDate) -> bool {
    next_month(month) <= cutoff
}

pub fn data_key(month: NaiveDate) -> String {
    format!(
        "audit/archive/{}/audit-{}.ndjson",
        month.format("%Y-%m"),
        month.format("%Y-%m")
    )
}

pub fn manifest_key(month: NaiveDate) -> String {
    format!("audit/archive/{}/manifest.json", month.format("%Y-%m"))
}

pub fn anchor_key(date: NaiveDate) -> String {
    format!("audit/anchors/{}.json", date.format("%Y-%m-%d"))
}

fn lock_spec(retain_until: DateTime<Utc>, mode: crate::object_store::LockMode) -> LockSpec {
    LockSpec { mode, retain_until }
}

async fn partition_exists(pool: &PgPool, name: &str) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        r#"SELECT EXISTS (
             SELECT 1 FROM pg_inherits i
             JOIN pg_class c ON c.oid = i.inhrelid
             JOIN pg_class p ON p.oid = i.inhparent
             WHERE p.relname = 'audit_log' AND c.relname = $1
           )"#,
    )
    .bind(name)
    .fetch_one(pool)
    .await
}

pub async fn list_partitions(pool: &PgPool) -> Result<Vec<(NaiveDate, String)>, sqlx::Error> {
    let names: Vec<String> = sqlx::query_scalar(
        r#"SELECT c.relname FROM pg_inherits i
           JOIN pg_class c ON c.oid = i.inhrelid
           JOIN pg_class p ON p.oid = i.inhparent
           WHERE p.relname = 'audit_log'"#,
    )
    .fetch_all(pool)
    .await?;
    let mut months = names
        .into_iter()
        .filter_map(|name| parse_partition_month(&name).map(|month| (month, name)))
        .collect::<Vec<_>>();
    months.sort_by_key(|(month, _)| *month);
    Ok(months)
}

async fn partition_row_count(pool: &PgPool, partition: &str) -> Result<i64, sqlx::Error> {
    let sql = format!("SELECT count(*) FROM {partition}");
    sqlx::query_scalar(&sql).fetch_one(pool).await
}

async fn partition_rows(pool: &PgPool, partition: &str) -> Result<Vec<AuditRow>, sqlx::Error> {
    let sql = format!("SELECT {AUDIT_COLUMNS} FROM {partition} ORDER BY seq ASC");
    sqlx::query_as::<_, AuditRow>(&sql).fetch_all(pool).await
}

fn write_ndjson(rows: &[AuditRow]) -> Result<(tempfile::NamedTempFile, String, u64), ArchiveError> {
    use std::io::Write;
    let mut file = tempfile::Builder::new()
        .prefix("audit-archive-")
        .suffix(".ndjson")
        .tempfile()
        .map_err(|err| ArchiveError::Other(format!("创建归档临时文件失败: {err}")))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = file
            .as_file()
            .set_permissions(std::fs::Permissions::from_mode(0o600));
    }
    let mut hasher = Sha256::new();
    for row in rows {
        let line = serde_json::to_vec(row)
            .map_err(|err| ArchiveError::Other(format!("NDJSON 序列化失败: {err}")))?;
        hasher.update(&line);
        hasher.update(b"\n");
        file.write_all(&line)
            .and_then(|_| file.write_all(b"\n"))
            .map_err(|err| ArchiveError::Other(format!("写入归档文件失败: {err}")))?;
    }
    file.flush()
        .map_err(|err| ArchiveError::Other(format!("刷新归档文件失败: {err}")))?;
    let bytes = file
        .as_file()
        .metadata()
        .map_err(|err| ArchiveError::Other(format!("读取归档文件大小失败: {err}")))?
        .len();
    Ok((file, hex::encode(hasher.finalize()), bytes))
}

/// 幂等写入对象：内容一致则跳过；内容不同且已锁定则拒绝。
async fn put_if_absent_or_same(
    store: &dyn ObjectStore,
    key: &str,
    sha256: &str,
    bytes: u64,
    upload: impl std::future::Future<Output = Result<(), StoreError>>,
) -> Result<bool, ArchiveError> {
    match store.head(key).await {
        Ok(existing) => {
            if existing.sha256 == sha256 && existing.bytes == bytes {
                return Ok(false);
            }
            if existing
                .retention_until
                .map(|until| until > Utc::now())
                .unwrap_or(false)
            {
                return Err(ArchiveError::Store(StoreError::Conflict(format!(
                    "{key} 已存在且被 Object Lock 保护，内容不一致"
                ))));
            }
        }
        Err(StoreError::NotFound(_)) => {}
        Err(err) => return Err(ArchiveError::Store(err)),
    }
    upload.await.map_err(ArchiveError::Store)?;
    Ok(true)
}

#[allow(clippy::too_many_arguments)]
pub async fn archive_month(
    pool: &PgPool,
    store: &dyn ObjectStore,
    settings: &crate::config::ArchiveSettings,
    month: NaiveDate,
    force: bool,
    drop_partition: bool,
    now: DateTime<Utc>,
) -> Result<ArchiveOutcome, ArchiveError> {
    let month = month_start(month);
    let partition = partition_name(month);

    if next_month(month) > now.date_naive() {
        return Err(ArchiveError::Other(format!(
            "{} 是当前或未来月分区，禁止归档/下线",
            month.format("%Y-%m")
        )));
    }

    if let Some(existing) = load_archive(pool, month).await? {
        if existing.status == "archived" || existing.status == "dropped" {
            return Ok(ArchiveOutcome {
                month,
                partition: existing.partition_name.clone(),
                rows: existing.row_count,
                data_key: existing.data_key.clone(),
                data_sha256: existing.data_sha256.clone(),
                manifest_key: existing.manifest_key.clone(),
                retention_until: existing.retention_until,
                dropped: existing.status == "dropped",
                skipped: true,
                message: format!("{} 已归档（幂等跳过）", month.format("%Y-%m")),
            });
        }
    }

    if !partition_exists(pool, &partition).await? {
        return Err(ArchiveError::Other(format!(
            "分区 {partition} 不存在（可能尚未创建或已下线）"
        )));
    }
    let cutoff = cutoff_date(now, settings.retention_days);
    if !force && !month_eligible(month, cutoff) {
        return Err(ArchiveError::Other(format!(
            "{} 尚未满足在线保留 {} 天（截止日 {cutoff}），如需强制请加 --force",
            month.format("%Y-%m"),
            settings.retention_days
        )));
    }

    let rows = partition_rows(pool, &partition).await?;
    if rows.is_empty() {
        return Ok(ArchiveOutcome {
            month,
            partition,
            rows: 0,
            data_key: String::new(),
            data_sha256: String::new(),
            manifest_key: String::new(),
            retention_until: now,
            dropped: false,
            skipped: true,
            message: "分区为空，跳过归档（可由 prune 直接下线）".into(),
        });
    }

    let (file, data_sha256, data_bytes) = write_ndjson(&rows)?;
    let data_path = file.path().to_path_buf();
    let first_seq = rows.first().map(|r| r.seq).unwrap_or(0);
    let last_seq = rows.last().map(|r| r.seq).unwrap_or(0);
    let first_prev_hash = rows
        .first()
        .map(|r| r.prev_hash.trim().to_string())
        .unwrap_or_default();
    let last_hash = rows
        .last()
        .map(|r| r.hash.trim().to_string())
        .unwrap_or_default();
    let retention_until = now + Duration::days(settings.total_retention_days);
    let lock = lock_spec(retention_until, settings.lock_mode);
    let data_key = data_key(month);
    let manifest_key = manifest_key(month);

    store.ensure_bucket().await?;
    put_if_absent_or_same(store, &data_key, &data_sha256, data_bytes, async {
        store
            .put_file(
                &data_key,
                &data_path,
                &data_sha256,
                "application/x-ndjson",
                &lock,
            )
            .await
            .map(|_| ())
    })
    .await?;

    let manifest = ArchiveManifest {
        format: ARCHIVE_FORMAT.to_string(),
        month: month.format("%Y-%m").to_string(),
        partition: partition.clone(),
        first_seq,
        last_seq,
        rows: rows.len() as i64,
        first_prev_hash: first_prev_hash.clone(),
        last_hash: last_hash.clone(),
        data: ManifestObject {
            key: data_key.clone(),
            sha256: data_sha256.clone(),
            bytes: data_bytes as i64,
        },
        retention_until: retention_until.to_rfc3339_opts(SecondsFormat::Secs, true),
        created_at: now.to_rfc3339_opts(SecondsFormat::Secs, true),
    };
    let manifest_bytes = serde_json::to_vec_pretty(&manifest)
        .map_err(|err| ArchiveError::Other(format!("manifest 序列化失败: {err}")))?;
    let manifest_sha = sha256_hex(&manifest_bytes);
    put_if_absent_or_same(
        store,
        &manifest_key,
        &manifest_sha,
        manifest_bytes.len() as u64,
        async {
            store
                .put_bytes(
                    &manifest_key,
                    manifest_bytes.clone(),
                    "application/json",
                    &lock,
                )
                .await
                .map(|_| ())
        },
    )
    .await?;

    // 上传后校验：大小与哈希必须与本地一致。
    let head = store.head(&data_key).await?;
    if head.bytes != data_bytes || head.sha256 != data_sha256 {
        return Err(ArchiveError::Other(format!(
            "归档对象校验失败：本地 {data_bytes}B/{data_sha256}，远端 {}B/{}",
            head.bytes, head.sha256
        )));
    }
    let head = store.head(&manifest_key).await?;
    if head.bytes != manifest_bytes.len() as u64 || head.sha256 != manifest_sha {
        return Err(ArchiveError::Other("manifest 对象校验失败".into()));
    }

    sqlx::query(
        r#"INSERT INTO audit_archive (
             month, partition_name, first_seq, last_seq, row_count, first_prev_hash, last_hash,
             data_key, data_sha256, data_bytes, manifest_key, manifest_sha256, retention_until,
             status, archived_at, error
           ) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,'archived',$14,'')
           ON CONFLICT (month) DO UPDATE SET
             partition_name = EXCLUDED.partition_name,
             first_seq = EXCLUDED.first_seq,
             last_seq = EXCLUDED.last_seq,
             row_count = EXCLUDED.row_count,
             first_prev_hash = EXCLUDED.first_prev_hash,
             last_hash = EXCLUDED.last_hash,
             data_key = EXCLUDED.data_key,
             data_sha256 = EXCLUDED.data_sha256,
             data_bytes = EXCLUDED.data_bytes,
             manifest_key = EXCLUDED.manifest_key,
             manifest_sha256 = EXCLUDED.manifest_sha256,
             retention_until = EXCLUDED.retention_until,
             status = 'archived',
             archived_at = EXCLUDED.archived_at,
             error = ''
           WHERE audit_archive.status <> 'dropped'"#,
    )
    .bind(month)
    .bind(&partition)
    .bind(first_seq)
    .bind(last_seq)
    .bind(rows.len() as i64)
    .bind(&first_prev_hash)
    .bind(&last_hash)
    .bind(&data_key)
    .bind(&data_sha256)
    .bind(data_bytes as i64)
    .bind(&manifest_key)
    .bind(&manifest_sha)
    .bind(retention_until)
    .bind(now)
    .execute(pool)
    .await?;

    let mut outcome = ArchiveOutcome {
        month,
        partition,
        rows: rows.len() as i64,
        data_key,
        data_sha256,
        manifest_key,
        retention_until,
        dropped: false,
        skipped: false,
        message: format!("{} 已归档 {} 行", month.format("%Y-%m"), rows.len()),
    };

    if drop_partition {
        let prune = prune_month(pool, month, cutoff, force, false, now).await?;
        outcome.dropped = prune.dropped;
        outcome.message = format!("{}；{}", outcome.message, prune.message);
    }
    Ok(outcome)
}

pub async fn load_archive(
    pool: &PgPool,
    month: NaiveDate,
) -> Result<Option<ArchiveRecord>, sqlx::Error> {
    sqlx::query_as::<_, ArchiveRecord>("SELECT * FROM audit_archive WHERE month = $1")
        .bind(month)
        .fetch_optional(pool)
        .await
}

pub async fn list_archives(pool: &PgPool) -> Result<Vec<ArchiveRecord>, sqlx::Error> {
    sqlx::query_as::<_, ArchiveRecord>(
        "SELECT * FROM audit_archive WHERE status IN ('archived','dropped') ORDER BY first_seq ASC",
    )
    .fetch_all(pool)
    .await
}

fn validate_partition_name(partition: &str) -> Result<(), ArchiveError> {
    if parse_partition_month(partition).is_some() {
        Ok(())
    } else {
        Err(ArchiveError::Other(format!(
            "非法分区名 {partition}，拒绝执行 DDL"
        )))
    }
}

async fn detach_and_drop(
    tx: &mut Transaction<'_, Postgres>,
    partition: &str,
) -> Result<(), ArchiveError> {
    validate_partition_name(partition)?;
    sqlx::query(&format!(
        "ALTER TABLE audit_log DETACH PARTITION {partition}"
    ))
    .execute(&mut **tx)
    .await?;
    sqlx::query(&format!("DROP TABLE {partition}"))
        .execute(&mut **tx)
        .await?;
    Ok(())
}

/// 下线单个满足条件的月分区：必须有已归档台账且行数/最大 seq 与归档时一致。
pub async fn prune_month(
    pool: &PgPool,
    month: NaiveDate,
    cutoff: NaiveDate,
    force: bool,
    dry_run: bool,
    now: DateTime<Utc>,
) -> Result<PruneOutcome, ArchiveError> {
    let month = month_start(month);
    let partition = partition_name(month);
    if next_month(month) > now.date_naive() {
        return Ok(PruneOutcome {
            month,
            partition,
            rows: 0,
            dropped: false,
            skipped: true,
            message: "当前或未来月分区禁止下线".into(),
        });
    }
    if !force && !month_eligible(month, cutoff) {
        return Ok(PruneOutcome {
            month,
            partition,
            rows: 0,
            dropped: false,
            skipped: true,
            message: format!(
                "{} 尚未满在线保留期（截止 {cutoff}）",
                month.format("%Y-%m")
            ),
        });
    }
    if !partition_exists(pool, &partition).await? {
        return Ok(PruneOutcome {
            month,
            partition,
            rows: 0,
            dropped: false,
            skipped: true,
            message: "分区已不存在（幂等跳过）".into(),
        });
    }
    let rows = partition_row_count(pool, &partition).await?;
    if rows == 0 {
        if dry_run {
            return Ok(PruneOutcome {
                month,
                partition,
                rows: 0,
                dropped: false,
                skipped: false,
                message: "空分区，将直接下线（dry-run）".into(),
            });
        }
        let mut tx = pool.begin().await?;
        detach_and_drop(&mut tx, &partition).await?;
        tx.commit().await?;
        return Ok(PruneOutcome {
            month,
            partition,
            rows: 0,
            dropped: true,
            skipped: false,
            message: "空分区已下线".into(),
        });
    }

    let Some(record) = load_archive(pool, month).await? else {
        return Ok(PruneOutcome {
            month,
            partition,
            rows,
            dropped: false,
            skipped: true,
            message: "未归档，拒绝下线".into(),
        });
    };
    if record.status != "archived" {
        return Ok(PruneOutcome {
            month,
            partition,
            rows,
            dropped: false,
            skipped: true,
            message: format!("归档状态为 {}，拒绝下线", record.status),
        });
    }
    let last_seq: i64 = sqlx::query_scalar(&format!("SELECT max(seq) FROM {partition}"))
        .fetch_one(pool)
        .await?;
    if record.row_count != rows || record.last_seq != last_seq {
        return Ok(PruneOutcome {
            month,
            partition,
            rows,
            dropped: false,
            skipped: true,
            message: format!(
                "分区在归档后发生变化（行数 {}→{}，末 seq {}→{}），拒绝下线；请重新归档",
                record.row_count, rows, record.last_seq, last_seq
            ),
        });
    }
    if dry_run {
        return Ok(PruneOutcome {
            month,
            partition,
            rows,
            dropped: false,
            skipped: false,
            message: "已归档校验通过，将下线（dry-run）".into(),
        });
    }
    let mut tx = pool.begin().await?;
    detach_and_drop(&mut tx, &partition).await?;
    sqlx::query("UPDATE audit_archive SET status = 'dropped', dropped_at = $2 WHERE month = $1")
        .bind(month)
        .bind(now)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(PruneOutcome {
        month,
        partition,
        rows,
        dropped: true,
        skipped: false,
        message: "已下线并删档".into(),
    })
}

/// 扫描并下线所有满足条件的已归档月分区。
pub async fn prune_expired(
    pool: &PgPool,
    before: NaiveDate,
    force: bool,
    dry_run: bool,
    now: DateTime<Utc>,
) -> Result<Vec<PruneOutcome>, ArchiveError> {
    let mut outcomes = Vec::new();
    for (month, _) in list_partitions(pool).await? {
        if next_month(month) > before {
            continue;
        }
        outcomes.push(prune_month(pool, month, before, force, dry_run, now).await?);
    }
    Ok(outcomes)
}

// ---------------- 每日锚点：对象存储同步 + 调度 ----------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnchorObject {
    pub format: String,
    pub anchor_date: String,
    pub merkle_root: String,
    pub prev_anchor_hash: String,
    pub hmac: String,
    pub record_count: i64,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct AnchorJobOutcome {
    pub date: NaiveDate,
    pub skipped: bool,
    pub records: i64,
    pub merkle_root: String,
    pub object_key: Option<String>,
    pub uploaded: bool,
    pub message: String,
}

/// 生成锚点并上传对象存储。幂等：锚点表 ON CONFLICT、对象内容一致则跳过。
pub async fn run_anchor_job(
    pool: &PgPool,
    hmac_key: &[u8],
    store: Option<&dyn ObjectStore>,
    date: NaiveDate,
    retention_days: i64,
    lock_mode: crate::object_store::LockMode,
    now: DateTime<Utc>,
) -> Result<AnchorJobOutcome, ArchiveError> {
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit_log WHERE occurred_at >= $1 AND occurred_at < $2",
    )
    .bind(utc_day_start(date))
    .bind(utc_day_start(date + Duration::days(1)))
    .fetch_one(pool)
    .await?;
    if count == 0 {
        return Ok(AnchorJobOutcome {
            date,
            skipped: true,
            records: 0,
            merkle_root: String::new(),
            object_key: None,
            uploaded: false,
            message: "当日无审计记录，跳过（下次调度重试）".into(),
        });
    }
    let record: AnchorRecord = audit::create_anchor(pool, hmac_key, date)
        .await
        .map_err(ArchiveError::Other)?;

    let key = anchor_key(date);
    let mut uploaded = false;
    if let Some(store) = store {
        let object = AnchorObject {
            format: ANCHOR_FORMAT.to_string(),
            anchor_date: date.format("%Y-%m-%d").to_string(),
            merkle_root: record.merkle_root.clone(),
            prev_anchor_hash: record.prev_anchor_hash.clone(),
            hmac: record.hmac.clone(),
            record_count: record.record_count,
            created_at: now.to_rfc3339_opts(SecondsFormat::Secs, true),
        };
        let bytes = serde_json::to_vec_pretty(&object)
            .map_err(|err| ArchiveError::Other(format!("锚点序列化失败: {err}")))?;
        let sha = sha256_hex(&bytes);
        let retain_until = now + Duration::days(retention_days);
        let lock = lock_spec(retain_until, lock_mode);
        uploaded = put_if_absent_or_same(store, &key, &sha, bytes.len() as u64, async {
            store
                .put_bytes(&key, bytes.clone(), "application/json", &lock)
                .await
                .map(|_| ())
        })
        .await?;
        let head = store.head(&key).await?;
        if head.sha256 != sha {
            return Err(ArchiveError::Other("锚点对象校验失败".into()));
        }
    }

    Ok(AnchorJobOutcome {
        date,
        skipped: false,
        records: record.record_count,
        merkle_root: record.merkle_root,
        object_key: store.map(|_| key),
        uploaded,
        message: "锚点已就绪".into(),
    })
}

fn utc_day_start(date: NaiveDate) -> DateTime<Utc> {
    Utc.from_utc_datetime(&date.and_hms_opt(0, 0, 0).expect("valid date"))
}

/// 进程内每日调度：启动即尝试（补齐昨天），之后每小时重试；失败只记录日志并等待下一轮。
pub fn spawn_daily_anchor(
    pool: PgPool,
    hmac_key: Vec<u8>,
    store: Option<Arc<dyn ObjectStore>>,
    retention_days: i64,
    lock_mode: crate::object_store::LockMode,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(std::time::Duration::from_secs(3600));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            let now = Utc::now();
            let date = now.date_naive() - Duration::days(1);
            let store_ref = store.as_deref();
            match run_anchor_job(
                &pool,
                &hmac_key,
                store_ref,
                date,
                retention_days,
                lock_mode,
                now,
            )
            .await
            {
                Ok(outcome) if outcome.skipped => {
                    tracing::debug!(date = %date, "锚点任务跳过：{}", outcome.message);
                }
                Ok(outcome) => {
                    tracing::info!(
                        date = %date,
                        records = outcome.records,
                        object = ?outcome.object_key,
                        uploaded = outcome.uploaded,
                        "每日审计锚点完成"
                    );
                }
                Err(err) => {
                    tracing::error!(date = %date, error = %err, "每日审计锚点失败，将在下一轮重试");
                }
            }
            ticker.tick().await;
        }
    })
}

/// 归档深度校验用：读取一个归档对象并解析为审计行。
pub async fn read_archive_rows(
    store: &dyn ObjectStore,
    record: &ArchiveRecord,
) -> Result<Vec<AuditRow>, ArchiveError> {
    let bytes = store.get(&record.data_key).await?;
    if sha256_hex(&bytes) != record.data_sha256.trim() {
        return Err(ArchiveError::Other(format!(
            "归档对象 {} 哈希与台账不一致",
            record.data_key
        )));
    }
    let mut rows = Vec::new();
    for (index, line) in bytes.split(|b| *b == b'\n').enumerate() {
        if line.is_empty() {
            continue;
        }
        let row: AuditRow = serde_json::from_slice(line).map_err(|err| {
            ArchiveError::Other(format!(
                "归档 {} 第 {} 行解析失败: {err}",
                record.data_key,
                index + 1
            ))
        })?;
        rows.push(row);
    }
    if rows.len() as i64 != record.row_count {
        return Err(ArchiveError::Other(format!(
            "归档 {} 行数不一致：台账 {}，文件 {}",
            record.data_key,
            record.row_count,
            rows.len()
        )));
    }
    Ok(rows)
}

/// 校验归档文件的逐条哈希链（深度模式）。
pub fn verify_archive_chain(record: &ArchiveRecord, rows: &[AuditRow]) -> Result<(), String> {
    let mut expected_seq = record.first_seq;
    let mut expected_prev: Option<&str> = None;
    for row in rows {
        if row.seq != expected_seq {
            return Err(format!(
                "归档 {} seq 不连续：期望 {}，实际 {}",
                record.month, expected_seq, row.seq
            ));
        }
        if let Some(prev) = expected_prev {
            if row.prev_hash.trim() != prev {
                return Err(format!(
                    "归档 {} seq={} prev_hash 不一致",
                    record.month, row.seq
                ));
            }
        }
        let canonical = audit::canonical_payload(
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
        let computed = audit::chain_hash(row.prev_hash.trim(), &canonical);
        if computed != row.hash.trim() {
            return Err(format!(
                "归档 {} seq={} hash 校验失败",
                record.month, row.seq
            ));
        }
        expected_prev = Some(row.hash.trim());
        expected_seq += 1;
    }
    let first = rows.first().ok_or_else(|| "归档为空".to_string())?;
    let last = rows.last().ok_or_else(|| "归档为空".to_string())?;
    if first.prev_hash.trim() != record.first_prev_hash.trim() {
        return Err(format!("归档 {} 首条 prev_hash 与台账不一致", record.month));
    }
    if last.hash.trim() != record.last_hash.trim() {
        return Err(format!("归档 {} 末条 hash 与台账不一致", record.month));
    }
    Ok(())
}

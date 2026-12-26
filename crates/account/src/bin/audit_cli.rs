//! 审计运维 CLI：verify / anchor / archive / prune / storage-init。
//!
//! 归档与删档必须使用维护连接（MAINT_DATABASE_URL），应用数据库角色对审计表只有 INSERT/SELECT。

use std::time::Duration;

use chrono::{NaiveDate, Utc};
use speedteam_account::archive;
use speedteam_account::audit::{self, VerifyOptions};
use speedteam_account::config::load_archive_settings;
use speedteam_account::object_store::build_store;
use sqlx::postgres::PgPoolOptions;

const DEV_HMAC_KEY: &str = "dev-only-audit-hmac-key-change-me";

#[tokio::main]
async fn main() {
    let code = match run().await {
        Ok(code) => code,
        Err(err) => {
            eprintln!("audit-cli: {err}");
            2
        }
    };
    std::process::exit(code);
}

async fn run() -> Result<i32, Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(command) = args.first().map(String::as_str) else {
        print_usage();
        return Ok(2);
    };

    let database_url =
        std::env::var("MAINT_DATABASE_URL").or_else(|_| std::env::var("DATABASE_URL"))?;
    let maintenance_db = std::env::var("MAINT_DATABASE_URL").is_ok();
    let key = std::env::var("AUDIT_HMAC_KEY").unwrap_or_else(|_| DEV_HMAC_KEY.to_string());
    let settings = load_archive_settings(|k| std::env::var(k).ok())?;
    let store = build_store(&settings)?;
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .acquire_timeout(Duration::from_secs(5))
        .connect(&database_url)
        .await?;

    let json_out = args.iter().any(|v| v == "--json");
    match command {
        "verify" => {
            let from = arg_value(&args, "--from-seq").and_then(|v| v.parse::<i64>().ok());
            let to = arg_value(&args, "--to-seq").and_then(|v| v.parse::<i64>().ok());
            let deep = args.iter().any(|v| v == "--deep");
            if deep && store.is_none() {
                eprintln!("提示：未配置 ARCHIVE_STORE，--deep 无法下载归档对象");
            }
            let report = audit::verify_with(
                &pool,
                key.as_bytes(),
                VerifyOptions {
                    from_seq: from,
                    to_seq: to,
                    store: store.as_deref(),
                    deep,
                },
            )
            .await?;
            if json_out {
                println!(
                    "{}",
                    serde_json::json!({
                        "ok": report.ok,
                        "checked": report.checked,
                        "first_seq": report.first_seq,
                        "last_seq": report.last_seq,
                        "first_broken_seq": report.first_broken_seq,
                        "error": report.error,
                        "anchors_checked": report.anchors_checked,
                        "anchor_error": report.anchor_error,
                        "archives_checked": report.archives_checked,
                        "archive_error": report.archive_error,
                        "store": store.as_ref().map(|s| s.describe()),
                    })
                );
            } else {
                println!("{}", report.summary());
            }
            Ok(if report.ok { 0 } else { 1 })
        }
        "anchor" => {
            let date = match arg_value(&args, "--date") {
                Some(raw) => NaiveDate::parse_from_str(&raw, "%Y-%m-%d")?,
                None => Utc::now().date_naive() - chrono::Duration::days(1),
            };
            match archive::run_anchor_job(
                &pool,
                key.as_bytes(),
                store.as_deref(),
                date,
                settings.total_retention_days,
                settings.lock_mode,
                Utc::now(),
            )
            .await
            {
                Ok(outcome) => {
                    if json_out {
                        println!("{}", serde_json::to_string(&outcome)?);
                    } else {
                        println!(
                            "锚点 {}：{}（{} 条，object={:?}, uploaded={}）",
                            outcome.date,
                            outcome.message,
                            outcome.records,
                            outcome.object_key,
                            outcome.uploaded
                        );
                    }
                    Ok(0)
                }
                Err(err) => {
                    eprintln!("anchor 失败: {err}");
                    Ok(1)
                }
            }
        }
        "storage-init" => {
            let Some(store) = store else {
                eprintln!("未配置 ARCHIVE_STORE，无法初始化对象存储");
                return Ok(2);
            };
            store.ensure_bucket().await?;
            println!(
                "对象存储就绪：{}（Object Lock 桶需在创建时开启）",
                store.describe()
            );
            Ok(0)
        }
        "archive" => {
            let Some(store) = store.as_deref() else {
                eprintln!("归档需要配置 ARCHIVE_STORE=file|s3");
                return Ok(2);
            };
            if !maintenance_db {
                eprintln!("提示：未设置 MAINT_DATABASE_URL，正在使用 DATABASE_URL（生产应使用独立维护角色）");
            }
            let force = args.iter().any(|v| v == "--force");
            let drop_partition = args.iter().any(|v| v == "--drop");
            let now = Utc::now();
            let cutoff = archive::cutoff_date(now, settings.retention_days);
            let months = if args.iter().any(|v| v == "--all-eligible") {
                archive::list_partitions(&pool)
                    .await?
                    .into_iter()
                    .filter(|(month, _)| archive::month_eligible(*month, cutoff))
                    .map(|(month, _)| month)
                    .collect::<Vec<_>>()
            } else if let Some(raw) = arg_value(&args, "--month") {
                vec![parse_month(&raw)?]
            } else {
                eprintln!("用法: audit-cli archive --month YYYY-MM [--drop] [--force] | --all-eligible [--drop]");
                return Ok(2);
            };
            if months.is_empty() {
                println!("没有满足在线保留期（{cutoff} 之前）的月分区");
                return Ok(0);
            }
            let mut failed = false;
            for month in months {
                match archive::archive_month(
                    &pool,
                    store,
                    &settings,
                    month,
                    force,
                    drop_partition,
                    now,
                )
                .await
                {
                    Ok(outcome) => {
                        if json_out {
                            println!("{}", serde_json::to_string(&outcome)?);
                        } else {
                            println!(
                                "{}{}",
                                outcome.message,
                                if outcome.skipped { "（跳过）" } else { "" }
                            );
                            if !outcome.skipped {
                                println!(
                                    "  data={} sha256={} manifest={} retention_until={}",
                                    outcome.data_key,
                                    outcome.data_sha256,
                                    outcome.manifest_key,
                                    outcome.retention_until
                                );
                            }
                        }
                    }
                    Err(err) => {
                        failed = true;
                        eprintln!("归档 {} 失败: {err}", month.format("%Y-%m"));
                    }
                }
            }
            Ok(if failed { 1 } else { 0 })
        }
        "prune" => {
            if !maintenance_db {
                eprintln!("提示：未设置 MAINT_DATABASE_URL，正在使用 DATABASE_URL（生产应使用独立维护角色）");
            }
            let dry_run = args.iter().any(|v| v == "--dry-run");
            let force = args.iter().any(|v| v == "--force");
            let now = Utc::now();
            let before = match arg_value(&args, "--before") {
                Some(raw) => NaiveDate::parse_from_str(&raw, "%Y-%m-%d")?,
                None => archive::cutoff_date(now, settings.retention_days),
            };
            let outcomes = archive::prune_expired(&pool, before, force, dry_run, now).await?;
            if outcomes.is_empty() {
                println!("没有可下线的月分区（截止 {before}）");
                return Ok(0);
            }
            for outcome in outcomes {
                if json_out {
                    println!("{}", serde_json::to_string(&outcome)?);
                } else {
                    println!(
                        "{} {}（{} 行）：{}",
                        outcome.month.format("%Y-%m"),
                        outcome.partition,
                        outcome.rows,
                        outcome.message
                    );
                }
            }
            Ok(0)
        }
        other => {
            eprintln!("未知命令: {other}");
            print_usage();
            Ok(2)
        }
    }
}

fn print_usage() {
    println!("用法:");
    println!("  audit-cli verify [--from-seq N] [--to-seq N] [--deep] [--json]");
    println!("  audit-cli anchor [--date YYYY-MM-DD] [--json]");
    println!("  audit-cli archive --month YYYY-MM [--drop] [--force] [--json]");
    println!("  audit-cli archive --all-eligible [--drop] [--json]");
    println!("  audit-cli prune [--before YYYY-MM-DD] [--dry-run] [--force] [--json]");
    println!("  audit-cli storage-init");
}

fn parse_month(raw: &str) -> Result<NaiveDate, Box<dyn std::error::Error>> {
    let value = NaiveDate::parse_from_str(&format!("{raw}-01"), "%Y-%m-%d")?;
    Ok(value)
}

fn arg_value(args: &[String], flag: &str) -> Option<String> {
    args.iter()
        .position(|v| v == flag)
        .and_then(|idx| args.get(idx + 1))
        .cloned()
}

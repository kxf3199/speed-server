//! 审计校验 CLI：verify 校验哈希链与锚点；anchor 生成每日 Merkle 根 + HMAC。

use std::time::Duration;

use chrono::NaiveDate;
use speedteam_account::audit;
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
        println!("用法: audit-cli verify [--from-seq N] [--to-seq N] [--json]");
        println!("      audit-cli anchor [--date YYYY-MM-DD] [--json]");
        return Ok(2);
    };

    let database_url = std::env::var("DATABASE_URL")?;
    let key = std::env::var("AUDIT_HMAC_KEY").unwrap_or_else(|_| DEV_HMAC_KEY.to_string());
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
            let report = audit::verify(&pool, key.as_bytes(), from, to).await?;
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
                None => chrono::Utc::now().date_naive() - chrono::Duration::days(1),
            };
            match audit::create_anchor(&pool, key.as_bytes(), date).await {
                Ok(record) => {
                    if json_out {
                        println!(
                            "{}",
                            serde_json::json!({
                                "anchor_date": record.anchor_date,
                                "merkle_root": record.merkle_root,
                                "prev_anchor_hash": record.prev_anchor_hash,
                                "hmac": record.hmac,
                                "record_count": record.record_count,
                            })
                        );
                    } else {
                        println!(
                            "锚点已生成: {} root={} records={}",
                            record.anchor_date, record.merkle_root, record.record_count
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
        other => {
            eprintln!("未知命令: {other}");
            Ok(2)
        }
    }
}

fn arg_value(args: &[String], flag: &str) -> Option<String> {
    args.iter()
        .position(|v| v == flag)
        .and_then(|idx| args.get(idx + 1))
        .cloned()
}

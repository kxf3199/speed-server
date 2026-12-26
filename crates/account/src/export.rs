//! 导出：按筛选同步生成临时文件（0600、完成即删）后流式回传 CSV。

use std::io::{Seek, Write};
use std::time::Duration;

use axum::body::Body;
use axum::http::header::{CONTENT_DISPOSITION, CONTENT_TYPE};
use axum::http::HeaderValue;
use axum::response::Response;
use chrono::{FixedOffset, Utc};
use serde_json::json;
use tokio_util::io::ReaderStream;

use crate::audit::{self, NewAudit};
use crate::error::{AppError, AppResult};
use crate::models::User;
use crate::routes::admin::ListFilters;
use crate::AppState;

pub const MAX_EXPORT_ROWS: i64 = 50_000;
pub const EXPORT_TIMEOUT_SECS: u64 = 30;

const ALLOWED_FIELDS: &[&str] = &[
    "id",
    "email",
    "name",
    "status",
    "role",
    "created_at",
    "last_login",
];

fn status_text(value: &str) -> &str {
    match value {
        "active" => "正常",
        "pending" => "待激活",
        "disabled" => "已停用",
        other => other,
    }
}

fn role_text(value: &str) -> &str {
    match value {
        "admin" => "管理员",
        "operator" => "运营（只读）",
        "user" => "普通用户",
        other => other,
    }
}

fn fmt_time(value: Option<chrono::DateTime<Utc>>) -> String {
    let Some(value) = value else {
        return String::new();
    };
    let offset = FixedOffset::east_opt(8 * 3600).expect("valid offset");
    value
        .with_timezone(&offset)
        .format("%Y-%m-%d %H:%M")
        .to_string()
}

fn field_label(field: &str) -> &'static str {
    match field {
        "id" => "用户 ID",
        "email" => "邮箱",
        "name" => "姓名",
        "status" => "状态",
        "role" => "角色",
        "created_at" => "注册时间",
        "last_login" => "最近登录",
        _ => "",
    }
}

fn csv_cell(value: &str) -> String {
    format!("\"{}\"", value.replace('"', "\"\""))
}

pub async fn export_users(
    state: &AppState,
    actor: &User,
    scope: &str,
    fields: &[String],
    filters: &ListFilters,
    ip: &str,
    ua: &str,
) -> AppResult<Response> {
    if !matches!(scope, "filtered" | "all") {
        return Err(AppError::unprocessable("VALIDATION_FAILED", "导出范围非法"));
    }
    let mut selected = Vec::new();
    for field in fields {
        if !ALLOWED_FIELDS.contains(&field.as_str()) {
            return Err(AppError::unprocessable("VALIDATION_FAILED", "导出字段非法")
                .field("fields", "包含不支持的字段"));
        }
        if !selected.contains(field) {
            selected.push(field.clone());
        }
    }
    if selected.is_empty() {
        return Err(
            AppError::unprocessable("VALIDATION_FAILED", "请至少选择一个字段")
                .field("fields", "请至少选择一个字段"),
        );
    }

    let all = scope == "all";
    let q = if all { None } else { filters.q.clone() };
    let status_filter = if all { None } else { filters.status.clone() };
    let role_filter = if all { None } else { filters.role.clone() };
    let range_days = if all { None } else { filters.range_days };

    let count: i64 = sqlx::query_scalar(
        r#"SELECT count(*) FROM users
           WHERE ($1::text IS NULL OR email ILIKE '%' || $1 || '%' OR display_name ILIKE '%' || $1 || '%' OR id::text = $1)
             AND ($2::text IS NULL OR status = $2)
             AND ($3::text IS NULL OR role = $3)
             AND ($4::bigint IS NULL OR created_at >= now() - make_interval(days => $4::int))"#,
    )
    .bind(q.as_deref())
    .bind(status_filter.as_deref())
    .bind(role_filter.as_deref())
    .bind(range_days)
    .fetch_one(&state.pool)
    .await?;
    if count > MAX_EXPORT_ROWS {
        return Err(AppError::too_large("数据量超过 5 万行，请缩小筛选范围"));
    }

    let result = tokio::time::timeout(
        Duration::from_secs(EXPORT_TIMEOUT_SECS),
        generate_csv(
            state,
            &selected,
            &q,
            &status_filter,
            &role_filter,
            range_days,
        ),
    )
    .await;

    let (file, rows) = match result {
        Ok(Ok(value)) => value,
        Ok(Err(err)) => {
            write_audit(
                state,
                actor,
                scope,
                filters,
                &selected,
                0,
                "failed",
                "生成失败",
                ip,
                ua,
            )
            .await?;
            return Err(err);
        }
        Err(_) => {
            write_audit(
                state,
                actor,
                scope,
                filters,
                &selected,
                0,
                "failed",
                "导出超时",
                ip,
                ua,
            )
            .await?;
            return Err(AppError::gateway_timeout("导出超时，请缩小范围"));
        }
    };

    // 生成成功即写审计；审计失败则整体失败，不返回文件（需求 §5.14）。
    write_audit(
        state, actor, scope, filters, &selected, rows, "success", "", ip, ua,
    )
    .await?;

    let offset = FixedOffset::east_opt(8 * 3600).expect("valid offset");
    let filename = Utc::now()
        .with_timezone(&offset)
        .format("users_%Y%m%d_%H%M.csv")
        .to_string();

    let tokio_file = tokio::fs::File::from_std(file);
    let stream = ReaderStream::new(tokio_file);
    let mut response = Response::new(Body::from_stream(stream));
    response.headers_mut().insert(
        CONTENT_TYPE,
        HeaderValue::from_static("text/csv; charset=utf-8"),
    );
    response.headers_mut().insert(
        CONTENT_DISPOSITION,
        HeaderValue::from_str(&format!("attachment; filename=\"{filename}\""))
            .map_err(|_| AppError::internal("文件名生成失败"))?,
    );
    response.headers_mut().insert(
        "x-export-rows",
        HeaderValue::from_str(&rows.to_string())
            .map_err(|_| AppError::internal("导出行数生成失败"))?,
    );
    Ok(response)
}

#[allow(clippy::too_many_arguments)]
async fn write_audit(
    state: &AppState,
    actor: &User,
    scope: &str,
    filters: &ListFilters,
    fields: &[String],
    rows: i64,
    result: &str,
    reason: &str,
    ip: &str,
    ua: &str,
) -> AppResult<()> {
    let mut entry = NewAudit::new("admin.export.users");
    entry.actor_id = Some(actor.id);
    entry.actor_email = &actor.email;
    entry.actor_name = &actor.display_name;
    entry.target_type = "export";
    entry.target_label = "用户列表";
    entry.result = result;
    entry.reason = reason;
    entry.ip = ip;
    entry.user_agent = ua;
    entry.detail = json!({
        "scope": scope,
        "rows": rows,
        "fields": fields,
        "format": "csv",
        "filters": {
            "q": filters.q.clone(),
            "status": filters.status.clone(),
            "role": filters.role.clone(),
            "range": filters.range_days,
        }
    });
    audit::append(&state.pool, entry).await.map_err(|err| {
        tracing::error!(error = %err, "导出审计写入失败");
        AppError::internal("导出审计写入失败")
    })?;
    Ok(())
}

async fn generate_csv(
    state: &AppState,
    fields: &[String],
    q: &Option<String>,
    status: &Option<String>,
    role: &Option<String>,
    range_days: Option<i64>,
) -> AppResult<(std::fs::File, i64)> {
    #[derive(sqlx::FromRow)]
    struct Row {
        id: i64,
        email: String,
        display_name: String,
        status: String,
        role: String,
        created_at: chrono::DateTime<Utc>,
        last_login_at: Option<chrono::DateTime<Utc>>,
    }
    let rows: Vec<Row> = sqlx::query_as(
        r#"SELECT id, email, display_name, status, role, created_at, last_login_at
           FROM users
           WHERE ($1::text IS NULL OR email ILIKE '%' || $1 || '%' OR display_name ILIKE '%' || $1 || '%' OR id::text = $1)
             AND ($2::text IS NULL OR status = $2)
             AND ($3::text IS NULL OR role = $3)
             AND ($4::bigint IS NULL OR created_at >= now() - make_interval(days => $4::int))
           ORDER BY created_at DESC, id DESC
           LIMIT $5"#,
    )
    .bind(q.as_deref())
    .bind(status.as_deref())
    .bind(role.as_deref())
    .bind(range_days)
    .bind(MAX_EXPORT_ROWS + 1)
    .fetch_all(&state.pool)
    .await?;
    if rows.len() as i64 > MAX_EXPORT_ROWS {
        return Err(AppError::too_large("数据量超过 5 万行，请缩小筛选范围"));
    }

    tokio::fs::create_dir_all(&state.cfg.export_dir)
        .await
        .map_err(|err| AppError::internal(format!("创建导出目录失败: {err}")))?;
    let mut file = tempfile::tempfile_in(&state.cfg.export_dir)
        .map_err(|err| AppError::internal(format!("创建临时文件失败: {err}")))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = file.set_permissions(std::fs::Permissions::from_mode(0o600));
    }

    let header = fields
        .iter()
        .map(|f| csv_cell(field_label(f)))
        .collect::<Vec<_>>()
        .join(",");
    let mut out = Vec::with_capacity(rows.len() * 96 + 128);
    out.extend_from_slice("\u{feff}".as_bytes());
    out.extend_from_slice(header.as_bytes());
    out.extend_from_slice(b"\r\n");
    for row in &rows {
        let name = if row.display_name.trim().is_empty() {
            row.email
                .split('@')
                .next()
                .unwrap_or(&row.email)
                .to_string()
        } else {
            row.display_name.clone()
        };
        let cells = fields
            .iter()
            .map(|field| {
                let value = match field.as_str() {
                    "id" => row.id.to_string(),
                    "email" => row.email.clone(),
                    "name" => name.clone(),
                    "status" => status_text(&row.status).to_string(),
                    "role" => role_text(&row.role).to_string(),
                    "created_at" => fmt_time(Some(row.created_at)),
                    "last_login" => fmt_time(row.last_login_at),
                    _ => String::new(),
                };
                csv_cell(&value)
            })
            .collect::<Vec<_>>()
            .join(",");
        out.extend_from_slice(cells.as_bytes());
        out.extend_from_slice(b"\r\n");
    }
    file.write_all(&out)
        .map_err(|err| AppError::internal(format!("写入导出文件失败: {err}")))?;
    file.rewind()
        .map_err(|err| AppError::internal(format!("定位导出文件失败: {err}")))?;
    Ok((file, rows.len() as i64))
}

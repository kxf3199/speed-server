mod support;

use std::process::Command;
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::http::{Request, StatusCode};
use chrono::{TimeZone, Utc};
use serde_json::json;
use speedteam_account::archive;
use speedteam_account::audit::{self, NewAudit, VerifyOptions};
use speedteam_account::config::ArchiveSettings;
use speedteam_account::object_store::{LocalObjectStore, LockMode, ObjectStore, StoreError};
use support::*;
use tower::ServiceExt;

#[tokio::test]
async fn main_chain_register_activate_login_admin_list_disable() {
    let app = TestApp::new().await;
    app.seed(0).await;
    let email = "newbie@example.com";
    let ip = "10.1.0.1";

    let register = app.register(email, "Passw0rd!", ip).await;
    assert_status(&register, StatusCode::CREATED, "注册");
    assert_eq!(register.json["status"], "pending");

    let token = app.mail_token(email, "activate").await;
    let activate = app
        .post("/api/auth/activate", json!({ "token": token }), None, ip)
        .await;
    assert_status(&activate, StatusCode::OK, "激活");
    assert_eq!(activate.json["already_active"], false);

    let login = app.login(email, "Passw0rd!", "site", ip).await;
    assert_status(&login, StatusCode::OK, "登录");
    assert_eq!(login.json["user"]["status"], "active");
    let cookie = login.cookie().expect("用户会话 cookie");
    let set_cookie = login.header("set-cookie");
    for attr in [
        "__Host-spsid=",
        "HttpOnly",
        "Secure",
        "SameSite=Lax",
        "Path=/",
    ] {
        assert!(
            set_cookie.contains(attr),
            "Cookie 缺少 {attr}: {set_cookie}"
        );
    }

    let me = app.get("/api/me", Some(&cookie), ip).await;
    assert_status(&me, StatusCode::OK, "个人资料");

    let admin_ip = "10.1.0.2";
    let admin = admin_login(&app, admin_ip).await;
    let list = app
        .get("/api/admin/users?q=newbie", Some(&admin), admin_ip)
        .await;
    assert_status(&list, StatusCode::OK, "后台用户列表");
    assert_eq!(list.json["total"], 1);
    let user_id = list.json["rows"][0]["id"].as_i64().expect("user id");
    assert_eq!(list.json["rows"][0]["email"], email);

    let disable = app
        .patch(
            &format!("/api/admin/users/{user_id}/status"),
            json!({ "status": "disabled", "reason": "违反平台使用规则" }),
            Some(&admin),
            admin_ip,
        )
        .await;
    assert_status(&disable, StatusCode::OK, "禁用用户");
    assert!(disable.json["sessions_revoked"].as_i64().unwrap_or(0) >= 1);

    let me_after = app.get("/api/me", Some(&cookie), ip).await;
    assert_status(&me_after, StatusCode::UNAUTHORIZED, "禁用后会话立即失效");

    let login_disabled = app.login(email, "Passw0rd!", "site", ip).await;
    assert_status(&login_disabled, StatusCode::FORBIDDEN, "禁用后登录");
    assert_eq!(login_disabled.json["code"], "ACCOUNT_DISABLED");

    let report = speedteam_account::audit::verify(&app.state.pool, HMAC_KEY.as_bytes(), None, None)
        .await
        .expect("verify");
    assert!(report.ok, "{}", report.summary());
    assert!(report.checked >= 5, "审计条数 {}", report.checked);

    let actions: Vec<String> = sqlx::query_scalar("SELECT action FROM audit_log ORDER BY seq ASC")
        .fetch_all(&app.state.pool)
        .await
        .expect("audit actions");
    for expected in [
        "user.register",
        "user.activate",
        "auth.login.success",
        "admin.login",
        "admin.user.disable",
    ] {
        assert!(
            actions.iter().any(|a| a == expected),
            "缺少审计动作 {expected}"
        );
    }
}

#[tokio::test]
async fn activation_expired_and_resend_supersedes_old_link() {
    let app = TestApp::new().await;
    let email = "expire@example.com";
    let ip = "10.2.0.1";
    assert_status(
        &app.register(email, "Passw0rd!", ip).await,
        StatusCode::CREATED,
        "注册",
    );
    let old_token = app.mail_token(email, "activate").await;

    sqlx::query(
        "UPDATE auth_tokens SET expires_at = now() - interval '1 minute' \
         WHERE user_id = (SELECT id FROM users WHERE email = $1) AND purpose = 'activate'",
    )
    .bind(email)
    .execute(&app.state.pool)
    .await
    .expect("expire token");

    let expired = app
        .post(
            "/api/auth/activate",
            json!({ "token": old_token }),
            None,
            ip,
        )
        .await;
    assert_status(&expired, StatusCode::GONE, "过期激活");
    assert_eq!(expired.json["code"], "TOKEN_EXPIRED");

    // 冷却期内不允许重发，回拨创建时间模拟 60s 后。
    sqlx::query(
        "UPDATE auth_tokens SET created_at = now() - interval '2 minutes' \
         WHERE user_id = (SELECT id FROM users WHERE email = $1)",
    )
    .bind(email)
    .execute(&app.state.pool)
    .await
    .expect("backdate");

    let resend = app
        .post(
            "/api/auth/activation/resend",
            json!({ "email": email }),
            None,
            ip,
        )
        .await;
    assert_status(&resend, StatusCode::ACCEPTED, "重发激活");
    let new_token = app.mail_token(email, "activate").await;
    assert_ne!(old_token, new_token);

    let old_again = app
        .post(
            "/api/auth/activate",
            json!({ "token": old_token }),
            None,
            ip,
        )
        .await;
    assert_status(&old_again, StatusCode::GONE, "旧链接失效");

    let activated = app
        .post(
            "/api/auth/activate",
            json!({ "token": new_token.clone() }),
            None,
            ip,
        )
        .await;
    assert_status(&activated, StatusCode::OK, "新链接激活");

    let again = app
        .post(
            "/api/auth/activate",
            json!({ "token": new_token }),
            None,
            ip,
        )
        .await;
    assert_status(&again, StatusCode::OK, "重复激活幂等");
    assert_eq!(again.json["already_active"], true);
}

#[tokio::test]
async fn lockout_rejects_correct_password_and_is_uniform_for_unknown_email() {
    let app = TestApp::new().await;
    app.seed(0).await;
    let ip = "10.3.0.1";

    let mut statuses = Vec::new();
    for _ in 0..5 {
        statuses.push(
            app.login("demo@speedteam.dev", "Wrong1234", "site", ip)
                .await,
        );
    }
    for resp in &statuses[..4] {
        assert_status(resp, StatusCode::UNAUTHORIZED, "前 4 次失败");
    }
    assert_status(&statuses[4], StatusCode::LOCKED, "第 5 次锁定");
    let locked_message = statuses[4].json["message"]
        .as_str()
        .unwrap_or("")
        .to_string();

    let correct_while_locked = app
        .login("demo@speedteam.dev", "Speed@2024", "site", ip)
        .await;
    assert_status(
        &correct_while_locked,
        StatusCode::LOCKED,
        "锁定后正确密码仍被拒",
    );
    assert_eq!(correct_while_locked.json["message"], locked_message);

    // 不存在的邮箱同样 5 次后 423，且文案一致（不可枚举）。
    let ghost_ip = "10.3.0.2";
    let mut ghost = None;
    for _ in 0..5 {
        ghost = Some(
            app.login("ghost@example.com", "Wrong1234", "site", ghost_ip)
                .await,
        );
    }
    let ghost = ghost.expect("ghost resp");
    assert_status(&ghost, StatusCode::LOCKED, "不存在邮箱锁定");
    assert_eq!(ghost.json["message"], locked_message);

    // 模拟 15 分钟到期后恢复。
    sqlx::query(
        "UPDATE users SET locked_until = now() - interval '1 minute', failed_login_count = 0",
    )
    .execute(&app.state.pool)
    .await
    .expect("unlock user");
    sqlx::query("UPDATE login_guards SET locked_until = now() - interval '1 minute'")
        .execute(&app.state.pool)
        .await
        .expect("unlock guards");
    let recovered = app
        .login("demo@speedteam.dev", "Speed@2024", "site", ip)
        .await;
    assert_status(&recovered, StatusCode::OK, "锁定期满恢复登录");
}

#[tokio::test]
async fn password_reset_revokes_sessions_and_old_password() {
    let app = TestApp::new().await;
    app.seed(0).await;
    let ip = "10.4.0.1";
    let cookie_a = user_login(&app, "demo@speedteam.dev", "Speed@2024", ip).await;
    let cookie_b = user_login(&app, "demo@speedteam.dev", "Speed@2024", "10.4.0.2").await;

    let forgot = app
        .post(
            "/api/auth/password/forgot",
            json!({ "email": "demo@speedteam.dev" }),
            None,
            ip,
        )
        .await;
    assert_status(&forgot, StatusCode::ACCEPTED, "忘记密码");
    let token = app.mail_token("demo@speedteam.dev", "reset").await;
    let reset = app
        .post(
            "/api/auth/password/reset",
            json!({ "token": token.clone(), "password": "Brand@2024x" }),
            None,
            ip,
        )
        .await;
    assert_status(&reset, StatusCode::OK, "重置密码");

    assert_status(
        &app.get("/api/me", Some(&cookie_a), ip).await,
        StatusCode::UNAUTHORIZED,
        "旧会话 A 失效",
    );
    assert_status(
        &app.get("/api/me", Some(&cookie_b), ip).await,
        StatusCode::UNAUTHORIZED,
        "旧会话 B 失效",
    );
    assert_status(
        &app.login("demo@speedteam.dev", "Speed@2024", "site", ip)
            .await,
        StatusCode::UNAUTHORIZED,
        "旧密码失效",
    );
    assert_status(
        &app.login("demo@speedteam.dev", "Brand@2024x", "site", ip)
            .await,
        StatusCode::OK,
        "新密码可登录",
    );
    let reused = app
        .post(
            "/api/auth/password/reset",
            json!({ "token": token, "password": "Another@2024" }),
            None,
            ip,
        )
        .await;
    assert_status(&reused, StatusCode::GONE, "重置令牌一次性");

    let count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM audit_log WHERE action = 'password.reset'")
            .fetch_one(&app.state.pool)
            .await
            .expect("audit count");
    assert_eq!(count, 1);
}

#[tokio::test]
async fn operator_is_read_only() {
    let app = TestApp::new().await;
    app.seed(0).await;
    let ip = "10.5.0.1";
    let ops = app
        .login("ops@speedteam.dev", "Ops@2024", "admin", ip)
        .await;
    assert_status(&ops, StatusCode::OK, "运营登录");
    let ops_cookie = ops.cookie().expect("ops cookie");

    assert_status(
        &app.get("/api/admin/users", Some(&ops_cookie), ip).await,
        StatusCode::OK,
        "运营查看用户",
    );
    assert_status(
        &app.get("/api/admin/audit", Some(&ops_cookie), ip).await,
        StatusCode::OK,
        "运营查看审计",
    );

    let demo_id: i64 =
        sqlx::query_scalar("SELECT id FROM users WHERE email = 'demo@speedteam.dev'")
            .fetch_one(&app.state.pool)
            .await
            .expect("demo id");

    let disable = app
        .patch(
            &format!("/api/admin/users/{demo_id}/status"),
            json!({ "status": "disabled", "reason": "运营尝试禁用" }),
            Some(&ops_cookie),
            ip,
        )
        .await;
    assert_status(&disable, StatusCode::FORBIDDEN, "运营禁用 403");
    assert_eq!(disable.json["code"], "FORBIDDEN_ROLE");

    assert_status(
        &app.post(
            "/api/admin/users/export",
            json!({ "scope": "all", "fields": ["id"], "filters": {} }),
            Some(&ops_cookie),
            ip,
        )
        .await,
        StatusCode::FORBIDDEN,
        "运营导出 403",
    );
    assert_status(
        &app.patch(
            &format!("/api/admin/users/{demo_id}/role"),
            json!({ "role": "admin" }),
            Some(&ops_cookie),
            ip,
        )
        .await,
        StatusCode::FORBIDDEN,
        "运营改角色 403",
    );
    assert_status(
        &app.post(
            &format!("/api/admin/users/{demo_id}/password-reset"),
            json!({}),
            Some(&ops_cookie),
            ip,
        )
        .await,
        StatusCode::FORBIDDEN,
        "运营重置密码 403",
    );
}

#[tokio::test]
async fn last_admin_self_protection_and_role_revalidation() {
    let app = TestApp::new().await;
    app.seed(0).await;
    let ip = "10.6.0.1";
    let admin_a = admin_login(&app, ip).await;
    let admin_a_id: i64 =
        sqlx::query_scalar("SELECT id FROM users WHERE email = 'admin@speedteam.dev'")
            .fetch_one(&app.state.pool)
            .await
            .expect("admin id");

    let admin_b_id: i64 = sqlx::query_scalar(
        r#"INSERT INTO users (email, password_hash, display_name, status, role, email_verified_at)
           SELECT 'second@speedteam.dev', password_hash, '第二管理员', 'active', 'admin', now()
           FROM users WHERE email = 'admin@speedteam.dev' RETURNING id"#,
    )
    .fetch_one(&app.state.pool)
    .await
    .expect("second admin");

    let login_b = app
        .login("second@speedteam.dev", "Admin@2024", "admin", ip)
        .await;
    assert_status(&login_b, StatusCode::OK, "第二管理员登录");
    let admin_b = login_b.cookie().expect("admin b cookie");

    // B 降级 A：当前有 2 名管理员，允许。
    let demote = app
        .patch(
            &format!("/api/admin/users/{admin_a_id}/role"),
            json!({ "role": "user" }),
            Some(&admin_b),
            ip,
        )
        .await;
    assert_status(&demote, StatusCode::OK, "降级另一名管理员");

    // A 的旧会话立即按数据库角色重新校验。
    let stale = app.get("/api/admin/users", Some(&admin_a), ip).await;
    assert_status(&stale, StatusCode::FORBIDDEN, "旧会话角色即时生效");

    // 最后一名管理员自降级 / 自停用均 409，角色保持不变。
    assert_status(
        &app.patch(
            &format!("/api/admin/users/{admin_b_id}/role"),
            json!({ "role": "user" }),
            Some(&admin_b),
            ip,
        )
        .await,
        StatusCode::CONFLICT,
        "最后管理员自降级",
    );
    let self_disable = app
        .patch(
            &format!("/api/admin/users/{admin_b_id}/status"),
            json!({ "status": "disabled", "reason": "自停用测试" }),
            Some(&admin_b),
            ip,
        )
        .await;
    assert_status(&self_disable, StatusCode::CONFLICT, "最后管理员自停用");
    assert_eq!(self_disable.json["code"], "SELF_OPERATION_NOT_ALLOWED");

    let role: String = sqlx::query_scalar("SELECT role FROM users WHERE id = $1")
        .bind(admin_b_id)
        .fetch_one(&app.state.pool)
        .await
        .expect("role");
    assert_eq!(role, "admin");

    // 批量操作逐条返回，自操作进入 failed。
    let bulk = app
        .post(
            "/api/admin/users/bulk-status",
            json!({ "ids": [admin_b_id], "status": "disabled", "reason": "批量自停用测试" }),
            Some(&admin_b),
            ip,
        )
        .await;
    assert_status(&bulk, StatusCode::MULTI_STATUS, "批量状态 207");
    assert_eq!(bulk.json["failed"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn session_limit_and_idle_timeout() {
    let app = TestApp::new().await;
    app.seed(0).await;
    let ip = "10.7.0.1";
    let mut cookies = Vec::new();
    for _ in 0..6 {
        cookies.push(user_login(&app, "demo@speedteam.dev", "Speed@2024", ip).await);
    }
    assert_status(
        &app.get("/api/me", Some(&cookies[0]), ip).await,
        StatusCode::UNAUTHORIZED,
        "最旧会话被挤出",
    );
    assert_status(
        &app.get("/api/me", Some(&cookies[5]), ip).await,
        StatusCode::OK,
        "最新会话有效",
    );
    let active: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM sessions WHERE revoked_at IS NULL AND expires_at > now()",
    )
    .fetch_one(&app.state.pool)
    .await
    .expect("active sessions");
    assert_eq!(active, 5);

    let token = cookies[5].trim_start_matches("__Host-spsid=").to_string();
    let hash = speedteam_account::security::token_hash(&token);
    sqlx::query(
        "UPDATE sessions SET last_seen_at = now() - interval '3 hours' WHERE token_hash = $1",
    )
    .bind(hash)
    .execute(&app.state.pool)
    .await
    .expect("idle session");
    assert_status(
        &app.get("/api/me", Some(&cookies[5]), ip).await,
        StatusCode::UNAUTHORIZED,
        "空闲 2 小时失效",
    );
}

#[tokio::test]
async fn audit_hash_chain_anchor_and_verify_cli() {
    let app = TestApp::new().await;
    app.seed(0).await;
    let email = "audit@example.com";
    let ip = "10.8.0.1";
    assert_status(
        &app.register(email, "Passw0rd!", ip).await,
        StatusCode::CREATED,
        "注册",
    );
    let token = app.mail_token(email, "activate").await;
    assert_status(
        &app.post("/api/auth/activate", json!({ "token": token }), None, ip)
            .await,
        StatusCode::OK,
        "激活",
    );
    assert_status(
        &app.login(email, "Passw0rd!", "site", ip).await,
        StatusCode::OK,
        "登录",
    );

    let db = app.state.cfg.database_url.clone();
    let today = chrono::Utc::now().date_naive().to_string();
    let output = Command::new(env!("CARGO_BIN_EXE_audit-cli"))
        .args(["anchor", "--date", &today, "--json"])
        .env("DATABASE_URL", &db)
        .env("AUDIT_HMAC_KEY", HMAC_KEY)
        .output()
        .expect("run anchor");
    assert!(
        output.status.success(),
        "anchor 失败: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let verify = Command::new(env!("CARGO_BIN_EXE_audit-cli"))
        .args(["verify", "--json"])
        .env("DATABASE_URL", &db)
        .env("AUDIT_HMAC_KEY", HMAC_KEY)
        .output()
        .expect("run verify");
    assert!(
        verify.status.success(),
        "verify 失败: {}",
        String::from_utf8_lossy(&verify.stdout)
    );
    let report: serde_json::Value = serde_json::from_slice(&verify.stdout).expect("verify json");
    assert_eq!(report["ok"], true);
    assert!(report["checked"].as_i64().unwrap_or(0) >= 3);
    assert_eq!(report["anchors_checked"], 1);

    // 篡改任意一条后必须定位到该 seq。
    sqlx::query(
        "UPDATE audit_log SET detail = jsonb_set(detail, '{tampered}', 'true'::jsonb) WHERE seq = 3",
    )
    .execute(&app.state.pool)
    .await
    .expect("tamper");
    let broken = speedteam_account::audit::verify(&app.state.pool, HMAC_KEY.as_bytes(), None, None)
        .await
        .expect("verify broken");
    assert!(!broken.ok);
    assert_eq!(broken.first_broken_seq, Some(3));

    let verify_broken = Command::new(env!("CARGO_BIN_EXE_audit-cli"))
        .args(["verify", "--json"])
        .env("DATABASE_URL", &db)
        .env("AUDIT_HMAC_KEY", HMAC_KEY)
        .output()
        .expect("run verify broken");
    assert_eq!(verify_broken.status.code(), Some(1));
    let report: serde_json::Value =
        serde_json::from_slice(&verify_broken.stdout).expect("broken json");
    assert_eq!(report["ok"], false);
    assert_eq!(report["first_broken_seq"], 3);
}

#[tokio::test]
async fn export_csv_and_row_limit() {
    let app = TestApp::new().await;
    app.seed(0).await;
    let ip = "10.9.0.1";
    let admin = admin_login(&app, ip).await;
    sqlx::query(
        r#"INSERT INTO users (email, password_hash, display_name, status, role, email_verified_at)
           SELECT 'export' || i || '@example.com',
                  (SELECT password_hash FROM users WHERE email = 'admin@speedteam.dev'),
                  '导出用户' || i, 'active', 'user', now()
           FROM generate_series(1, 60) AS i"#,
    )
    .execute(&app.state.pool)
    .await
    .expect("insert export users");

    let resp = app
        .post(
            "/api/admin/users/export",
            json!({
                "scope": "filtered",
                "fields": ["id", "email", "name", "status", "role", "created_at", "last_login"],
                "filters": { "q": "export" }
            }),
            Some(&admin),
            ip,
        )
        .await;
    assert_status(&resp, StatusCode::OK, "导出 CSV");
    assert!(resp.header("content-type").starts_with("text/csv"));
    assert!(resp.header("content-disposition").contains("users_"));
    let text = resp.text();
    assert!(text.starts_with('\u{feff}'), "CSV 需带 BOM");
    assert!(text.contains("\"用户 ID\",\"邮箱\""));
    let lines: Vec<&str> = text.split("\r\n").filter(|line| !line.is_empty()).collect();
    assert_eq!(lines.len(), 61, "表头 + 60 行");

    let audits: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit_log WHERE action = 'admin.export.users' AND result = 'success'",
    )
    .fetch_one(&app.state.pool)
    .await
    .expect("export audit");
    assert_eq!(audits, 1);

    sqlx::query(
        r#"INSERT INTO users (email, password_hash, status, role, email_verified_at)
           SELECT 'bulk' || i || '@example.com',
                  (SELECT password_hash FROM users WHERE email = 'admin@speedteam.dev'),
                  'active', 'user', now()
           FROM generate_series(1, 50001) AS i"#,
    )
    .execute(&app.state.pool)
    .await
    .expect("insert bulk users");

    let too_large = app
        .post(
            "/api/admin/users/export",
            json!({ "scope": "all", "fields": ["id", "email"], "filters": {} }),
            Some(&admin),
            ip,
        )
        .await;
    assert_status(&too_large, StatusCode::PAYLOAD_TOO_LARGE, "超过 5 万行");
    assert_eq!(too_large.json["code"], "EXPORT_TOO_LARGE");
}

#[tokio::test]
async fn origin_validation_password_params_and_audit_privileges() {
    let app = TestApp::new().await;
    let ip = "10.10.0.1";

    let no_origin = app
        .post_no_origin(
            "/api/auth/register",
            json!({ "email": "x@example.com", "password": "Passw0rd!" }),
        )
        .await;
    assert_status(&no_origin, StatusCode::FORBIDDEN, "缺少 Origin");
    assert_eq!(no_origin.json["code"], "ORIGIN_REQUIRED");

    let evil = app
        .post_with_origin(
            "/api/auth/register",
            json!({ "email": "x@example.com", "password": "Passw0rd!" }),
            Some("https://evil.example"),
        )
        .await;
    assert_status(&evil, StatusCode::FORBIDDEN, "非法 Origin");
    assert_eq!(evil.json["code"], "ORIGIN_NOT_ALLOWED");

    let invalid = app
        .post(
            "/api/auth/register",
            json!({ "email": "bad-email", "password": "short" }),
            None,
            ip,
        )
        .await;
    assert_status(&invalid, StatusCode::UNPROCESSABLE_ENTITY, "字段校验");
    assert!(invalid.json["fields"]["email"].as_str().is_some());
    assert!(invalid.json["fields"]["password"].as_str().is_some());

    let email = "argon@example.com";
    assert_status(
        &app.register(email, "Passw0rd!", ip).await,
        StatusCode::CREATED,
        "注册",
    );
    let phc: String = sqlx::query_scalar("SELECT password_hash FROM users WHERE email = $1")
        .bind(email)
        .fetch_one(&app.state.pool)
        .await
        .expect("phc");
    assert!(phc.starts_with("$argon2id$v=19$m=32768,t=3,p=1$"), "{phc}");

    let is_super: bool =
        sqlx::query_scalar("SELECT rolsuper FROM pg_roles WHERE rolname = current_user")
            .fetch_one(&app.state.pool)
            .await
            .expect("superuser check");
    if !is_super {
        eprintln!("跳过审计表权限用例：当前数据库角色不是超级用户");
        return;
    }
    sqlx::query("DROP ROLE IF EXISTS speedteam_audit_probe")
        .execute(&app.state.pool)
        .await
        .expect("drop probe role");
    sqlx::query("CREATE ROLE speedteam_audit_probe LOGIN PASSWORD 'probe'")
        .execute(&app.state.pool)
        .await
        .expect("create probe role");
    sqlx::query("GRANT USAGE ON SCHEMA public TO speedteam_audit_probe")
        .execute(&app.state.pool)
        .await
        .expect("grant schema");
    sqlx::query("GRANT SELECT, INSERT ON audit_log TO speedteam_audit_probe")
        .execute(&app.state.pool)
        .await
        .expect("grant audit");

    let mut tx = app.state.pool.begin().await.expect("tx");
    sqlx::query("SET LOCAL ROLE speedteam_audit_probe")
        .execute(&mut *tx)
        .await
        .expect("set role");
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM audit_log")
        .fetch_one(&mut *tx)
        .await
        .expect("select allowed");
    assert!(count >= 0);
    let update = sqlx::query("UPDATE audit_log SET reason = reason WHERE false")
        .execute(&mut *tx)
        .await;
    assert!(update.is_err(), "审计表不应允许 UPDATE");
    tx.rollback().await.ok();

    let mut tx = app.state.pool.begin().await.expect("tx2");
    sqlx::query("SET LOCAL ROLE speedteam_audit_probe")
        .execute(&mut *tx)
        .await
        .expect("set role2");
    let delete = sqlx::query("DELETE FROM audit_log WHERE false")
        .execute(&mut *tx)
        .await;
    assert!(delete.is_err(), "审计表不应允许 DELETE");
    tx.rollback().await.ok();

    // 应用角色不得读写归档台账（归档/删档属于维护角色）。
    let mut tx = app.state.pool.begin().await.expect("tx3");
    sqlx::query("SET LOCAL ROLE speedteam_audit_probe")
        .execute(&mut *tx)
        .await
        .expect("set role3");
    let archive_read = sqlx::query_scalar::<_, i64>("SELECT count(*) FROM audit_archive")
        .fetch_one(&mut *tx)
        .await;
    assert!(archive_read.is_err(), "应用角色不应能读取审计归档台账");
    tx.rollback().await.ok();

    sqlx::query("DROP OWNED BY speedteam_audit_probe")
        .execute(&app.state.pool)
        .await
        .ok();
    sqlx::query("DROP ROLE speedteam_audit_probe")
        .execute(&app.state.pool)
        .await
        .expect("drop probe role end");
}

#[tokio::test]
async fn forgot_rate_limit_is_uniform() {
    let app = TestApp::new().await;
    app.seed(0).await;
    let ip = "10.11.0.1";
    let mut statuses = Vec::new();
    for _ in 0..4 {
        statuses.push(
            app.post(
                "/api/auth/password/forgot",
                json!({ "email": "ghost@example.com" }),
                None,
                ip,
            )
            .await,
        );
    }
    for resp in &statuses[..3] {
        assert_status(resp, StatusCode::ACCEPTED, "前 3 次受理");
    }
    assert_status(&statuses[3], StatusCode::TOO_MANY_REQUESTS, "第 4 次限流");
    let ghost_message = statuses[3].json["message"]
        .as_str()
        .unwrap_or("")
        .to_string();

    let mut existing = Vec::new();
    for _ in 0..4 {
        existing.push(
            app.post(
                "/api/auth/password/forgot",
                json!({ "email": "demo@speedteam.dev" }),
                None,
                "10.11.0.2",
            )
            .await,
        );
    }
    assert_status(
        &existing[3],
        StatusCode::TOO_MANY_REQUESTS,
        "已注册邮箱同样限流",
    );
    assert_eq!(
        existing[3].json["message"], ghost_message,
        "限流文案不得泄露账号是否存在"
    );
}

// ---------------- AC-33：导出超时 / 客户端断开 / 临时文件清理 ----------------

async fn export_dir_entries(dir: &std::path::Path) -> usize {
    let mut count = 0;
    let mut reader = tokio::fs::read_dir(dir).await.expect("read export dir");
    while reader.next_entry().await.expect("next entry").is_some() {
        count += 1;
    }
    count
}

#[tokio::test]
async fn export_timeout_returns_504_with_failure_audit() {
    let app = TestApp::new_with(&[("EXPORT_TIMEOUT_SECS", "0")]).await;
    app.seed(0).await;
    let ip = "10.30.0.1";
    let admin = admin_login(&app, ip).await;

    let resp = app
        .post(
            "/api/admin/users/export",
            json!({ "scope": "all", "fields": ["id", "email"], "filters": {} }),
            Some(&admin),
            ip,
        )
        .await;
    assert_status(&resp, StatusCode::GATEWAY_TIMEOUT, "导出超时");
    assert_eq!(resp.json["code"], "EXPORT_TIMEOUT", "超时错误码");

    let failed: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit_log WHERE action = 'admin.export.users' AND result = 'failed'",
    )
    .fetch_one(&app.state.pool)
    .await
    .expect("failure audit");
    assert_eq!(failed, 1, "超时必须写失败审计");
    assert_eq!(
        export_dir_entries(&app.export_dir()).await,
        0,
        "超时后不应残留临时文件"
    );
}

#[tokio::test]
async fn export_client_disconnect_keeps_success_audit_and_cleans_file() {
    let app = TestApp::new().await;
    app.seed(0).await;
    let ip = "10.31.0.1";
    let admin = admin_login(&app, ip).await;

    let request = Request::builder()
        .method("POST")
        .uri("/api/admin/users/export")
        .header("origin", ORIGIN)
        .header("x-forwarded-for", ip)
        .header("cookie", &admin)
        .header("content-type", "application/json")
        .body(Body::from(
            json!({ "scope": "all", "fields": ["id", "email"], "filters": {} }).to_string(),
        ))
        .expect("request");
    let response = app.router.clone().oneshot(request).await.expect("oneshot");
    assert_eq!(response.status(), StatusCode::OK, "导出生成成功");
    assert!(
        response.headers().get("x-export-rows").is_some(),
        "应返回导出行数"
    );
    // 模拟客户端在下载过程中断开：直接丢弃响应体（关闭文件句柄）。
    drop(response);
    tokio::time::sleep(Duration::from_millis(50)).await;

    let (result, rows): (String, String) = sqlx::query_as(
        "SELECT result, detail->>'rows' FROM audit_log \
         WHERE action = 'admin.export.users' ORDER BY seq DESC LIMIT 1",
    )
    .fetch_one(&app.state.pool)
    .await
    .expect("export audit");
    assert_eq!(result, "success", "客户端中断不改变「已生成」事实");
    let rows: i64 = rows.parse().expect("rows");
    assert!(rows >= 4, "审计行数应为导出条数，实际 {rows}");
    assert_eq!(
        export_dir_entries(&app.export_dir()).await,
        0,
        "响应结束后临时文件必须被清理"
    );
}

// ---------------- AC-30：存在/不存在邮箱登录 P95 差 < 100 ms ----------------

fn p95(mut values: Vec<Duration>) -> Duration {
    values.sort();
    let index = ((values.len() as f64 * 0.95).ceil() as usize)
        .saturating_sub(1)
        .min(values.len() - 1);
    values[index]
}

#[tokio::test]
async fn login_p95_gap_between_existing_and_unknown_email_under_100ms() {
    let app = TestApp::new().await;
    app.seed(0).await;

    let reset_guards = || async {
        sqlx::query("UPDATE users SET failed_login_count = 0, locked_until = NULL")
            .execute(&app.state.pool)
            .await
            .expect("reset users");
        sqlx::query("DELETE FROM login_guards")
            .execute(&app.state.pool)
            .await
            .expect("reset guards");
    };

    let mut existing = Vec::new();
    let mut unknown = Vec::new();
    // 预热 2 轮（Argon2 首次调用与连接池冷启动不参与统计），并交替顺序抵消偏差。
    for i in 0..26u32 {
        let existing_first = i % 2 == 0;
        for is_existing in [existing_first, !existing_first] {
            reset_guards().await;
            let ip = if is_existing {
                format!("10.32.{}.{}", i / 200, i % 200 + 1)
            } else {
                format!("10.33.{}.{}", i / 200, i % 200 + 1)
            };
            let started = Instant::now();
            if is_existing {
                let resp = app
                    .login("demo@speedteam.dev", "Wrong1234", "site", &ip)
                    .await;
                assert_status(&resp, StatusCode::UNAUTHORIZED, "已存在邮箱错误密码");
            } else {
                let resp = app
                    .login("ghost-timing@example.com", "Wrong1234", "site", &ip)
                    .await;
                assert_status(&resp, StatusCode::UNAUTHORIZED, "不存在邮箱错误密码");
            }
            let elapsed = started.elapsed();
            if i < 2 {
                continue;
            }
            if is_existing {
                existing.push(elapsed);
            } else {
                unknown.push(elapsed);
            }
        }
    }

    let existing_p95 = p95(existing);
    let unknown_p95 = p95(unknown);
    let gap = if existing_p95 > unknown_p95 {
        existing_p95 - unknown_p95
    } else {
        unknown_p95 - existing_p95
    };
    eprintln!("AC-30 登录 P95：存在={existing_p95:?}，不存在={unknown_p95:?}，差={gap:?}");
    assert!(
        gap < Duration::from_millis(100),
        "P95 差必须 < 100 ms（存在 {existing_p95:?} / 不存在 {unknown_p95:?}）"
    );
}

// ---------------- AC-32：归档 + Object Lock + 下线 + verify 仍可校验 ----------------

#[tokio::test]
async fn archive_partition_object_lock_prune_and_verify_chain_and_anchor() {
    let app = TestApp::new().await;
    app.seed(0).await;
    let pool = app.state.pool.clone();
    let store_root = app.work_dir().join("archive-objects");
    let store = LocalObjectStore::new(store_root.clone()).expect("local store");

    let partition = "audit_log_202406";
    sqlx::query(&format!(
        "CREATE TABLE IF NOT EXISTS {partition} PARTITION OF audit_log \
         FOR VALUES FROM ('2024-06-01') TO ('2024-07-01')"
    ))
    .execute(&pool)
    .await
    .expect("create old partition");

    // 造 3 条链上合法的历史审计（seq 1..3，UTC 2024-06-15）。
    let mut prev = audit::GENESIS_HASH.to_string();
    let mut last_hash = String::new();
    for seq in 1..=3i64 {
        let occurred = Utc
            .with_ymd_and_hms(2024, 6, 15, 10, seq as u32, 0)
            .single()
            .expect("time");
        let detail = json!({ "seed": seq });
        let canonical = audit::canonical_payload(
            seq,
            occurred,
            Some(1),
            "admin@speedteam.dev",
            "管理员",
            "admin.login",
            "",
            None,
            "",
            "success",
            "127.0.0.1",
            "archive-test",
            "",
            &detail,
        );
        let hash = audit::chain_hash(&prev, &canonical);
        let sql = format!(
            "INSERT INTO audit_log (seq, occurred_at, actor_id, actor_email, actor_name, action, \
             target_type, target_id, target_label, result, ip, user_agent, reason, detail, prev_hash, hash) \
             VALUES ($1,$2,$3,$4,$5,$6,'',NULL,'','success','127.0.0.1','archive-test','',$7,$8,$9)"
        );
        sqlx::query(&sql)
            .bind(seq)
            .bind(occurred)
            .bind(1i64)
            .bind("admin@speedteam.dev")
            .bind("管理员")
            .bind("admin.login")
            .bind(&detail)
            .bind(&prev)
            .bind(&hash)
            .execute(&pool)
            .await
            .expect("insert archive row");
        prev = hash.clone();
        last_hash = hash;
    }
    sqlx::query("UPDATE audit_chain_head SET last_seq = 3, last_hash = $1 WHERE id = 1")
        .bind(&last_hash)
        .execute(&pool)
        .await
        .expect("chain head");

    // 每日锚点：连续执行两次，验证幂等（表 1 条、对象 1 个，第二次不重复上传）。
    let anchor_date = chrono::NaiveDate::from_ymd_opt(2024, 6, 15).expect("date");
    let first = archive::run_anchor_job(
        &pool,
        HMAC_KEY.as_bytes(),
        Some(&store),
        anchor_date,
        730,
        LockMode::Compliance,
        Utc::now(),
    )
    .await
    .expect("anchor first");
    assert!(!first.skipped, "应生成锚点");
    assert!(first.uploaded, "首次应上传锚点对象");
    let second = archive::run_anchor_job(
        &pool,
        HMAC_KEY.as_bytes(),
        Some(&store),
        anchor_date,
        730,
        LockMode::Compliance,
        Utc::now(),
    )
    .await
    .expect("anchor second");
    assert!(!second.uploaded, "重复执行必须幂等，不再上传");
    let anchor_rows: i64 = sqlx::query_scalar("SELECT count(*) FROM audit_anchor")
        .fetch_one(&pool)
        .await
        .expect("anchor count");
    assert_eq!(anchor_rows, 1);
    store
        .head(&archive::anchor_key(anchor_date))
        .await
        .expect("anchor object exists");

    // 归档 + 下线分区。
    let settings = ArchiveSettings {
        store: None,
        retention_days: 180,
        total_retention_days: 730,
        lock_mode: LockMode::Compliance,
    };
    let month = chrono::NaiveDate::from_ymd_opt(2024, 6, 1).expect("month");
    let outcome = archive::archive_month(&pool, &store, &settings, month, false, true, Utc::now())
        .await
        .expect("archive month");
    assert!(!outcome.skipped);
    assert_eq!(outcome.rows, 3);
    assert!(outcome.dropped, "归档后应下线分区");

    let gone: bool = sqlx::query_scalar("SELECT to_regclass($1) IS NULL")
        .bind(partition)
        .fetch_one(&pool)
        .await
        .expect("partition gone");
    assert!(gone, "月分区应已 DETACH + DROP");

    // 台账 + manifest 的哈希/行数可核对。
    let record = archive::load_archive(&pool, month)
        .await
        .expect("load archive")
        .expect("archive record");
    assert_eq!(record.row_count, 3);
    assert_eq!(record.first_seq, 1);
    assert_eq!(record.last_seq, 3);
    assert_eq!(record.status, "dropped");
    let manifest_bytes = store.get(&record.manifest_key).await.expect("manifest");
    let manifest: serde_json::Value =
        serde_json::from_slice(&manifest_bytes).expect("manifest json");
    assert_eq!(manifest["format"], archive::ARCHIVE_FORMAT);
    assert_eq!(manifest["rows"], 3);
    assert_eq!(manifest["data"]["sha256"], record.data_sha256.trim());
    let head = store.head(&record.data_key).await.expect("data head");
    assert_eq!(head.bytes as i64, record.data_bytes);
    assert_eq!(head.sha256, record.data_sha256.trim());

    // Object Lock：保留期内删除必须被拒绝。
    match store.delete(&record.data_key).await {
        Err(StoreError::Locked(_)) => {}
        other => panic!("Object Lock 应拒绝删除，实际 {other:?}"),
    }

    // 归档后链仍可继续写；verify（含归档区间与锚点）通过。
    let mut entry = NewAudit::new("admin.export.users");
    entry.actor_id = Some(1);
    entry.actor_email = "admin@speedteam.dev";
    entry.actor_name = "管理员";
    entry.detail = json!({ "after": "archive" });
    let appended = audit::append(&pool, entry)
        .await
        .expect("append after archive");
    assert_eq!(appended.seq, 4);
    assert_eq!(appended.prev_hash.trim(), last_hash, "跨归档链接到链尾");

    let report = audit::verify_with(
        &pool,
        HMAC_KEY.as_bytes(),
        VerifyOptions {
            store: Some(&store),
            deep: true,
            ..Default::default()
        },
    )
    .await
    .expect("verify with archive");
    assert!(report.ok, "{}", report.summary());
    assert_eq!(report.checked, 1);
    assert_eq!(report.archives_checked, 1);
    assert_eq!(report.anchors_checked, 1);

    // CLI 在归档后仍能校验（--deep 下载并重算归档链）。
    let db = app.state.cfg.database_url.clone();
    let cli = Command::new(env!("CARGO_BIN_EXE_audit-cli"))
        .args(["verify", "--deep", "--json"])
        .env("DATABASE_URL", &db)
        .env("AUDIT_HMAC_KEY", HMAC_KEY)
        .env("ARCHIVE_STORE", "file")
        .env("ARCHIVE_DIR", &store_root)
        .output()
        .expect("run audit-cli verify");
    assert!(
        cli.status.success(),
        "归档后 CLI verify 失败: stdout={} stderr={}",
        String::from_utf8_lossy(&cli.stdout),
        String::from_utf8_lossy(&cli.stderr)
    );
    let cli_json: serde_json::Value = serde_json::from_slice(&cli.stdout).expect("cli json");
    assert_eq!(cli_json["ok"], true);
    assert_eq!(cli_json["archives_checked"], 1);

    // 重复归档应幂等跳过。
    let again = archive::archive_month(&pool, &store, &settings, month, true, true, Utc::now())
        .await
        .expect("archive again");
    assert!(again.skipped, "重复归档必须幂等");

    // 篡改归档对象后，深度校验必须失败。
    let object_path = store_root.join("objects").join(&record.data_key);
    std::fs::write(&object_path, b"{\"tampered\":true}\n").expect("tamper archive object");
    let broken = audit::verify_with(
        &pool,
        HMAC_KEY.as_bytes(),
        VerifyOptions {
            store: Some(&store),
            deep: true,
            ..Default::default()
        },
    )
    .await
    .expect("verify tampered");
    assert!(!broken.ok, "篡改归档后必须校验失败");
    assert!(broken.archive_error.is_some(), "应给出归档错误");
}

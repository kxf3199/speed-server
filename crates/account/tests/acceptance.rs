mod support;

use std::process::Command;

use axum::http::StatusCode;
use serde_json::json;
use support::*;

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

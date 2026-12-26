-- 应用数据库角色：审计表仅 INSERT/SELECT（AC-23）。
-- 用法（超级用户）：
--   psql "$DATABASE_URL" -v app_user=speedteam_app -v app_password=change-me -f deploy/account/00-roles.sql
-- 注意：需在迁移完成后执行；先创建角色，再授予权限。

DO $$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = :'app_user') THEN
        EXECUTE format('CREATE ROLE %I LOGIN PASSWORD %L', :'app_user', :'app_password');
    END IF;
END $$;

GRANT CONNECT ON DATABASE :"DBNAME" TO :"app_user";
GRANT USAGE ON SCHEMA public TO :"app_user";

-- 普通业务表：读写
GRANT SELECT, INSERT, UPDATE, DELETE ON users, auth_tokens, sessions, login_guards TO :"app_user";

-- 审计：只允许追加与读取；撤销更新/删除
GRANT SELECT, INSERT ON audit_log TO :"app_user";
GRANT USAGE ON SEQUENCE audit_log_id_seq TO :"app_user";
REVOKE UPDATE, DELETE, TRUNCATE ON audit_log FROM :"app_user";

-- 链头需要推进（seq/hash），但绝不允许删除
GRANT SELECT, INSERT, UPDATE ON audit_chain_head TO :"app_user";
REVOKE DELETE, TRUNCATE ON audit_chain_head FROM :"app_user";

-- 锚点只追加与读取
GRANT SELECT, INSERT ON audit_anchor TO :"app_user";
REVOKE UPDATE, DELETE, TRUNCATE ON audit_anchor FROM :"app_user";

-- 未来分区继承父表权限；确保 identity 序列可用
GRANT USAGE, SELECT ON ALL SEQUENCES IN SCHEMA public TO :"app_user";

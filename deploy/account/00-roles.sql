-- 数据库角色：应用角色对审计表只有 INSERT/SELECT；归档/删档使用独立维护角色。
--
-- 用法（超级用户，迁移完成后执行）：
--   psql "$DATABASE_URL" \
--     -v app_user=speedteam_app -v app_password=change-me \
--     -v maint_user=speedteam_maint -v maint_password=change-me-too \
--     -f deploy/account/00-roles.sql
--
-- 维护连接（MAINT_DATABASE_URL）使用 maint_user，仅 audit-cli archive/prune/verify 使用。

-- 1) 创建角色（幂等）
SELECT format('CREATE ROLE %I LOGIN PASSWORD %L', :'app_user', :'app_password')
WHERE NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = :'app_user') \gexec

SELECT format('CREATE ROLE %I LOGIN PASSWORD %L', :'maint_user', :'maint_password')
WHERE NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = :'maint_user') \gexec

GRANT CONNECT ON DATABASE :"DBNAME" TO :"app_user";
GRANT CONNECT ON DATABASE :"DBNAME" TO :"maint_user";
GRANT USAGE ON SCHEMA public TO :"app_user";
GRANT USAGE ON SCHEMA public TO :"maint_user";

-- 2) 普通业务表：应用角色读写
GRANT SELECT, INSERT, UPDATE, DELETE ON users, auth_tokens, sessions, login_guards TO :"app_user";

-- 3) 审计表：应用角色只允许追加与读取
GRANT SELECT, INSERT ON audit_log TO :"app_user";
GRANT SELECT, INSERT ON audit_anchor TO :"app_user";
GRANT SELECT, INSERT, UPDATE ON audit_chain_head TO :"app_user";
REVOKE UPDATE, DELETE, TRUNCATE ON audit_log FROM :"app_user";
REVOKE UPDATE, DELETE, TRUNCATE ON audit_anchor FROM :"app_user";
REVOKE DELETE, TRUNCATE ON audit_chain_head FROM :"app_user";
-- 应用角色不得读写归档台账
REVOKE ALL ON audit_archive FROM :"app_user";

-- 4) 维护角色：审计表与归档台账的属主，用于 DETACH/DROP 月分区
GRANT SELECT, INSERT, UPDATE, DELETE, TRUNCATE ON audit_log, audit_chain_head, audit_anchor, audit_archive TO :"maint_user";

ALTER TABLE audit_log OWNER TO :"maint_user";
ALTER TABLE audit_chain_head OWNER TO :"maint_user";
ALTER TABLE audit_anchor OWNER TO :"maint_user";
ALTER TABLE audit_archive OWNER TO :"maint_user";

-- 已有月分区的属主同步为维护角色（否则 DROP TABLE 分区会被拒绝）
SELECT format('ALTER TABLE %s OWNER TO %I', c.oid::regclass, :'maint_user')
FROM pg_inherits i
JOIN pg_class c ON c.oid = i.inhrelid
JOIN pg_class p ON p.oid = i.inhparent
WHERE p.relname = 'audit_log' \gexec

-- 5) 序列：identity 序列与普通序列
GRANT USAGE, SELECT ON ALL SEQUENCES IN SCHEMA public TO :"app_user";
GRANT USAGE, SELECT ON ALL SEQUENCES IN SCHEMA public TO :"maint_user";

-- 6) 未来迁移新建的表/分区：默认权限（由执行迁移的角色设置）
ALTER DEFAULT PRIVILEGES IN SCHEMA public GRANT SELECT, INSERT ON TABLES TO :"app_user";
ALTER DEFAULT PRIVILEGES IN SCHEMA public GRANT SELECT, INSERT, UPDATE, DELETE, TRUNCATE ON TABLES TO :"maint_user";
ALTER DEFAULT PRIVILEGES IN SCHEMA public GRANT USAGE, SELECT ON SEQUENCES TO :"app_user";
ALTER DEFAULT PRIVILEGES IN SCHEMA public GRANT USAGE, SELECT ON SEQUENCES TO :"maint_user";

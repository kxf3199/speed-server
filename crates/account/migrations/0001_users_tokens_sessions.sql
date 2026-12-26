-- 0001: 用户、令牌、会话、登录风控
-- 时间统一 timestamptz（UTC 存储）；邮箱统一小写入库。

CREATE TABLE users (
    id                    BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    email                 TEXT        NOT NULL,
    password_hash         TEXT        NOT NULL,
    display_name          TEXT        NOT NULL DEFAULT '',
    status                TEXT        NOT NULL DEFAULT 'pending'
                          CHECK (status IN ('pending', 'active', 'disabled')),
    role                  TEXT        NOT NULL DEFAULT 'user'
                          CHECK (role IN ('user', 'operator', 'admin')),
    email_verified_at     TIMESTAMPTZ,
    created_at            TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_login_at         TIMESTAMPTZ,
    failed_login_count    INTEGER     NOT NULL DEFAULT 0,
    locked_until          TIMESTAMPTZ,
    password_updated_at   TIMESTAMPTZ,
    require_password_reset BOOLEAN    NOT NULL DEFAULT false,
    token_version         BIGINT      NOT NULL DEFAULT 0,
    CONSTRAINT users_email_lower_uniq CHECK (email = lower(email))
);

-- 大小写不敏感唯一（需求 §8.1）
CREATE UNIQUE INDEX users_email_lower_key ON users (lower(email));
CREATE INDEX users_created_at_idx ON users (created_at DESC);
CREATE INDEX users_role_idx ON users (role);

-- 激活 / 重置令牌：只存 SHA-256；同 purpose 仅最新一枚有效。
CREATE TABLE auth_tokens (
    id            BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    user_id       BIGINT      NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    purpose       TEXT        NOT NULL CHECK (purpose IN ('activate', 'reset')),
    token_hash    CHAR(64)    NOT NULL,
    expires_at    TIMESTAMPTZ NOT NULL,
    used_at       TIMESTAMPTZ,
    superseded_at TIMESTAMPTZ,
    created_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    request_ip    TEXT        NOT NULL DEFAULT ''
);

CREATE UNIQUE INDEX auth_tokens_hash_key ON auth_tokens (token_hash);
CREATE UNIQUE INDEX auth_tokens_live_uniq
    ON auth_tokens (user_id, purpose)
    WHERE used_at IS NULL AND superseded_at IS NULL;
CREATE INDEX auth_tokens_user_purpose_idx ON auth_tokens (user_id, purpose, created_at DESC);

-- 服务端会话；库内只存 32B 令牌的 SHA-256。
CREATE TABLE sessions (
    id            UUID        PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id       BIGINT      NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    token_hash    CHAR(64)    NOT NULL,
    scope         TEXT        NOT NULL DEFAULT 'site' CHECK (scope IN ('site', 'admin')),
    created_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_seen_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    expires_at    TIMESTAMPTZ NOT NULL,
    revoked_at    TIMESTAMPTZ,
    ip            TEXT        NOT NULL DEFAULT '',
    user_agent    TEXT        NOT NULL DEFAULT '',
    token_version BIGINT      NOT NULL
);

CREATE UNIQUE INDEX sessions_token_hash_key ON sessions (token_hash);
CREATE INDEX sessions_user_id_idx ON sessions (user_id);
CREATE INDEX sessions_expires_at_idx ON sessions (expires_at);

-- 登录风控：不存在的邮箱也按同一 (ip,email) 键计数，锁定文案与真实账号一致。
CREATE TABLE login_guards (
    guard_key        TEXT        PRIMARY KEY,
    fail_count       INTEGER     NOT NULL DEFAULT 0,
    window_started_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    locked_until     TIMESTAMPTZ,
    updated_at       TIMESTAMPTZ NOT NULL DEFAULT now()
);

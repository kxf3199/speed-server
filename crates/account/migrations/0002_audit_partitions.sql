-- 0002: 审计日志（按月分区）+ 链头。
-- 应用数据库角色对 audit_log 只有 INSERT/SELECT（见 deploy/account/00-roles.sql）。

CREATE TABLE audit_chain_head (
    id         SMALLINT    PRIMARY KEY CHECK (id = 1),
    last_seq   BIGINT      NOT NULL DEFAULT 0,
    last_hash  CHAR(64)    NOT NULL DEFAULT repeat('0', 64),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

INSERT INTO audit_chain_head (id) VALUES (1) ON CONFLICT DO NOTHING;

CREATE TABLE audit_log (
    id          BIGINT      GENERATED ALWAYS AS IDENTITY,
    seq         BIGINT      NOT NULL,
    occurred_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    actor_id    BIGINT,
    actor_email TEXT        NOT NULL DEFAULT '',
    actor_name  TEXT        NOT NULL DEFAULT '',
    action      TEXT        NOT NULL,
    target_type TEXT        NOT NULL DEFAULT '',
    target_id   BIGINT,
    target_label TEXT       NOT NULL DEFAULT '',
    result      TEXT        NOT NULL CHECK (result IN ('success', 'skipped', 'failed')),
    ip          TEXT        NOT NULL DEFAULT '',
    user_agent  TEXT        NOT NULL DEFAULT '',
    reason      TEXT        NOT NULL DEFAULT '',
    detail      JSONB       NOT NULL DEFAULT '{}'::jsonb,
    prev_hash   CHAR(64)    NOT NULL,
    hash        CHAR(64)    NOT NULL,
    PRIMARY KEY (id, occurred_at)
) PARTITION BY RANGE (occurred_at);

-- 2025-2028 按月预建分区，另设 default 兜底，避免跨月写入失败。
DO $$
DECLARE
    m DATE;
BEGIN
    FOR m IN SELECT generate_series('2025-01-01'::date, '2028-12-01'::date, interval '1 month')::date
    LOOP
        EXECUTE format(
            'CREATE TABLE IF NOT EXISTS audit_log_%s PARTITION OF audit_log FOR VALUES FROM (%L) TO (%L)',
            to_char(m, 'YYYYMM'), m, (m + interval '1 month')::date
        );
    END LOOP;
END $$;

CREATE TABLE audit_log_default PARTITION OF audit_log DEFAULT;

CREATE INDEX audit_log_occurred_at_idx ON audit_log (occurred_at DESC);
CREATE INDEX audit_log_target_idx ON audit_log (target_type, target_id, occurred_at DESC);
CREATE INDEX audit_log_actor_idx ON audit_log (actor_id, occurred_at DESC);
CREATE INDEX audit_log_action_idx ON audit_log (action, occurred_at DESC);
CREATE INDEX audit_log_seq_idx ON audit_log (seq);

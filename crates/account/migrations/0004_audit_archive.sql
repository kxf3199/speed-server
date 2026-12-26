-- 0004: 审计归档台账 + 维护视图。
-- 归档与删档只允许维护角色操作（见 deploy/account/00-roles.sql）；应用角色无该表权限。

CREATE TABLE audit_archive (
    month              DATE        PRIMARY KEY,
    partition_name     TEXT        NOT NULL,
    first_seq          BIGINT      NOT NULL,
    last_seq           BIGINT      NOT NULL,
    row_count          BIGINT      NOT NULL,
    first_prev_hash    CHAR(64)    NOT NULL,
    last_hash          CHAR(64)    NOT NULL,
    data_key           TEXT        NOT NULL,
    data_sha256        CHAR(64)    NOT NULL,
    data_bytes         BIGINT      NOT NULL,
    manifest_key       TEXT        NOT NULL,
    manifest_sha256    CHAR(64)    NOT NULL,
    retention_until    TIMESTAMPTZ NOT NULL,
    status             TEXT        NOT NULL DEFAULT 'archived'
                       CHECK (status IN ('archived', 'dropped', 'failed')),
    archived_at        TIMESTAMPTZ NOT NULL DEFAULT now(),
    dropped_at         TIMESTAMPTZ,
    error              TEXT        NOT NULL DEFAULT ''
);

CREATE INDEX audit_archive_status_idx ON audit_archive (status, month);
CREATE UNIQUE INDEX audit_archive_partition_key ON audit_archive (partition_name);

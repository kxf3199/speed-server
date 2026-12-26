-- 0003: 每日 Merkle 根 + HMAC 锚点（供 audit verify 校验）。
CREATE TABLE audit_anchor (
    anchor_date      DATE        PRIMARY KEY,
    merkle_root      CHAR(64)    NOT NULL,
    prev_anchor_hash CHAR(64)    NOT NULL,
    hmac             CHAR(64)    NOT NULL,
    record_count     BIGINT      NOT NULL,
    created_at       TIMESTAMPTZ NOT NULL DEFAULT now()
);

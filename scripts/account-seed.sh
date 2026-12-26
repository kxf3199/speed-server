#!/usr/bin/env bash
# 仅迁移并写入种子数据（不启动 HTTP 服务）。
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"
export PATH="$HOME/.cargo/bin:$PATH"

export DATABASE_URL="${DATABASE_URL:-postgres://speedteam:speedteam@127.0.0.1:55432/speedteam}"
export APP_ENV="${APP_ENV:-development}"
export AUDIT_HMAC_KEY="${AUDIT_HMAC_KEY:-dev-only-audit-hmac-key-change-me}"
export MAIL_MODE="${MAIL_MODE:-outbox}"

./scripts/account-db-init.sh
cargo run -p speedteam-account -- --seed --migrate-only --demo-users "${DEMO_USERS:-1240}"

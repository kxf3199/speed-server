#!/usr/bin/env bash
# 一键启动：PostgreSQL（可选 docker）→ 迁移 + 种子 → 后端 18090 → 前端 5174。
# 用法：
#   ./scripts/account-dev.sh                 # 默认 docker compose 起 PG16
#   USE_DOCKER=0 DATABASE_URL=postgres://speedteam:speedteam@127.0.0.1:5432/speedteam ./scripts/account-dev.sh
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"
export PATH="$HOME/.cargo/bin:$PATH"

USE_DOCKER="${USE_DOCKER:-1}"
if [ "$USE_DOCKER" = "1" ] && command -v docker >/dev/null 2>&1; then
  echo "启动 PostgreSQL 16（docker compose）..."
  docker compose -f deploy/account/docker-compose.yml up -d
  for _ in $(seq 1 40); do
    if docker compose -f deploy/account/docker-compose.yml exec -T db pg_isready -U speedteam -d speedteam >/dev/null 2>&1; then
      break
    fi
    sleep 1
  done
  export DATABASE_URL="${DATABASE_URL:-postgres://speedteam:speedteam@127.0.0.1:55432/speedteam}"
  export TEST_DATABASE_URL="${TEST_DATABASE_URL:-postgres://speedteam:speedteam@127.0.0.1:55432/speedteam_test}"
else
  echo "使用已有 PostgreSQL（USE_DOCKER=0）"
  export DATABASE_URL="${DATABASE_URL:-postgres://speedteam:speedteam@127.0.0.1:5432/speedteam}"
  export TEST_DATABASE_URL="${TEST_DATABASE_URL:-postgres://speedteam:speedteam@127.0.0.1:5432/speedteam_test}"
fi

./scripts/account-db-init.sh

export APP_ENV="${APP_ENV:-development}"
export ACCOUNT_BIND="${ACCOUNT_BIND:-127.0.0.1:18090}"
export PUBLIC_BASE_URL="${PUBLIC_BASE_URL:-http://localhost:5174}"
export APP_ORIGINS="${APP_ORIGINS:-http://localhost:5174,http://127.0.0.1:5174,http://localhost:18090,http://127.0.0.1:18090}"
export AUDIT_HMAC_KEY="${AUDIT_HMAC_KEY:-dev-only-audit-hmac-key-change-me}"
export MAIL_MODE="${MAIL_MODE:-outbox}"
export MAIL_OUTBOX_DIR="${MAIL_OUTBOX_DIR:-var/mail-outbox}"
export EXPORT_DIR="${EXPORT_DIR:-var/exports}"
export RUST_LOG="${RUST_LOG:-info}"

mkdir -p var/mail-outbox var/exports
echo "启动后端（含迁移与种子）..."
cargo run -p speedteam-account -- --seed --demo-users "${DEMO_USERS:-1240}" &
BACKEND_PID=$!
cleanup() {
  kill "$BACKEND_PID" >/dev/null 2>&1 || true
  wait "$BACKEND_PID" 2>/dev/null || true
}
trap cleanup EXIT INT TERM

for _ in $(seq 1 90); do
  if curl -fsS http://127.0.0.1:18090/healthz >/dev/null 2>&1; then
    break
  fi
  sleep 1
done

if [ ! -d web/apps/account/node_modules ] && [ ! -d node_modules/.pnpm ]; then
  echo "安装前端依赖..."
  pnpm install --no-frozen-lockfile
fi

echo "打开 http://localhost:5174/"
pnpm --filter @speedteam/account-web dev

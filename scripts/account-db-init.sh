#!/usr/bin/env bash
# 创建开发库与测试库（幂等）。默认连接本机 PostgreSQL；如使用 docker compose，
# 请先 `docker compose -f deploy/account/docker-compose.yml up -d`。
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

if [ "${USE_DOCKER:-1}" = "1" ]; then
  DATABASE_URL="${DATABASE_URL:-postgres://speedteam:speedteam@127.0.0.1:55432/speedteam}"
else
  DATABASE_URL="${DATABASE_URL:-postgres://speedteam:speedteam@127.0.0.1:5432/speedteam}"
fi
TEST_DATABASE_URL="${TEST_DATABASE_URL:-${DATABASE_URL%/*}/speedteam_test}"

ensure_db() {
  local url="$1" name="$2"
  local base="${url%/*}"
  local admin_url="${base}/postgres"
  local exists
  exists="$(psql "$admin_url" -tAc "SELECT 1 FROM pg_database WHERE datname = '${name}'" 2>/dev/null || true)"
  if [ "$exists" != "1" ]; then
    echo "创建数据库 ${name} ..."
    psql "$admin_url" -v ON_ERROR_STOP=1 -c "CREATE DATABASE \"${name}\"" >/dev/null
  else
    echo "数据库 ${name} 已存在"
  fi
}

ensure_db "$DATABASE_URL" "${DATABASE_URL##*/}"
ensure_db "$TEST_DATABASE_URL" "${TEST_DATABASE_URL##*/}"

echo "数据库就绪："
echo "  DATABASE_URL=${DATABASE_URL}"
echo "  TEST_DATABASE_URL=${TEST_DATABASE_URL}"

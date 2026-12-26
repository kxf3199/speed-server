#!/usr/bin/env bash
# 一键测试：准备测试库 → Rust 验收测试（串行）→ 前端类型检查 + 构建。
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"
export PATH="$HOME/.cargo/bin:$PATH"

if [ "${USE_DOCKER:-1}" = "1" ]; then
  export DATABASE_URL="${DATABASE_URL:-postgres://speedteam:speedteam@127.0.0.1:55432/speedteam}"
else
  export DATABASE_URL="${DATABASE_URL:-postgres://speedteam:speedteam@127.0.0.1:5432/speedteam}"
fi
export TEST_DATABASE_URL="${TEST_DATABASE_URL:-${DATABASE_URL%/*}/speedteam_test}"

./scripts/account-db-init.sh

echo "== Rust 验收测试 =="
TEST_DATABASE_URL="$TEST_DATABASE_URL" cargo test -p speedteam-account -- --test-threads=1

echo "== 前端类型检查与构建 =="
pnpm --filter @speedteam/account-web typecheck
pnpm --filter @speedteam/account-web build

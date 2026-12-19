#!/usr/bin/env bash
# 生成 TS 静态信封类型并统一格式。
# 生成物必须入库；CI 会在生成后执行 git diff --exit-code。
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OUT="$ROOT/web/packages/protocol-ts/src/generated"

mkdir -p "$OUT"
cd "$ROOT"

cargo run --quiet -p speedteam-protocol --bin export-ts -- "$OUT"

if command -v pnpm >/dev/null 2>&1 && [ -d "$ROOT/node_modules" ]; then
  pnpm exec prettier --write "$OUT" >/dev/null
else
  echo "warn: pnpm/node_modules 不可用，跳过 prettier 格式统一" >&2
fi

echo "generated protocol types -> $OUT"

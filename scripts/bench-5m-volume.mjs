/**
 * 5M × 30 基准·体积口径：只统计**流式传输的压缩帧累计字节**
 * （36 B 帧头 + 12 B 前缀 + Zstd 体，SCHEMA/DATA/END 全算），不使用源 Parquet 大小。
 *
 * 对比侧：同一批 4 万行、同字段的 JSON 明文与 `gzip -9` 实测（由
 * `gen-fixture --json-out` 生成，见 sdk/BENCH-5M-V2.md）。
 *
 * 用法：
 *   BASE_URL=http://127.0.0.1:18088 DATASET=sales ROWS=40000 PAGE=4000 \
 *   OUT=sdk/bench-5m-volume.json node scripts/bench-5m-volume.mjs
 */

import { writeFileSync } from 'node:fs';

const BASE_URL = process.env.BASE_URL ?? 'http://127.0.0.1:18088';
const DATASET = process.env.DATASET ?? 'sales';
const ROWS = Number(process.env.ROWS ?? 40000);
const PAGE = Number(process.env.PAGE ?? 4000);
const OUT = process.env.OUT ?? 'sdk/bench-5m-volume.json';

const pages = [];
let total = 0;
let offset = 0;
let schemaHash = null;

while (offset < ROWS) {
  const frameRows = Math.min(PAGE, ROWS - offset);
  const started = process.hrtime.bigint();
  const headers = schemaHash === null ? {} : { 'X-Speedteam-Schema-Hash': schemaHash };
  const response = await fetch(
    `${BASE_URL}/api/v2/datasets/${DATASET}/frames?offset=${offset}&frame_rows=${frameRows}`,
    { headers },
  );
  if (!response.ok) {
    throw new Error(`frames failed: HTTP ${response.status}`);
  }
  const body = new Uint8Array(await response.arrayBuffer());
  schemaHash = response.headers.get('x-speedteam-schema-hash') ?? schemaHash;
  const elapsedMs = Number(process.hrtime.bigint() - started) / 1e6;
  pages.push({ offset, rows: frameRows, bytes: body.byteLength, elapsedMs });
  total += body.byteLength;
  offset += frameRows;
}

const firstByteMs = pages[0]?.elapsedMs ?? 0;
const report = {
  baseUrl: BASE_URL,
  dataset: DATASET,
  rows: ROWS,
  pageRows: PAGE,
  pages,
  streamBytes: total,
  streamMiB: total / 1024 / 1024,
  bytesPerRow: total / ROWS,
  firstPageMs: firstByteMs,
  sampledAt: new Date().toISOString(),
};
writeFileSync(OUT, `${JSON.stringify(report, null, 2)}\n`);
console.log(
  `rows=${ROWS} pages=${pages.length} streamBytes=${total} (${(total / 1024 / 1024).toFixed(2)} MiB) bytesPerRow=${(total / ROWS).toFixed(1)}`,
);

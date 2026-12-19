//! `/stream` 体积与补帧间隔基准（profile v3 验收口径）。
//!
//! 取 4 万行窗口：从 `GET /stream?from=0` 读到累计 4 万行为止，累加实际传输字节
//! （SCHEMA/DATA/END 全算，含 36 B 帧头与 12 B 前缀），记录每帧到达间隔。
//!
//! 用法：
//! ```bash
//! BASE_URL=http://127.0.0.1:18088 ROWS=40000 ROUNDS=5 \
//!   node scripts/bench-stream-volume.mjs
//! ```
//! 输出 `sdk/bench-stream-v3.json`（或 `OUT` 指定路径）。

import { writeFile } from 'node:fs/promises';

const BASE_URL = process.env.BASE_URL ?? 'http://127.0.0.1:18088';
const DATASET = process.env.DATASET ?? 'sales';
const ROWS = Number(process.env.ROWS ?? 40000);
const ROUNDS = Number(process.env.ROUNDS ?? 5);
const FRAME_ROWS = process.env.FRAME_ROWS ?? '';
const OUT = process.env.OUT ?? 'sdk/bench-stream-v3.json';

function percentile(values, p) {
  if (values.length === 0) return null;
  const sorted = [...values].sort((a, b) => a - b);
  const index = Math.min(sorted.length - 1, Math.max(0, Math.ceil((p / 100) * sorted.length) - 1));
  return sorted[index];
}

async function oneRound(round) {
  const query = new URLSearchParams({ from: '0' });
  if (FRAME_ROWS) query.set('frame_rows', FRAME_ROWS);
  const url = `${BASE_URL}/api/v2/datasets/${DATASET}/stream?${query}`;
  const started = performance.now();
  const response = await fetch(url);
  if (!response.ok || !response.body) {
    throw new Error(`stream failed: ${response.status}`);
  }
  const reader = response.body.getReader();
  let buffer = new Uint8Array(0);
  let bytes = 0;
  let rows = 0;
  let frames = 0;
  let ttfb = null;
  const intervals = [];
  let lastFrameAt = null;
  let nativeFrames = { schema: 0, data: 0, end: 0, error: 0, heartbeat: 0 };
  let frameRowsSeen = [];

  const append = (chunk) => {
    const merged = new Uint8Array(buffer.length + chunk.length);
    merged.set(buffer);
    merged.set(chunk, buffer.length);
    buffer = merged;
  };

  while (rows < ROWS) {
    const { done, value } = await reader.read();
    if (done) break;
    const now = performance.now();
    if (ttfb === null) ttfb = now - started;
    bytes += value.length;
    append(value);

    while (buffer.length >= 36) {
      const view = new DataView(buffer.buffer, buffer.byteOffset, buffer.byteLength);
      const payloadLen = view.getUint32(28, true);
      const total = 36 + payloadLen;
      if (buffer.length < total) break;
      const type = view.getUint8(6);
      const rowCount = view.getUint32(24, true);
      buffer = buffer.subarray(total);
      frames += 1;
      if (type === 1) nativeFrames.schema += 1;
      else if (type === 2) {
        nativeFrames.data += 1;
        rows += rowCount;
        frameRowsSeen.push(rowCount);
        if (lastFrameAt !== null) intervals.push(now - lastFrameAt);
        lastFrameAt = now;
      } else if (type === 5) nativeFrames.end += 1;
      else if (type === 4) nativeFrames.error += 1;
      else if (type === 3) nativeFrames.heartbeat += 1;
    }
  }
  await reader.cancel().catch(() => {});
  const elapsed = performance.now() - started;

  // 去掉首帧间隔（含建连与首帧编码），保留稳态补帧间隔。
  const steady = intervals.slice(1);
  return {
    round,
    rows,
    frames,
    bytes,
    bytesPerRow: rows > 0 ? bytes / rows : null,
    ttfbMs: ttfb,
    elapsedMs: elapsed,
    frameRows: frameRowsSeen,
    frameIntervalsMs: {
      count: steady.length,
      p50: percentile(steady, 50),
      p95: percentile(steady, 95),
      max: steady.length ? Math.max(...steady) : null,
    },
    nativeFrames,
  };
}

const rounds = [];
for (let round = 1; round <= ROUNDS; round += 1) {
  rounds.push(await oneRound(round));
}

const bytes = rounds.map((r) => r.bytes);
const byteMedian = percentile(bytes, 50);
const byteP95 = percentile(bytes, 95);
const gaps = rounds.map((r) => r.frameIntervalsMs.p95).filter((v) => v !== null);

const gzipBaseline = Number(process.env.GZIP_BASELINE ?? 3091849);
const report = {
  dataset: DATASET,
  rows: ROWS,
  rounds: ROUNDS,
  frameRowsRequest: FRAME_ROWS || null,
  measuredAt: new Date().toISOString(),
  byteMedian: byteMedian,
  byteP95: byteP95,
  ratioOfGzipMedian: byteMedian / gzipBaseline,
  ratioOfGzipP95: byteP95 / gzipBaseline,
  frameIntervalP95Max: gaps.length ? Math.max(...gaps) : null,
  roundsDetail: rounds,
};

if (OUT) {
  await writeFile(OUT, `${JSON.stringify(report, null, 2)}\n`);
}
console.log(
  JSON.stringify(
    {
      byteMedian,
      byteP95,
      ratioOfGzipMedian: Number(report.ratioOfGzipMedian.toFixed(4)),
      ratioOfGzipP95: Number(report.ratioOfGzipP95.toFixed(4)),
      frameIntervalP95Max: report.frameIntervalP95Max,
      perRoundBytes: bytes,
      perRoundGapP95: gaps,
    },
    null,
    2,
  ),
);

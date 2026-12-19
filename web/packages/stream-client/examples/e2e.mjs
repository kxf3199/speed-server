/**
 * 端到端示例：对运行中的本地服务（默认 http://127.0.0.1:18088）跑
 * /stream 与 /frames 两条通道，打印 schema 与首帧摘要。
 *
 * 运行：
 *   BASE_URL=http://127.0.0.1:18088 DATASET=sales \
 *     node web/packages/stream-client/examples/e2e.mjs
 */

import { createStreamClient } from '../src/index.ts';

const baseUrl = process.env.BASE_URL ?? 'http://127.0.0.1:18088';
const dataset = process.env.DATASET ?? 'sales';

const client = createStreamClient({
  baseUrl,
  firstFrameTimeoutMs: 5_000,
  // Node 无 Worker：显式主线程解码，仅供示例/测试，不满足 55 FPS 指标。
  decoder: { worker: false },
});

function summarize(session, frame, label) {
  if (frame === null) {
    throw new Error(`${label}: no frame received`);
  }
  const columns = frame.frame.columns.map((column) => `${column.name}:${column.logicalType}`);
  console.log(
    `${label}: mode=${session.mode} hash=${session.schema.schemaHash} ` +
      `offset=${frame.frame.rowOffset} rows=${frame.frame.rowCount} ` +
      `bytes=${frame.meta.compressedBytes} columns=[${columns.join(', ')}]`,
  );
  return frame;
}

const stream = await client.open(dataset);
summarize(stream, await stream.next(), 'stream');
stream.close();

const paged = await client.open(dataset, { mode: 'paged' });
summarize(paged, await paged.next(), 'paged');
paged.close();

console.log('e2e ok');

/**
 * 错误分支行为断言（v1.0 覆盖规则：目录内每个码至少 1 条真实分支断言）。
 *
 * 覆盖：
 * - 服务端 ERROR 帧 → 对外码 + detail（含可重试码经预算耗尽进 JSON 降级的路径）；
 * - `SCS-DECODE-004` Worker 创建失败 → 主线程继续 + decode-degraded；
 * - 主线程（降级后）解码失败 → `SCS-DECODE-002`；
 * - `SCS-DECODE-005` 单帧内存预算 + required/available；
 * - `SCS-NET-001/003/004`、`SCS-FALLBACK-001/004`。
 */

import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { zstdCompressSync } from 'node:zlib';

import { createStreamClient, type SdkError } from '../src/index.ts';
import { toArrayBuffer } from './helpers.ts';

const CONTENT_TYPE = 'application/vnd.speedteam.arrow-stream;v=1';
const FRAME_ERROR = 4;

const streamResponse = new Uint8Array(
  readFileSync(new URL('./fixtures/golden_stream_response.bin', import.meta.url)),
);
const endOnlyResponse = new Uint8Array(
  readFileSync(new URL('./fixtures/golden_end_only_response.bin', import.meta.url)),
);
const golden = JSON.parse(
  readFileSync(new URL('./fixtures/golden.json', import.meta.url), 'utf8'),
) as { schemaHashHex: string };

function crc32Parts(...parts: Uint8Array[]): number {
  let crc = 0xffffffff;
  for (const part of parts) {
    for (let index = 0; index < part.length; index += 1) {
      crc ^= part[index];
      for (let bit = 0; bit < 8; bit += 1) {
        crc = crc & 1 ? 0xedb88320 ^ (crc >>> 1) : crc >>> 1;
      }
    }
  }
  return (crc ^ 0xffffffff) >>> 0;
}

/** 构造一个 ERROR 帧：36 B 帧头 + 12 B 前缀 + zstd(JSON)。 */
function encodeErrorFrame(body: Record<string, unknown>): Uint8Array {
  const json = new TextEncoder().encode(JSON.stringify(body));
  const compressed = new Uint8Array(zstdCompressSync(json));
  const prefix = new Uint8Array(12);
  const prefixView = new DataView(prefix.buffer);
  prefixView.setBigUint64(0, BigInt(`0x${golden.schemaHashHex}`), true);
  prefixView.setUint32(8, json.length, true);

  const payloadLen = prefix.length + compressed.length;
  const header = new Uint8Array(36);
  const view = new DataView(header.buffer);
  header.set([0x53, 0x54, 0x52, 0x4d], 0);
  view.setUint16(4, 1, true);
  view.setUint16(6, FRAME_ERROR, true);
  view.setBigUint64(8, 0n, true);
  view.setBigUint64(16, 0n, true);
  view.setUint32(24, 0, true);
  view.setUint32(28, payloadLen, true);
  view.setUint32(32, crc32Parts(prefix, compressed), true);

  const out = new Uint8Array(36 + payloadLen);
  out.set(header, 0);
  out.set(prefix, 36);
  out.set(compressed, 48);
  return out;
}

/** 破坏 DATA 帧压缩正文的 1 个字节，保持帧头完整 → CRC32 校验失败。 */
function corruptDataPayload(bytes: Uint8Array): Uint8Array {
  const positions: number[] = [];
  for (let index = 0; index <= bytes.length - 4; index += 1) {
    if (
      bytes[index] === 0x53 &&
      bytes[index + 1] === 0x54 &&
      bytes[index + 2] === 0x52 &&
      bytes[index + 3] === 0x4d
    ) {
      positions.push(index);
    }
  }
  assert.ok(positions.length >= 2, 'fixture should contain DATA frame');
  const dataPos = positions[1];
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const payloadLen = view.getUint32(dataPos + 28, true);
  const payloadEnd = dataPos + 36 + payloadLen;
  const target = Math.min(dataPos + 36 + 12 + 1, payloadEnd - 1);
  const copy = bytes.slice();
  copy[target] ^= 0xff;
  return copy;
}

function magicPositions(bytes: Uint8Array): number[] {
  const positions: number[] = [];
  for (let index = 0; index <= bytes.length - 4; index += 1) {
    if (
      bytes[index] === 0x53 &&
      bytes[index + 1] === 0x54 &&
      bytes[index + 2] === 0x52 &&
      bytes[index + 3] === 0x4d
    ) {
      positions.push(index);
    }
  }
  return positions;
}

/** 去掉 END 帧，模拟流在 END 之前被截断。 */
function truncateBeforeEnd(bytes: Uint8Array): Uint8Array {
  const positions = magicPositions(bytes);
  assert.ok(positions.length >= 2, 'fixture should contain END frame');
  return bytes.slice(0, positions[positions.length - 1]);
}

function bytesResponse(body: Uint8Array): Response {
  return new Response(toArrayBuffer(body), {
    status: 200,
    headers: {
      'content-type': CONTENT_TYPE,
      'x-speedteam-rows-total': '6',
      'x-speedteam-row-offset': '0',
    },
  });
}

async function withFetch<T>(mock: typeof fetch, run: () => Promise<T>): Promise<T> {
  const original = globalThis.fetch;
  globalThis.fetch = mock;
  try {
    return await run();
  } finally {
    globalThis.fetch = original;
  }
}

/** 用错误体拼一个 ERROR 帧，并在末尾补 END（避免把「缺少 END」误判成截断）。 */
function errorStream(code: string, detail: string): Uint8Array {
  const error = encodeErrorFrame({
    code,
    message: `server says ${detail}`,
    retryable: false,
    dataset: 'sales',
    detail,
  });
  const end = new Uint8Array(
    readFileSync(new URL('./fixtures/golden_end_frame.bin', import.meta.url)),
  );
  const out = new Uint8Array(error.length + end.length);
  out.set(error, 0);
  out.set(end, error.length);
  return out;
}

test('服务端 ERROR 帧 → 硬失败码 + detail（不开流即终止）', async () => {
  const cases: Array<[string, string, string]> = [
    ['PROTOCOL_ERROR', 'SCS-FRAME-001', 'wire-proto'],
    ['PROTOCOL_VERSION_UNSUPPORTED', 'SCS-FRAME-002', 'wire-version'],
    ['DATASET_READ_ERROR', 'SCS-FALLBACK-002', 'wire-read'],
    ['INTERNAL_ERROR', 'SCS-FALLBACK-002', 'wire-internal'],
  ];
  for (const [wire, expected, detail] of cases) {
    await withFetch(
      (async () => bytesResponse(errorStream(wire, detail))) as typeof fetch,
      async () => {
        const client = createStreamClient({ baseUrl: 'http://x', decoder: { worker: false } });
        await assert.rejects(client.open('sales'), (error: SdkError) => {
          assert.equal(error.code, expected, wire);
          assert.ok(error.message.includes(detail), `${wire}: ${error.message}`);
          return true;
        });
      },
    );
  }
});

test('可重试 ERROR 帧 → 切分页并保留对外码与 detail', async () => {
  const cases: Array<[string, string]> = [
    ['DECOMPRESS_ERROR', 'SCS-DECODE-001'],
    ['SERVER_SHUTDOWN', 'SCS-NET-005'],
    ['INVALID_QUERY', 'SCS-NET-002'],
    // 运维态：运维下掉数据集 / 单帧超限，走真实 ERROR 帧回放。
    ['DATASET_NOT_FOUND', 'SCS-NET-002'],
    ['DATASET_UNAVAILABLE', 'SCS-NET-002'],
    ['FRAME_TOO_LARGE', 'SCS-FRAME-004'],
  ];
  for (const [wire, expected] of cases) {
    await withFetch(
      (async (input: RequestInfo | URL) => {
        if (String(input).includes('/stream')) {
          return bytesResponse(errorStream(wire, `detail-${wire}`));
        }
        return bytesResponse(streamResponse);
      }) as typeof fetch,
      async () => {
        const client = createStreamClient({ baseUrl: 'http://x', decoder: { worker: false } });
        const session = await client.open('sales');
        assert.equal(session.mode, 'paged', wire);
        assert.equal(session.switchReason?.code, expected, wire);
        assert.ok(session.switchReason?.message.includes(`detail-${wire}`), wire);
        session.close();
      },
    );
  }
});

test('Worker 不可用：SCS-DECODE-004 降级主线程解码，会话继续', async () => {
  const originalWorker = (globalThis as { Worker?: unknown }).Worker;
  delete (globalThis as { Worker?: unknown }).Worker;
  try {
    const events: string[] = [];
    await withFetch(
      (async () => bytesResponse(streamResponse)) as typeof fetch,
      async () => {
        const client = createStreamClient({
          baseUrl: 'http://x',
          onDecodeDegraded: (info) => events.push(`${info.code}:${info.reason}`),
        });
        const session = await client.open('sales');
        assert.equal(session.decodeDegraded?.code, 'SCS-DECODE-004');
        assert.equal(events.length, 1);
        assert.ok(events[0].startsWith('SCS-DECODE-004:'));
        assert.equal(session.decodeDegraded?.environment.crossOriginIsolated, false);
        // 会话继续：主线程解码照样出帧。
        const first = await session.next();
        assert.ok(first !== null);
        assert.equal(first.frame.rowCount, 6);
        session.close();
      },
    );
  } finally {
    (globalThis as { Worker?: unknown }).Worker = originalWorker;
  }
});

test('降级后主线程解码失败 → SCS-DECODE-002', async () => {
  const originalWorker = (globalThis as { Worker?: unknown }).Worker;
  delete (globalThis as { Worker?: unknown }).Worker;
  try {
    await withFetch(
      (async () => bytesResponse(corruptDataPayload(streamResponse))) as typeof fetch,
      async () => {
        const client = createStreamClient({ baseUrl: 'http://x', fallback: 'none' });
        await assert.rejects(client.open('sales'), (error: SdkError) => {
          assert.equal(error.code, 'SCS-DECODE-002');
          assert.ok(error.message.includes('CHECKSUM_MISMATCH'), error.message);
          return true;
        });
      },
    );
  } finally {
    (globalThis as { Worker?: unknown }).Worker = originalWorker;
  }
});

test('单帧超出内存预算 → SCS-DECODE-005 带 required/available', async () => {
  await withFetch(
    (async () => bytesResponse(streamResponse)) as typeof fetch,
    async () => {
      const client = createStreamClient({
        baseUrl: 'http://x',
        decoder: { worker: false },
        frameBudgetBytes: 16,
      });
      await assert.rejects(client.open('sales'), (error: SdkError) => {
        assert.equal(error.code, 'SCS-DECODE-005');
        assert.ok((error.context.requiredBytes ?? 0) > 16, String(error.context.requiredBytes));
        assert.equal(error.context.availableBytes, 16);
        return true;
      });
    },
  );
});

test('流在 END 之前截断 → SCS-FRAME-004', async () => {
  await withFetch(
    (async (input: RequestInfo | URL) => {
      if (String(input).includes('/stream')) {
        return bytesResponse(truncateBeforeEnd(streamResponse));
      }
      return bytesResponse(streamResponse);
    }) as typeof fetch,
    async () => {
      const client = createStreamClient({ baseUrl: 'http://x', decoder: { worker: false } });
      const session = await client.open('sales');
      assert.equal(session.mode, 'paged');
      assert.equal(session.switchReason?.code, 'SCS-FRAME-004');
      session.close();
    },
  );
});

test('连接失败 → 降级分页且记录 SCS-NET-001', async () => {  await withFetch(
    (async (input: RequestInfo | URL) => {
      if (String(input).includes('/stream')) {
        throw new TypeError('network down');
      }
      return bytesResponse(endOnlyResponse);
    }) as typeof fetch,
    async () => {
      const client = createStreamClient({ baseUrl: 'http://x', decoder: { worker: false } });
      const session = await client.open('sales');
      assert.equal(session.mode, 'paged');
      assert.equal(session.switchReason?.code, 'SCS-NET-001');
      session.close();
    },
  );
});

test('content-type 不符 → SCS-NET-003', async () => {
  await withFetch(
    (async () =>
      new Response(toArrayBuffer(streamResponse), {
        status: 200,
        headers: { 'content-type': 'text/plain' },
      })) as typeof fetch,
    async () => {
      const client = createStreamClient({ baseUrl: 'http://x', decoder: { worker: false } });
      await assert.rejects(client.open('sales'), (error: SdkError) => {
        assert.equal(error.code, 'SCS-NET-003');
        return true;
      });
    },
  );
});

test('首帧超时 → 降级分页且记录 SCS-NET-004', async () => {
  await withFetch(
    (async (input: RequestInfo | URL) => {
      if (String(input).includes('/stream')) {
        return await new Promise<Response>(() => undefined);
      }
      return bytesResponse(endOnlyResponse);
    }) as typeof fetch,
    async () => {
      const client = createStreamClient({
        baseUrl: 'http://x',
        decoder: { worker: false },
        firstFrameTimeoutMs: 10,
      });
      const session = await client.open('sales');
      assert.equal(session.mode, 'paged');
      assert.equal(session.switchReason?.code, 'SCS-NET-004');
      session.close();
    },
  );
});

test('response.body 为空 → SCS-FALLBACK-001', async () => {
  await withFetch(
    (async () =>
      new Response(null, {
        status: 200,
        headers: { 'content-type': CONTENT_TYPE, 'x-speedteam-rows-total': '6' },
      })) as typeof fetch,
    async () => {
      const client = createStreamClient({ baseUrl: 'http://x', decoder: { worker: false } });
      await assert.rejects(client.open('sales'), (error: SdkError) => {
        assert.equal(error.code, 'SCS-FALLBACK-001');
        return true;
      });
    },
  );
});

test('fallback none + 连接失败 → SCS-FALLBACK-004', async () => {
  await withFetch(
    (async () => {
      throw new TypeError('network down');
    }) as typeof fetch,
    async () => {
      const client = createStreamClient({
        baseUrl: 'http://x',
        decoder: { worker: false },
        fallback: 'none',
      });
      await assert.rejects(client.open('sales'), (error: SdkError) => {
        assert.equal(error.code, 'SCS-FALLBACK-004');
        return true;
      });
    },
  );
});

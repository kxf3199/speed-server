import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';

import { createStreamClient } from '../src/index.ts';
import { toArrayBuffer } from './helpers.ts';

const streamResponse = new Uint8Array(
  readFileSync(new URL('./fixtures/golden_stream_response.bin', import.meta.url)),
);
const endOnlyResponse = new Uint8Array(
  readFileSync(new URL('./fixtures/golden_end_only_response.bin', import.meta.url)),
);
const CONTENT_TYPE = 'application/vnd.speedteam.arrow-stream;v=1';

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

/** 破坏 DATA 帧压缩正文的 1 个字节，保持帧头完整 → CRC32 校验失败。 */
function corruptDataPayload(bytes: Uint8Array): Uint8Array {
  const positions = magicPositions(bytes);
  assert.ok(positions.length >= 2, 'fixture should contain DATA frame');
  const dataPos = positions[1];
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const payloadLen = view.getUint32(dataPos + 28, true);
  const payloadEnd = dataPos + 36 + payloadLen;
  const target = Math.min(dataPos + 36 + 12 + 1, payloadEnd - 1);
  const copy = bytes.slice();
  copy[target] = copy[target] ^ 0xff;
  return copy;
}

/** 去掉 END 帧，模拟流在 END 之前被截断。 */
function truncateBeforeEnd(bytes: Uint8Array): Uint8Array {
  const positions = magicPositions(bytes);
  assert.ok(positions.length >= 3, 'fixture should contain END frame');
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

function serverErrorResponse(status: number): Response {
  return new Response('upstream unavailable', {
    status,
    headers: { 'content-type': 'text/plain' },
  });
}

function offsetOf(url: string): number {
  const match = /[?&]offset=(\d+)/.exec(url);
  return match === null ? 0 : Number(match[1]);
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

async function waitFor(predicate: () => boolean, timeoutMs = 2_000): Promise<void> {
  const started = Date.now();
  while (!predicate()) {
    if (Date.now() - started > timeoutMs) {
      throw new Error('waitFor timeout');
    }
    await new Promise((resolve) => setTimeout(resolve, 5));
  }
}

test('每帧一次重试：同一 offset 失败后重试成功，计入 1 次', async () => {
  const urls: string[] = [];
  let firstPageCalls = 0;
  await withFetch(
    (async (input: RequestInfo | URL) => {
      const url = String(input);
      urls.push(url);
      if (offsetOf(url) === 0) {
        firstPageCalls += 1;
        return firstPageCalls === 1 ? serverErrorResponse(503) : bytesResponse(streamResponse);
      }
      return bytesResponse(endOnlyResponse);
    }) as typeof fetch,
    async () => {
      const client = createStreamClient({
        baseUrl: 'http://x',
        decoder: { worker: false },
        retry: { backoffMs: 0, jitter: false },
      });
      const session = await client.open('sales', { mode: 'paged' });
      assert.equal(firstPageCalls, 2);
      assert.equal(session.retryState.globalRetries, 1);
      const attempts = Object.values(session.retryState.frameAttempts);
      assert.equal(attempts.length, 1);
      assert.equal(attempts[0], 1);

      const first = await session.next();
      assert.ok(first !== null);
      assert.equal(first.frame.rowCount, 6);
      assert.equal(await session.next(), null);
      session.close();
    },
  );
});

test('预算耗尽：共享 3 次后进入 JSON 降级并发信号，不请求 /api/v1', async () => {
  const urls: string[] = [];
  const perOffset = new Map<number, number>();
  const signals: Array<{ globalRetries: number; exhausted: boolean }> = [];
  await withFetch(
    (async (input: RequestInfo | URL) => {
      const url = String(input);
      urls.push(url);
      const offset = offsetOf(url);
      const calls = (perOffset.get(offset) ?? 0) + 1;
      perOffset.set(offset, calls);
      if (offset >= 18) {
        return serverErrorResponse(500);
      }
      return calls === 1 ? serverErrorResponse(500) : bytesResponse(streamResponse);
    }) as typeof fetch,
    async () => {
      const client = createStreamClient({
        baseUrl: 'http://x',
        decoder: { worker: false },
        retry: { backoffMs: 0, jitter: false },
        onDegrade: (signal) => {
          signals.push({
            globalRetries: signal.state.globalRetries,
            exhausted: signal.state.exhausted,
          });
        },
      });
      const session = await client.open('sales', { mode: 'paged' });
      // 预取有界，需要持续消费才能推进到预算耗尽。
      void (async () => {
        while (!session.degraded) {
          const frame = await session.next();
          if (frame === null) {
            break;
          }
        }
      })();
      await waitFor(() => session.degraded);
      assert.equal(session.mode, 'json');
      assert.equal(session.retryState.globalRetries, 3);
      assert.equal(session.retryState.exhausted, true);
      assert.deepEqual(signals, [{ globalRetries: 3, exhausted: true }]);
      assert.ok(!urls.some((url) => url.includes('/api/v1')));
      session.close();
    },
  );
});

test('CRC 失败计数：分页帧校验失败重试 1 次并按 frameKey 记账', async () => {
  let dataCalls = 0;
  await withFetch(
    (async (input: RequestInfo | URL) => {
      const url = String(input);
      if (offsetOf(url) !== 0) {
        return bytesResponse(endOnlyResponse);
      }
      dataCalls += 1;
      return bytesResponse(
        dataCalls === 1 ? corruptDataPayload(streamResponse) : streamResponse,
      );
    }) as typeof fetch,
    async () => {
      const client = createStreamClient({
        baseUrl: 'http://x',
        decoder: { worker: false },
        retry: { backoffMs: 0, jitter: false },
      });
      const session = await client.open('sales', { mode: 'paged' });
      assert.equal(dataCalls, 2);
      assert.equal(session.retryState.globalRetries, 1);
      const attempts = Object.values(session.retryState.frameAttempts);
      assert.deepEqual(attempts, [1]);
      const first = await session.next();
      assert.ok(first !== null);
      session.close();
    },
  );
});

test('abort 不计数：挂起的 /frames 请求被取消后预算仍为 0', async () => {
  await withFetch(
    (async (input: RequestInfo | URL) => {
      if (offsetOf(String(input)) === 0) {
        return bytesResponse(streamResponse);
      }
      return await new Promise<Response>(() => undefined);
    }) as typeof fetch,
    async () => {
      const client = createStreamClient({
        baseUrl: 'http://x',
        decoder: { worker: false },
        retry: { backoffMs: 0, jitter: false },
      });
      const session = await client.open('sales', { mode: 'paged' });
      const first = await session.next();
      assert.ok(first !== null);
      session.abort('test_done');
      assert.equal(session.retryState.globalRetries, 0);
      assert.deepEqual(session.retryState.frameAttempts, {});
      assert.equal(await session.next(), null);
    },
  );
});

test('首帧超时不计数：直接走分页且预算为 0', async () => {
  let streamCalls = 0;
  let framesCalls = 0;
  await withFetch(
    (async (input: RequestInfo | URL) => {
      const url = String(input);
      if (url.includes('/stream')) {
        streamCalls += 1;
        return new Response(new ReadableStream({ start() {} }), {
          status: 200,
          headers: { 'content-type': CONTENT_TYPE, 'x-speedteam-rows-total': '6' },
        });
      }
      framesCalls += 1;
      return framesCalls === 1 ? bytesResponse(streamResponse) : bytesResponse(endOnlyResponse);
    }) as typeof fetch,
    async () => {
      const client = createStreamClient({
        baseUrl: 'http://x',
        decoder: { worker: false },
        firstFrameTimeoutMs: 25,
        retry: { backoffMs: 0, jitter: false },
      });
      const session = await client.open('sales');
      assert.equal(streamCalls, 1);
      assert.equal(session.mode, 'paged');
      assert.equal(session.retryState.globalRetries, 0);
      assert.deepEqual(session.retryState.frameAttempts, {});
      const first = await session.next();
      assert.ok(first !== null);
      session.abort('test_done');
    },
  );
});

test('流中断只切一次：截断后从 next offset 走 /frames，不重开 /stream', async () => {
  const urls: string[] = [];
  const truncated = truncateBeforeEnd(streamResponse);
  await withFetch(
    (async (input: RequestInfo | URL) => {
      const url = String(input);
      urls.push(url);
      if (url.includes('/stream')) {
        return bytesResponse(truncated);
      }
      return bytesResponse(endOnlyResponse);
    }) as typeof fetch,
    async () => {
      const client = createStreamClient({
        baseUrl: 'http://x',
        decoder: { worker: false },
        retry: { backoffMs: 0, jitter: false },
      });
      const session = await client.open('sales');
      const first = await session.next();
      assert.ok(first !== null);
      assert.equal(first.frame.rowCount, 6);
      await waitFor(() => session.mode === 'paged');
      assert.equal(session.retryState.globalRetries, 0);
      assert.equal(urls.filter((url) => url.includes('/stream')).length, 1);
      const framesUrls = urls.filter((url) => url.includes('/frames'));
      assert.equal(framesUrls.length, 1);
      assert.ok(framesUrls[0].includes('offset=6'));
      assert.equal(await session.next(), null);
      session.close();
    },
  );
});

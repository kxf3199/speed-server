import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';

import { RetryBudget, createStreamClient } from '../src/index.ts';
import { toArrayBuffer } from './helpers.ts';

const streamResponse = new Uint8Array(
  readFileSync(new URL('./fixtures/golden_stream_response.bin', import.meta.url)),
);
const endOnlyResponse = new Uint8Array(
  readFileSync(new URL('./fixtures/golden_end_only_response.bin', import.meta.url)),
);
const golden = JSON.parse(
  readFileSync(new URL('./fixtures/golden.json', import.meta.url), 'utf8'),
) as { schemaHashHex: string };

const CONTENT_TYPE = 'application/vnd.speedteam.arrow-stream;v=1';

function bytesResponse(body: Uint8Array, init: { rowsTotal?: number; rowOffset?: number } = {}): Response {
  return new Response(toArrayBuffer(body), {
    status: 200,
    headers: {
      'content-type': CONTENT_TYPE,
      'x-speedteam-rows-total': String(init.rowsTotal ?? 6),
      'x-speedteam-row-offset': String(init.rowOffset ?? 0),
    },
  });
}

function chunkedResponse(body: Uint8Array): Response {
  const stream = new ReadableStream<Uint8Array>({
    start(controller) {
      const mid = Math.floor(body.length / 2);
      controller.enqueue(body.slice(0, mid));
      controller.enqueue(body.slice(mid));
      controller.close();
    },
  });
  return new Response(stream, {
    status: 200,
    headers: { 'content-type': CONTENT_TYPE, 'x-speedteam-rows-total': '6' },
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

test('流式 open：schema + 首帧 + END 结束', async () => {
  const urls: string[] = [];
  await withFetch(
    (async (input: RequestInfo | URL) => {
      urls.push(String(input));
      return chunkedResponse(streamResponse);
    }) as typeof fetch,
    async () => {
      const client = createStreamClient({ baseUrl: 'http://x', decoder: { worker: false } });
      const session = await client.open('sales');
      assert.equal(session.mode, 'stream');
      assert.deepEqual(
        session.schema.columns.map((column) => column.name),
        ['id', 'region', 'amount'],
      );

      const first = await session.next();
      assert.ok(first !== null);
      assert.equal(first.frame.rowCount, 6);
      assert.equal(first.frame.rowOffset, 0);
      assert.equal(first.frame.schemaHash, golden.schemaHashHex);
      assert.equal(first.header?.frameType, 2);
      assert.equal(await session.next(), null);

      assert.ok(urls[0].includes('/api/v2/datasets/sales/stream?from=0'));
      session.close();
    },
  );
});

test('分页 open：只用 offset + frame_rows，不再出现 limit', async () => {
  const urls: string[] = [];
  let calls = 0;
  await withFetch(
    (async (input: RequestInfo | URL) => {
      urls.push(String(input));
      calls += 1;
      return calls === 1 ? bytesResponse(streamResponse) : bytesResponse(endOnlyResponse);
    }) as typeof fetch,
    async () => {
      const client = createStreamClient({ baseUrl: 'http://x', decoder: { worker: false } });
      const session = await client.open('sales', { mode: 'paged' });
      assert.equal(session.mode, 'paged');

      const first = await session.next();
      assert.ok(first !== null);
      assert.equal(first.frame.rowCount, 6);
      assert.equal(await session.next(), null);

      assert.ok(urls[0].includes('/api/v2/datasets/sales/frames?offset=0&frame_rows=2000'));
      assert.ok(!urls.some((url) => url.includes('limit=')));
      session.close();
    },
  );
});

test('首帧 5 s 超时降级 /frames 且不计重试预算', async () => {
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
      });
      const session = await client.open('sales');
      assert.equal(streamCalls, 1);
      assert.equal(session.mode, 'paged');
      const first = await session.next();
      assert.ok(first !== null);
      assert.equal(first.frame.rowCount, 6);
      session.abort('test_done');
    },
  );
});

test('abort 打开中的会话：SCS-NET-006，不重试也不降级', async () => {
  await withFetch(
    (async () =>
      new Response(new ReadableStream({ start() {} }), {
        status: 200,
        headers: { 'content-type': CONTENT_TYPE },
      })) as typeof fetch,
    async () => {
      const client = createStreamClient({ baseUrl: 'http://x', decoder: { worker: false } });
      const controller = new AbortController();
      const pending = client.open('sales', { signal: controller.signal });
      controller.abort();
      await assert.rejects(
        pending,
        (error: unknown) => (error as { code?: string }).code === 'SCS-NET-006',
      );
    },
  );
});

test('RetryBudget：每帧 1 次、整表 3 次共享，按 frameKey 记账', () => {
  const budget = new RetryBudget(1, 3);
  assert.equal(budget.remaining, 3);
  assert.equal(budget.recordRetry('a:0:6'), true);
  assert.equal(budget.canRetry('a:0:6'), false);
  assert.equal(budget.recordRetry('a:0:6'), false);
  assert.equal(budget.recordRetry('b:6:6'), true);
  assert.equal(budget.recordRetry('c:12:6'), true);
  assert.equal(budget.recordRetry('d:18:6'), false);
  assert.equal(budget.remaining, 0);
  assert.equal(budget.exhausted, true);
  assert.deepEqual(budget.snapshot(), {
    frameAttempts: { 'a:0:6': 1, 'b:6:6': 1, 'c:12:6': 1 },
    globalRetries: 3,
    total: 3,
    exhausted: true,
  });
});

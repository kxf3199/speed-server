import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';

import {
  FrameWindow,
  MAX_RETAINED_FRAMES,
  PREFETCH_FRAMES_FAST,
  PREFETCH_FRAMES_NORMAL,
  PrefetchController,
  createStreamClient,
  estimateScreensPerSecond,
} from '../src/index.ts';
import { toArrayBuffer } from './helpers.ts';

const streamResponse = new Uint8Array(
  readFileSync(new URL('./fixtures/golden_stream_response.bin', import.meta.url)),
);
const endOnlyResponse = new Uint8Array(
  readFileSync(new URL('./fixtures/golden_end_only_response.bin', import.meta.url)),
);
const CONTENT_TYPE = 'application/vnd.speedteam.arrow-stream;v=1';

test('常速预取 2 帧，快速滚动（>3 屏/s）预取 3 帧', () => {
  const controller = new PrefetchController();
  assert.equal(controller.targetFrames, PREFETCH_FRAMES_NORMAL);

  controller.onConsume(0, 100, 0);
  controller.onConsume(100, 100, 1_000); // 1 屏/s
  assert.equal(controller.targetFrames, PREFETCH_FRAMES_NORMAL);

  controller.onConsume(600, 100, 1_100); // 5 屏 / 100 ms = 50 屏/s
  assert.equal(controller.targetFrames, PREFETCH_FRAMES_FAST);

  controller.onConsume(700, 100, 3_000); // 回落常速
  assert.equal(controller.targetFrames, PREFETCH_FRAMES_NORMAL);
});

test('帧窗口保留当前帧 ±3 帧，最多 7 帧', () => {
  const window = new FrameWindow();
  for (let index = 0; index < 10; index += 1) {
    window.push({
      frameKey: `h:${index * 10}:10`,
      rowOffset: index * 10,
      rowCount: 10,
    });
  }
  assert.equal(window.size, 10);
  const evicted = window.advanceTo('h:50:10');
  assert.equal(evicted, 3);
  assert.equal(window.size, MAX_RETAINED_FRAMES);
  assert.deepEqual(
    window.keys().sort(),
    ['h:20:10', 'h:30:10', 'h:40:10', 'h:50:10', 'h:60:10', 'h:70:10', 'h:80:10'].sort(),
  );

  window.push({ frameKey: 'h:90:10', rowOffset: 90, rowCount: 10 });
  window.advanceTo('h:90:10');
  assert.equal(window.size, 4);
  assert.deepEqual(
    window.keys().sort(),
    ['h:60:10', 'h:70:10', 'h:80:10', 'h:90:10'].sort(),
  );
  assert.equal(window.get('h:50:10'), undefined);
});

test('estimateScreensPerSecond 边界', () => {
  assert.equal(estimateScreensPerSecond(0, 100, 0, 100), 0);
  assert.equal(estimateScreensPerSecond(0, 100, 100, 0), 0);
  assert.equal(estimateScreensPerSecond(0, 100, 1_000, 100), 1);
});

test('零配置会话默认预取 2 帧（不暴露 window 参数）', async () => {
  let calls = 0;
  const original = globalThis.fetch;
  globalThis.fetch = (async () => {
    calls += 1;
    const body = calls <= 2 ? streamResponse : endOnlyResponse;
    return new Response(toArrayBuffer(body), {
      status: 200,
      headers: {
        'content-type': CONTENT_TYPE,
        'x-speedteam-rows-total': '6',
        'x-speedteam-row-offset': '0',
      },
    });
  }) as typeof fetch;

  try {
    const client = createStreamClient({
      baseUrl: 'http://x',
      decoder: { worker: false },
    });
    const session = await client.open('sales', { mode: 'paged' });
    await new Promise((resolve) => setTimeout(resolve, 30));
    assert.equal(calls, 2, '队列达到 2 帧预取目标后应停止拉取');
    session.abort('done');
  } finally {
    globalThis.fetch = original;
  }
});

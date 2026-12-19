import assert from 'node:assert/strict';
import test from 'node:test';

import { MemoryFrameStore } from '../src/frameStore.ts';
import type { DecodedFrame } from '../src/types.ts';

function frame(schemaHash: string, rowOffset: number, rowCount: number): DecodedFrame {
  return {
    frameKey: `${schemaHash}:${rowOffset}:${rowCount}`,
    frameIndex: rowOffset / rowCount,
    rowOffset,
    rowCount,
    byteLength: rowCount * 10,
    columns: [],
    decodedAt: 0,
  };
}

test('frameKey 按 schema hash 前缀过滤', () => {
  const store = new MemoryFrameStore();
  store.put(frame('aa', 0, 500));
  store.put(frame('bb', 0, 500));
  assert.equal(store.frameAtRow(10, 'aa')?.frameKey, 'aa:0:500');
  assert.equal(store.frameAtRow(10, 'bb')?.frameKey, 'bb:0:500');
  assert.equal(store.frameAtRow(10, 'cc'), undefined);
  assert.equal(store.frameAtRow(500, 'aa'), undefined);
});

test('resetForSchema 清空旧帧', () => {
  const store = new MemoryFrameStore();
  store.put(frame('aa', 0, 500));
  assert.equal(store.retained, 1);
  store.resetForSchema('bb');
  assert.equal(store.retained, 0);
  assert.equal(store.retainedBytes, 0);
  assert.equal(store.frameAtRow(0, 'aa'), undefined);
});

test('窗口保留当前帧 ±3，最多 7 帧', () => {
  const store = new MemoryFrameStore();
  for (let index = 0; index < 10; index += 1) {
    store.put(frame('aa', index * 500, 500));
  }
  assert.equal(store.retained, 10);
  const evicted = store.evictOutsideWindow(4 * 500 + 10);
  assert.equal(evicted, 3);
  assert.equal(store.retained, 7);
  assert.ok(store.frameAtRow(1 * 500, 'aa'));
  assert.ok(store.frameAtRow(7 * 500, 'aa'));
  assert.equal(store.frameAtRow(0, 'aa'), undefined);
  assert.equal(store.frameAtRow(8 * 500, 'aa'), undefined);
});

test('clearFrames 只清帧，不保留字节计数', () => {
  const store = new MemoryFrameStore();
  store.put(frame('aa', 0, 500));
  store.clearFrames();
  assert.equal(store.retained, 0);
  assert.equal(store.retainedBytes, 0);
});

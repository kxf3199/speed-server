import assert from 'node:assert/strict';
import test from 'node:test';

import { centerRowOf, computeVisibleWindow } from '../src/virtualScroll.ts';

test('空表返回空窗口', () => {
  assert.deepEqual(computeVisibleWindow(0, 600, 28, 0), { start: 0, end: 0, offsetPx: 0, totalPx: 0 });
});

test('窗口含 overscan 且被总行数裁剪', () => {
  const range = computeVisibleWindow(0, 280, 28, 5000, 5);
  assert.equal(range.start, 0);
  assert.equal(range.end, 15);
  assert.equal(range.totalPx, 140_000);
  assert.equal(range.offsetPx, 0);

  const tail = computeVisibleWindow(139_000, 280, 28, 5000, 5);
  assert.equal(tail.start, 4959);
  assert.equal(tail.end, 4980);
});

test('滚动位置超界被夹紧', () => {
  const range = computeVisibleWindow(999_999, 280, 28, 100, 2);
  assert.equal(range.start, 88);
  assert.equal(range.end, 100);
});

test('中心行计算', () => {
  assert.equal(centerRowOf(0, 280, 28, 5000), 5);
  assert.equal(centerRowOf(28_000, 280, 28, 5000), 1005);
  assert.equal(centerRowOf(0, 280, 28, 0), 0);
});

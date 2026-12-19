import assert from 'node:assert/strict';
import test from 'node:test';

import { DecodeError } from '../src/errors.ts';
import { restoreDelta32, restoreDelta64 } from '../src/restore/delta.ts';

test('32 位 delta 前缀和还原', () => {
  const values = new Int32Array([10, 1, 2, -3]);
  const restored = restoreDelta32(values, values.length, null);
  assert.deepEqual([...restored], [10, 11, 13, 10]);
});

test('null 位置写 0 且不更新基准', () => {
  const values = new Int32Array([5, 0, 2, 0, 3]);
  const validity = new Uint8Array([1, 0, 1, 0, 1]);
  const restored = restoreDelta32(values, values.length, validity);
  assert.deepEqual([...restored], [5, 0, 7, 0, 10]);
});

test('64 位 delta 在 2^53 内可还原', () => {
  const values = new BigInt64Array([1n, 2n, 3n]);
  const restored = restoreDelta64(values, values.length, null);
  assert.deepEqual([...restored], [1, 3, 6]);
});

test('64 位 delta 超过 2^53 判 PROTOCOL_ERROR', () => {
  const values = new BigInt64Array([2n ** 53n]);
  assert.throws(
    () => restoreDelta64(values, 1, null),
    (error: unknown) => error instanceof DecodeError && error.code === 'PROTOCOL_ERROR',
  );
});

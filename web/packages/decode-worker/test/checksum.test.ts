import assert from 'node:assert/strict';
import test from 'node:test';

import { crc32, crc32Parts, payloadPrefixBytes } from '../src/checksum.ts';

test('crc32 标准向量', () => {
  const bytes = new TextEncoder().encode('123456789');
  assert.equal(crc32(bytes), 0xcbf43926);
  assert.equal(crc32(new Uint8Array(0)), 0);
});

test('crc32Parts 与整体一致', () => {
  const left = new TextEncoder().encode('speedteam:');
  const right = new TextEncoder().encode('frame');
  const joined = new Uint8Array(left.length + right.length);
  joined.set(left);
  joined.set(right, left.length);
  assert.equal(crc32Parts(left, right), crc32(joined));
});

test('12 B 前缀小端布局', () => {
  const prefix = payloadPrefixBytes(0x0102030405060708n, 0x11223344);
  assert.equal(prefix.length, 12);
  assert.deepEqual([...prefix], [
    0x08, 0x07, 0x06, 0x05, 0x04, 0x03, 0x02, 0x01,
    0x44, 0x33, 0x22, 0x11,
  ]);
});

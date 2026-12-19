import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';

import { FrameStreamParser, ProtocolStreamError } from '../src/api/frameStream.ts';

const stream = new Uint8Array(readFileSync(new URL('./fixtures/stream.bin', import.meta.url)));

function buildFrame(frameType: number, frameIndex: number, payload: Uint8Array): Uint8Array {
  const out = new Uint8Array(48 + payload.length);
  const view = new DataView(out.buffer);
  out.set([0x53, 0x54, 0x52, 0x4d], 0);
  view.setUint16(4, 1, true);
  view.setUint16(6, frameType, true);
  view.setBigUint64(8, BigInt(frameIndex), true);
  view.setUint32(28, 12 + payload.length, true);
  view.setBigUint64(36, 0n, true);
  view.setUint32(44, payload.length, true);
  out.set(payload, 48);
  return out;
}

test('整段响应解出 SCHEMA / 2 DATA / END', () => {
  const frames = new FrameStreamParser().push(stream);
  assert.deepEqual(
    frames.map((frame) => frame.header.frameType),
    [1, 2, 2, 5],
  );
  assert.equal(frames[0].prefix?.schemaHash, 0x81e94ef2f08c383en);
  assert.ok(frames.every((frame) => frame.prefix !== null));
  assert.equal(frames[1].header.rowOffset, 0);
  assert.equal(frames[1].header.rowCount, 1000);
  assert.equal(frames[2].header.rowOffset, 1000);
});

test('1 字节切片也能解出完整帧序列（粘包/半包）', () => {
  const parser = new FrameStreamParser();
  const frames = [];
  for (let index = 0; index < stream.length; index += 1) {
    frames.push(...parser.push(stream.subarray(index, index + 1)));
  }
  assert.deepEqual(
    frames.map((frame) => frame.header.frameType),
    [1, 2, 2, 5],
  );
});

test('DATA frameIndex 不连续判 FRAME_ORDER_VIOLATION', () => {
  const first = buildFrame(2, 0, new Uint8Array([1, 2, 3]));
  const third = buildFrame(2, 2, new Uint8Array([4, 5, 6]));
  const combined = new Uint8Array(first.length + third.length);
  combined.set(first);
  combined.set(third, first.length);
  assert.throws(
    () => new FrameStreamParser().push(combined),
    (error: unknown) =>
      error instanceof ProtocolStreamError && error.code === 'FRAME_ORDER_VIOLATION',
  );
});

test('MAGIC 前的杂字节被丢弃并重新对齐', () => {
  const junk = new Uint8Array([0x00, 0xff, 0x11, 0x22]);
  const end = buildFrame(5, 0, new Uint8Array([7]));
  const combined = new Uint8Array(junk.length + end.length);
  combined.set(junk);
  combined.set(end, junk.length);
  const frames = new FrameStreamParser().push(combined);
  assert.equal(frames.length, 1);
  assert.equal(frames[0].header.frameType, 5);
});

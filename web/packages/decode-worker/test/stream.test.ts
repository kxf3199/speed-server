import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';

import { parseFrameHeader, parsePayloadPrefix, type FrameWireHeader, type PayloadWirePrefix } from '@speedteam/protocol-ts';

import { crc32Parts, payloadPrefixBytes } from '../src/checksum.ts';
import { FrameDecoder } from '../src/dispatch.ts';
import type { MainToWorker, WorkerToMain } from '../src/types.ts';

const stream = new Uint8Array(readFileSync(new URL('./fixtures/stream.bin', import.meta.url)));

interface RawFrame {
  header: FrameWireHeader;
  prefix: PayloadWirePrefix;
  payload: Uint8Array;
}

function readFrames(bytes: Uint8Array): RawFrame[] {
  const frames: RawFrame[] = [];
  let offset = 0;
  while (offset < bytes.length) {
    const view = new DataView(bytes.buffer, bytes.byteOffset + offset, bytes.length - offset);
    const header = parseFrameHeader(view, 0);
    const prefix = parsePayloadPrefix(view, 36);
    const bodyStart = offset + 36 + 12;
    frames.push({ header, prefix, payload: bytes.slice(bodyStart, offset + 36 + header.payloadLen) });
    offset += 36 + header.payloadLen;
  }
  return frames;
}

function toMessage(frame: RawFrame): MainToWorker {
  return {
    type: 'frame',
    header: frame.header,
    prefix: { schemaHash: frame.prefix.schemaHash, uncompressedLen: frame.prefix.uncompressedLen },
    payload: frame.payload.slice().buffer,
  };
}

function handleAll(frames: RawFrame[]): WorkerToMain[] {
  const decoder = new FrameDecoder();
  const events: WorkerToMain[] = [];
  for (const frame of frames) {
    events.push(...decoder.handle(toMessage(frame)));
  }
  return events;
}

test('整段流：SCHEMA → 2 DATA → END', () => {
  const frames = readFrames(stream);
  assert.deepEqual(
    frames.map((frame) => frame.header.frameType),
    [1, 2, 2, 5],
  );

  const events = handleAll(frames);
  assert.deepEqual(
    events.map((event) => event.type),
    ['schema-ready', 'frame-decoded', 'frame-decoded', 'end'],
  );

  const schema = events[0];
  assert.equal(schema.type, 'schema-ready');
  if (schema.type === 'schema-ready') {
    assert.deepEqual(
      schema.columns.map((column) => column.codec),
      ['delta', 'plain', 'dictionary'],
    );
    assert.deepEqual(
      schema.columns.map((column) => column.rule),
      ['r3', 'r4', 'r2'],
    );
  }

  const first = events[1];
  assert.equal(first.type, 'frame-decoded');
  if (first.type === 'frame-decoded') {
    assert.equal(first.rowOffset, 0);
    assert.equal(first.rowCount, 1000);
    assert.equal(first.frameKey.endsWith(':0:1000'), true);
    const id = first.columns[0];
    assert.equal(id.codec, 'delta');
    assert.ok(id.values instanceof Float64Array);
    if (id.values instanceof Float64Array) {
      assert.equal(id.values[0], 0);
      assert.equal(id.values[999], 999);
    }
    const name = first.columns[1];
    assert.equal(name.codec, 'plain');
    assert.ok(name.utf8);
    if (name.utf8) {
      const start = name.utf8.offsets[0];
      const end = name.utf8.offsets[1];
      assert.equal(new TextDecoder().decode(name.utf8.bytes.subarray(start, end)), 'name-0000000');
    }
    const region = first.columns[2];
    assert.equal(region.codec, 'dictionary');
    assert.ok(region.utf8);
    if (region.utf8) {
      const start = region.utf8.offsets[1];
      const end = region.utf8.offsets[2];
      assert.equal(new TextDecoder().decode(region.utf8.bytes.subarray(start, end)), 'region-1');
    }
  }

  const second = events[2];
  assert.equal(second.type, 'frame-decoded');
  if (second.type === 'frame-decoded') {
    assert.equal(second.rowOffset, 1000);
    assert.equal(second.rowCount, 4000);
    const id = second.columns[0];
    if (id.values instanceof Float64Array) {
      assert.equal(id.values[0], 1000);
      assert.equal(id.values[3999], 4999);
    }
  }

  const end = events[3];
  assert.equal(end.type, 'end');
  if (end.type === 'end') {
    assert.equal(end.reason, 'complete');
    assert.equal(end.rowsTotal, 5000);
  }
});

test('CRC 不符判 CHECKSUM_MISMATCH', () => {
  const frames = readFrames(stream);
  const decoder = new FrameDecoder();
  decoder.handle(toMessage(frames[0]));
  const message = toMessage(frames[1]);
  if (message.type !== 'frame') {
    throw new Error('expect frame message');
  }
  const payload = new Uint8Array(message.payload.slice(0));
  payload[0] ^= 0xff;
  const events = decoder.handle({ ...message, payload: payload.buffer });
  assert.equal(events[0]?.type, 'error');
  if (events[0]?.type === 'error') {
    assert.equal(events[0].code, 'CHECKSUM_MISMATCH');
  }
});

test('DATA 前缀 hash 与缓存不符判 SCHEMA_HASH_MISMATCH', () => {
  const frames = readFrames(stream);
  const decoder = new FrameDecoder();
  decoder.handle(toMessage(frames[0]));
  const dataFrame = frames[1];
  const schemaHash = 0xdeadbeefn;
  const prefix = payloadPrefixBytes(schemaHash, dataFrame.prefix.uncompressedLen);
  const crc32 = crc32Parts(prefix, dataFrame.payload);
  const events = decoder.handle({
    type: 'frame',
    header: { ...dataFrame.header, crc32 },
    prefix: { schemaHash, uncompressedLen: dataFrame.prefix.uncompressedLen },
    payload: dataFrame.payload.slice().buffer,
  });
  assert.equal(events[0]?.type, 'error');
  if (events[0]?.type === 'error') {
    assert.equal(events[0].code, 'SCHEMA_HASH_MISMATCH');
  }
});

test('保留帧（type >= 6）校验 CRC 后跳过', () => {
  const decoder = new FrameDecoder();
  const prefix = payloadPrefixBytes(1n, 3);
  const payload = new Uint8Array([1, 2, 3]);
  const crc32 = crc32Parts(prefix, payload);
  const events = decoder.handle({
    type: 'frame',
    header: {
      version: 1,
      frameType: 7,
      frameIndex: 0,
      rowOffset: 0,
      rowCount: 0,
      payloadLen: payload.length,
      crc32,
    },
    prefix: { schemaHash: 1n, uncompressedLen: 3 },
    payload: payload.buffer,
  });
  assert.deepEqual(events, []);
});

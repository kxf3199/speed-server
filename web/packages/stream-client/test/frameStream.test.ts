import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';

import { PAYLOAD_PREFIX_LEN } from '@speedteam/protocol-ts';
import { crc32Parts, payloadPrefixBytes } from '@speedteam/decode-worker';

import { FrameStreamParser } from '../src/frameStream.ts';

const response = new Uint8Array(
  readFileSync(new URL('./fixtures/golden_stream_response.bin', import.meta.url)),
);
const golden = JSON.parse(
  readFileSync(new URL('./fixtures/golden.json', import.meta.url), 'utf8'),
) as { schemaHashHex: string };

test('golden 响应解出 SCHEMA + DATA + END', () => {
  const frames = new FrameStreamParser().push(response);
  assert.equal(frames.length, 3);
  assert.deepEqual(
    frames.map((frame) => frame.header.frameType),
    [1, 2, 5],
  );
  assert.equal(frames[0].prefix?.schemaHash, BigInt(`0x${golden.schemaHashHex}`));
  assert.equal(frames[1].header.rowCount, 6);
  assert.equal(frames[1].header.frameIndex, 0, 'frame_index 必须从 0 起');
  assert.equal((frames[1].prefix?.uncompressedLen ?? 0) > 0, true);
  assert.equal(frames[2].prefix !== null, true);
});

test('payload_len 含 12B 前缀，CRC32 覆盖前缀 + 压缩体', () => {
  const frames = new FrameStreamParser().push(response);
  for (const frame of frames) {
    assert.equal(
      PAYLOAD_PREFIX_LEN + frame.payload.byteLength,
      frame.header.payloadLen,
      `frame ${frame.header.frameType} payload_len 应等于 12 B 前缀 + 压缩体`,
    );
    if (frame.prefix !== null) {
      const prefix = payloadPrefixBytes(
        frame.prefix.schemaHash,
        frame.prefix.uncompressedLen,
      );
      const actual = crc32Parts(prefix, new Uint8Array(frame.payload));
      assert.equal(actual, frame.header.crc32);
    }
  }
});

test('任意切分的半包/粘包都能还原同样的三帧', () => {
  for (let split = 0; split <= response.length; split += 1) {
    const parser = new FrameStreamParser();
    const frames = [
      ...parser.push(response.slice(0, split)),
      ...parser.push(response.slice(split)),
    ];
    assert.equal(frames.length, 3, `split=${split}`);
    assert.equal(frames[1].header.rowCount, 6);
    assert.equal(frames[1].payload.byteLength > 0, true);
  }
});

test('MAGIC 前有噪声时能重新对齐', () => {
  const noisy = new Uint8Array(response.length + 5);
  noisy.set([0x00, 0x53, 0x54, 0x00, 0x99], 0);
  noisy.set(response, 5);
  const frames = new FrameStreamParser().push(noisy);
  assert.equal(frames.length, 3);
});

test('响应内 frameIndex 跳号报 SCS-FRAME-006', () => {
  const corrupted = response.slice();
  // DATA 帧头从第 1 帧开始，frame_index 位于帧头 +8。
  const dataStart = 36 + new DataView(response.buffer, response.byteOffset).getUint32(28, true);
  corrupted[dataStart + 8] = 7;
  assert.throws(
    () => new FrameStreamParser().push(corrupted),
    (error: unknown) => (error as { code?: string }).code === 'SCS-FRAME-006',
  );
});

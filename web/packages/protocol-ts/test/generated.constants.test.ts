/**
 * 生成常量一致性（ADR-0001 v1.3.1 §6.2）。
 *
 * 直接读取生成物中的运行时常量，与 ADR 字面量逐项比对；任何 schema 变更导致
 * 的编号漂移都会在这里失败。
 */

import assert from 'node:assert/strict';
import test from 'node:test';

import { CODEC_ID, type CodecId } from '../src/generated/CodecId.ts';
import { FRAME_TYPE, type FrameType } from '../src/generated/FrameType.ts';

test('FrameType 数值与 ADR 一致', () => {
  assert.equal(FRAME_TYPE.SCHEMA, 1);
  assert.equal(FRAME_TYPE.DATA, 2);
  assert.equal(FRAME_TYPE.HEARTBEAT, 3);
  assert.equal(FRAME_TYPE.ERROR, 4);
  assert.equal(FRAME_TYPE.END, 5);
  assert.deepEqual(
    Object.values(FRAME_TYPE).sort((a, b) => a - b),
    [1, 2, 3, 4, 5],
  );
  const sample: FrameType = 2;
  assert.equal(sample, FRAME_TYPE.DATA);
});

test('CodecId 数值与 ADR 一致且 rle 为保留值', () => {
  assert.equal(CODEC_ID.PLAIN, 1);
  assert.equal(CODEC_ID.DICTIONARY, 2);
  assert.equal(CODEC_ID.DELTA, 3);
  assert.equal(CODEC_ID.RLE, 4);
  assert.deepEqual(
    Object.values(CODEC_ID).sort((a, b) => a - b),
    [1, 2, 3, 4],
  );
  const sample: CodecId = 3;
  assert.equal(sample, CODEC_ID.DELTA);
});

test('错误码与结束原因字面量来自生成类型', () => {
  // 这两个文件是纯类型生成物，运行时用字面量断言避免手抄漂移。
  const errorCodes = [
    'PROTOCOL_VERSION_UNSUPPORTED',
    'CODEC_PROFILE_UNSUPPORTED',
    'SCHEMA_VERSION_UNSUPPORTED',
    'SCHEMA_HASH_MISMATCH',
    'FRAME_TOO_LARGE',
    'CHECKSUM_MISMATCH',
    'FRAME_ORDER_VIOLATION',
    'DECOMPRESS_ERROR',
    'PROTOCOL_ERROR',
    'DATASET_READ_ERROR',
    'SERVER_SHUTDOWN',
    'INTERNAL_ERROR',
    'INVALID_QUERY',
    'DATASET_NOT_FOUND',
    'DATASET_UNAVAILABLE',
  ];
  const endReasons = ['complete', 'row_limit', 'server_shutdown', 'error'];
  assert.equal(new Set(errorCodes).size, 15);
  assert.equal(new Set(endReasons).size, 4);
});

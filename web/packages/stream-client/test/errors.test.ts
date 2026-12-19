import assert from 'node:assert/strict';
import test from 'node:test';

import {
  ERROR_CATALOG,
  SdkError,
  catalogSize,
  fromWireCode,
  isSdkErrorCode,
  toSdkError,
} from '../src/errors.ts';

test('ERROR_CATALOG 覆盖契约 §3.2（v0.9）的 30 个码', () => {
  assert.equal(catalogSize(), 30);
  assert.deepEqual(Object.keys(ERROR_CATALOG).sort(), [
    'SCS-DECODE-001',
    'SCS-DECODE-002',
    'SCS-DECODE-003',
    'SCS-DECODE-004',
    'SCS-DECODE-005',
    'SCS-FALLBACK-001',
    'SCS-FALLBACK-002',
    'SCS-FALLBACK-003',
    'SCS-FALLBACK-004',
    'SCS-FRAME-001',
    'SCS-FRAME-002',
    'SCS-FRAME-003',
    'SCS-FRAME-004',
    'SCS-FRAME-005',
    'SCS-FRAME-006',
    'SCS-FRAME-007',
    'SCS-NET-001',
    'SCS-NET-002',
    'SCS-NET-003',
    'SCS-NET-004',
    'SCS-NET-005',
    'SCS-NET-006',
    'SCS-SCHEMA-001',
    'SCS-SCHEMA-002',
    'SCS-SCHEMA-003',
    'SCS-SCHEMA-004',
    'SCS-SCHEMA-005',
    'SCS-SRV-001',
    'SCS-SRV-002',
    'SCS-SRV-003',
  ]);
  const prefixByLayer: Record<string, string> = {
    server: 'SCS-SRV',
    schema: 'SCS-SCHEMA',
    frame: 'SCS-FRAME',
    decode: 'SCS-DECODE',
    network: 'SCS-NET',
    fallback: 'SCS-FALLBACK',
  };
  for (const [code, meta] of Object.entries(ERROR_CATALOG)) {
    assert.ok(code.startsWith(prefixByLayer[meta.layer]), code);
    assert.equal(typeof meta.userMessage, 'string');
    assert.ok(meta.userMessage.length > 0);
  }
});

test('可重试错误集合（ADR v1.4：含连接中断）', () => {
  const retryable = Object.entries(ERROR_CATALOG)
    .filter(([, meta]) => meta.retryable)
    .map(([code]) => code)
    .sort();
  assert.deepEqual(retryable, [
    'SCS-DECODE-001',
    'SCS-FRAME-004',
    'SCS-FRAME-005',
    'SCS-NET-001',
    'SCS-NET-002',
    'SCS-NET-005',
  ]);
  // 非可重试：4xx 由运行时按状态码再过滤，协议/版本类硬失败。
  for (const code of [
    'SCS-SCHEMA-001',
    'SCS-SCHEMA-003',
    'SCS-FRAME-001',
    'SCS-FRAME-002',
    'SCS-NET-003',
    'SCS-NET-004',
    'SCS-NET-006',
  ] as const) {
    assert.equal(ERROR_CATALOG[code].retryable, false, code);
  }
});

test('wire 错误码映射到 SCS 目录', () => {
  assert.equal(fromWireCode('CHECKSUM_MISMATCH', 'bad crc').code, 'SCS-FRAME-005');
  assert.equal(fromWireCode('SCHEMA_VERSION_UNSUPPORTED', 'v9').code, 'SCS-SCHEMA-003');
  assert.equal(fromWireCode('SERVER_SHUTDOWN', 'bye').code, 'SCS-SRV-002');
  assert.equal(fromWireCode('UNKNOWN_THING', 'x').code, 'SCS-FALLBACK-003');
});

test('v0.6：004 固定为 codec profile，005 为列描述非法（号码不复用）', () => {
  assert.equal(ERROR_CATALOG['SCS-SCHEMA-004'].userMessage, '数据编码格式不支持，请升级后重试');
  assert.equal(ERROR_CATALOG['SCS-SCHEMA-005'].userMessage, '数据字段异常，请稍后重试');
  assert.equal(ERROR_CATALOG['SCS-SCHEMA-005'].retryable, false);
  assert.equal(ERROR_CATALOG['SCS-SCHEMA-005'].layer, 'schema');
  // 005 只能由 SDK 内部（列描述校验）产生，wire 上没有对应码。
  assert.equal(fromWireCode('CODEC_PROFILE_UNSUPPORTED', 'codec: 4').code, 'SCS-SCHEMA-004');
});

test('wire 15 个错误码逐一映射到 SCS 目录', () => {
  const expected: Record<string, string> = {
    PROTOCOL_VERSION_UNSUPPORTED: 'SCS-FRAME-002',
    CODEC_PROFILE_UNSUPPORTED: 'SCS-SCHEMA-004',
    SCHEMA_VERSION_UNSUPPORTED: 'SCS-SCHEMA-003',
    SCHEMA_HASH_MISMATCH: 'SCS-SCHEMA-001',
    FRAME_TOO_LARGE: 'SCS-FRAME-004',
    CHECKSUM_MISMATCH: 'SCS-FRAME-005',
    FRAME_ORDER_VIOLATION: 'SCS-FRAME-006',
    DECOMPRESS_ERROR: 'SCS-DECODE-001',
    PROTOCOL_ERROR: 'SCS-FRAME-001',
    DATASET_READ_ERROR: 'SCS-SRV-001',
    SERVER_SHUTDOWN: 'SCS-SRV-002',
    INTERNAL_ERROR: 'SCS-SRV-003',
    INVALID_QUERY: 'SCS-NET-002',
    DATASET_NOT_FOUND: 'SCS-NET-002',
    DATASET_UNAVAILABLE: 'SCS-NET-002',
  };
  for (const [wire, sdk] of Object.entries(expected)) {
    assert.equal(fromWireCode(wire, 'detail').code, sdk, wire);
  }
  assert.equal(Object.keys(expected).length, 15);
});

test('CODEC_PROFILE_UNSUPPORTED 映射 004 并带 codecId / codecProfileVersion', () => {
  // 客户端本地检出：codec 名字归一成 wire CodecId（rle → 4）。
  const codec = fromWireCode('CODEC_PROFILE_UNSUPPORTED', 'unsupported column codec: rle');
  assert.equal(codec.code, 'SCS-SCHEMA-004');
  assert.equal(codec.codecId, 4);
  assert.equal(codec.codecProfileVersion, undefined);

  const profile = fromWireCode('CODEC_PROFILE_UNSUPPORTED', 'unsupported codec_profile_version: 3');
  assert.equal(profile.code, 'SCS-SCHEMA-004');
  assert.equal(profile.codecProfileVersion, 3);
  assert.equal(profile.codecId, undefined);

  // Worker 事件里的结构化字段优先于 detail 文本。
  const structured = fromWireCode('CODEC_PROFILE_UNSUPPORTED', 'x', {
    codecId: 4,
    codecProfileVersion: 2,
  });
  assert.equal(structured.codecId, 4);
  assert.equal(structured.codecProfileVersion, 2);
});

test('toSdkError 保留 SdkError 与 AbortError 语义', () => {
  const original = new SdkError('SCS-SCHEMA-003', 'upgrade required');
  assert.equal(toSdkError(original), original);

  const aborted = toSdkError(new DOMException('aborted', 'AbortError'));
  assert.equal(aborted.code, 'SCS-NET-006');

  const unknown = toSdkError(new Error('boom'));
  assert.equal(unknown.code, 'SCS-FALLBACK-003');
  assert.equal(unknown.userMessage, '加载失败，请稍后重试');
});

test('isSdkErrorCode 只认目录内的码', () => {
  assert.equal(isSdkErrorCode('SCS-FRAME-001'), true);
  assert.equal(isSdkErrorCode('SCS-FRAME-999'), false);
});

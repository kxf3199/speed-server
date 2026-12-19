import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';

import { codecFromMetadata, parseSchemaPayload } from '../src/schemaParser.ts';

const schemaMessage = new Uint8Array(
  readFileSync(new URL('./fixtures/schema_msg.bin', import.meta.url)),
);
const statsJson = new Uint8Array(readFileSync(new URL('./fixtures/stats.json', import.meta.url)));

function buildPayload(stats: Uint8Array | null): Uint8Array {
  const statsLen = stats?.length ?? 0;
  const out = new Uint8Array(4 + schemaMessage.length + 4 + statsLen);
  const view = new DataView(out.buffer);
  view.setUint32(0, schemaMessage.length, true);
  out.set(schemaMessage, 4);
  view.setUint32(4 + schemaMessage.length, statsLen, true);
  if (stats) {
    out.set(stats, 8 + schemaMessage.length);
  }
  return out;
}

test('列 codec：仅 plain/dictionary/delta，rle 与未知值硬报错', () => {
  for (const name of ['plain', 'dictionary', 'delta']) {
    assert.equal(codecFromMetadata(new Map([['speedteam.codec', name]])), name);
  }
  for (const name of ['rle', 'bz2', '']) {
    assert.throws(
      () => codecFromMetadata(new Map([['speedteam.codec', name]])),
      (error: unknown) => (error as { code?: string }).code === 'CODEC_PROFILE_UNSUPPORTED',
      name,
    );
  }
  assert.throws(
    () => codecFromMetadata(new Map()),
    (error: unknown) => (error as { code?: string }).code === 'CODEC_PROFILE_UNSUPPORTED',
  );
});

test('解析 SCHEMA 载荷：列 codec / rule / stats', () => {
  const parsed = parseSchemaPayload(buildPayload(statsJson), '81e94ef2f08c383e');
  assert.equal(parsed.schemaVersion, 1);
  assert.equal(parsed.codecProfileVersion, 3);
  assert.deepEqual(
    parsed.columns.map((column) => column.name),
    ['id', 'name', 'region'],
  );
  assert.deepEqual(
    parsed.columns.map((column) => column.codec),
    ['delta', 'plain', 'dictionary'],
  );
  assert.deepEqual(
    parsed.columns.map((column) => column.rule),
    ['r3', 'r4', 'r2'],
  );
  assert.deepEqual(
    parsed.columns.map((column) => column.logicalType),
    ['int64', 'utf8', 'utf8'],
  );
  assert.equal(parsed.columns[0].stats?.sampleRows, 2000);
  assert.ok(Math.abs((parsed.columns[2].stats?.ndvRatio ?? 1) - 0.0025) < 1e-9);
});

test('stats_len = 0 时仍可解析，rule 与 stats 缺省', () => {
  const parsed = parseSchemaPayload(buildPayload(null), '81e94ef2f08c383e');
  assert.equal(parsed.columns.length, 3);
  for (const column of parsed.columns) {
    assert.equal(column.stats, undefined);
    assert.equal(column.rule, undefined);
  }
});

test('schema message 段被原样保留，供逐帧拼接', () => {
  const parsed = parseSchemaPayload(buildPayload(statsJson), '81e94ef2f08c383e');
  assert.deepEqual([...parsed.schemaMessage], [...schemaMessage]);
});

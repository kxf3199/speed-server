import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';

import { parsePayloadPrefix, parseFrameHeader } from '@speedteam/protocol-ts';
import { inflateZstd } from '@speedteam/decode-worker';

import {
  SUPPORTED_SCHEMA_VERSIONS,
  getSchemaCache,
  loadSchema,
  schemaFromReady,
} from '../src/index.ts';
import { toArrayBuffer } from './helpers.ts';

const schemaFrame = new Uint8Array(
  readFileSync(new URL('./fixtures/golden_schema_frame.bin', import.meta.url)),
);
const golden = JSON.parse(
  readFileSync(new URL('./fixtures/golden.json', import.meta.url), 'utf8'),
) as { schemaHashHex: string };

function schemaBody(): Uint8Array {
  const view = new DataView(schemaFrame.buffer, schemaFrame.byteOffset, schemaFrame.byteLength);
  const header = parseFrameHeader(view, 0);
  const prefix = parsePayloadPrefix(view, 36);
  const compressed = schemaFrame.slice(48, 36 + header.payloadLen);
  return inflateZstd(compressed, prefix.uncompressedLen);
}

test('SUPPORTED_SCHEMA_VERSIONS 只保留 [1]', () => {
  assert.deepEqual(SUPPORTED_SCHEMA_VERSIONS, [1]);
});

test('loadSchema 解析列与缓存', async () => {
  const cache = getSchemaCache();
  cache.clear();
  const schema = await loadSchema({
    schemaBytes: toArrayBuffer(schemaBody()),
    schemaHash: golden.schemaHashHex,
    cache,
  });
  assert.equal(schema.schemaHash, golden.schemaHashHex);
  assert.equal(schema.schemaVersion, 1);
  assert.deepEqual(
    schema.columns.map((column) => column.name),
    ['id', 'region', 'amount'],
  );
  assert.deepEqual(
    schema.columns.map((column) => column.codec),
    ['delta', 'dictionary', 'plain'],
  );
  assert.equal(cache.size, 1);
  // 二次读取命中缓存。
  assert.equal(await loadSchema({ schemaBytes: new ArrayBuffer(0), schemaHash: golden.schemaHashHex, cache }), schema);
});

test('未知 schema_version 硬失败 SCS-SCHEMA-003', () => {
  assert.throws(
    () =>
      schemaFromReady({
        schemaHash: 'deadbeef',
        schemaVersion: 2,
        columns: [],
      }),
    (error: unknown) => (error as { code?: string }).code === 'SCS-SCHEMA-003',
  );
});

test('无法解析的 schema 载荷报 SCS-SCHEMA-002', async () => {
  await assert.rejects(
    loadSchema({ schemaBytes: toArrayBuffer(new Uint8Array([1, 2, 3])), schemaHash: 'x' }),
    (error: unknown) => (error as { code?: string }).code === 'SCS-SCHEMA-002',
  );
});

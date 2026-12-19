import assert from 'node:assert/strict';
import test from 'node:test';

import { formatCell, isNullCell } from '../src/columnView.ts';
import type { ColumnView } from '../src/types.ts';

function column(overrides: Partial<ColumnView>): ColumnView {
  return {
    name: 'c',
    logicalType: 'int64',
    codec: 'plain',
    values: null,
    ...overrides,
  };
}

test('utf8 视图按 offsets 切片', () => {
  const text = new TextEncoder().encode('alphabeta');
  const view = column({
    logicalType: 'utf8',
    codec: 'dictionary',
    utf8: { offsets: new Int32Array([0, 5, 10]), bytes: text },
  });
  assert.equal(formatCell(view, 0), 'alpha');
  assert.equal(formatCell(view, 1), 'beta');
});

test('null 单元格返回空串', () => {
  const view = column({ values: new Float64Array([1, 2]), validity: new Uint8Array([1, 0]) });
  assert.equal(isNullCell(view, 0), false);
  assert.equal(isNullCell(view, 1), true);
  assert.equal(formatCell(view, 1), '');
  assert.equal(formatCell(view, 0), '1');
});

test('BigInt64 列转字符串（delta 还原后应走 Float64）', () => {
  const view = column({ values: new BigInt64Array([1n, 2n]) });
  assert.equal(formatCell(view, 1), '2');
});

test('bool 视图逐值输出 true/false', () => {
  const view = column({ logicalType: 'bool', values: new Uint8Array([0, 1]) });
  assert.equal(formatCell(view, 0), 'false');
  assert.equal(formatCell(view, 1), 'true');
});

test('decimal128 raw 缓冲按 scale 格式化', () => {
  const buffer = new ArrayBuffer(16);
  new DataView(buffer).setBigInt64(0, 12345n, true);
  const view = column({
    logicalType: 'decimal128',
    typeMeta: { precision: 10, scale: 2 },
    raw: { buffers: [buffer] },
  });
  assert.equal(formatCell(view, 0), '123.45');
});

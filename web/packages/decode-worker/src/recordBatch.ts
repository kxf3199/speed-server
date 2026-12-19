/**
 * 帧独立组装（ADR-0001 v1.3.1 §5.4 实现 A）。
 *
 * 每帧都以「缓存的 schema message + 本帧消息」解析出独立 `Table`，
 * 解码后立即把字典列物化为 `utf8` 视图、把 delta 列前缀和还原为 `Float64Array`，
 * 帧本身不再持有字典引用。
 */

import type { Table, Vector } from 'apache-arrow';

import { DecodeError } from './errors.ts';
import type { DecodedColumnWire, ParsedSchema } from './types.ts';
import { restoreDelta32, restoreDelta64 } from './restore/delta.ts';
import type { ColumnView, LogicalType } from '@speedteam/protocol-ts';

type AnyTyped =
  | Int8Array
  | Int16Array
  | Int32Array
  | Uint8Array
  | Uint16Array
  | Uint32Array
  | Float32Array
  | Float64Array
  | BigInt64Array
  | BigUint64Array;

interface ArrowDataLike {
  length: number;
  offset: number;
  nullCount: number;
  nullBitmap: Uint8Array;
  values?: unknown;
  valueOffsets?: unknown;
  dictionary?: Vector;
}

export interface BuildColumnsResult {
  columns: DecodedColumnWire[];
  restoreMs: number;
}

function copyTyped<T extends AnyTyped>(source: T, rows: number): T {
  return source.subarray(0, rows).slice() as T;
}

function readValidity(data: ArrowDataLike, rows: number): Uint8Array | null {
  if (data.nullCount === 0 || data.nullBitmap.length === 0) {
    return null;
  }
  const out = new Uint8Array(rows);
  for (let index = 0; index < rows; index += 1) {
    out[index] = (data.nullBitmap[index >> 3] >>> (index & 7)) & 1;
  }
  return out;
}

function utf8View(data: ArrowDataLike, rows: number): { offsets: Int32Array; bytes: Uint8Array } {
  const offsets = data.valueOffsets;
  const bytes = data.values;
  if (!(offsets instanceof Int32Array) || !(bytes instanceof Uint8Array)) {
    throw new DecodeError('PROTOCOL_ERROR', 'utf8 column is missing offsets/bytes', false);
  }
  const base = offsets[0];
  const outOffsets = new Int32Array(rows + 1);
  for (let index = 0; index <= rows; index += 1) {
    outOffsets[index] = offsets[index] - base;
  }
  return { offsets: outOffsets, bytes: bytes.slice(base, offsets[rows]) };
}

function isDictionaryIndices(
  value: unknown,
): value is Int8Array | Int16Array | Int32Array | Uint8Array | Uint16Array {
  return (
    value instanceof Int8Array ||
    value instanceof Int16Array ||
    value instanceof Int32Array ||
    value instanceof Uint8Array ||
    value instanceof Uint16Array
  );
}

function materializeDictionary(
  data: ArrowDataLike,
  rows: number,
  validity: Uint8Array | null,
): { utf8?: { offsets: Int32Array; bytes: Uint8Array }; values: ColumnView['values'] } {
  const indices = data.values;
  const dictionary = data.dictionary;
  // profile v3：字典键宽按基数选 Int8/Int16/Int32（原生 Arrow），三档都要能物化。
  if (!isDictionaryIndices(indices) || dictionary === undefined) {
    throw new DecodeError('PROTOCOL_ERROR', 'dictionary column is missing indices', false);
  }
  const dictionaryData = dictionary.data[0] as unknown as ArrowDataLike;
  const dictionaryValues = dictionaryData.values;
  const dictionaryOffsets = dictionaryData.valueOffsets;

  if (dictionaryValues instanceof Uint8Array && dictionaryOffsets instanceof Int32Array) {
    const offsets = new Int32Array(rows + 1);
    let total = 0;
    for (let index = 0; index < rows; index += 1) {
      const isNull = validity !== null && validity[index] === 0;
      if (!isNull) {
        const dictIndex = indices[index];
        if (dictIndex < 0 || dictIndex >= dictionary.length) {
          throw new DecodeError('PROTOCOL_ERROR', `dictionary index out of range: ${dictIndex}`, false);
        }
        total += dictionaryOffsets[dictIndex + 1] - dictionaryOffsets[dictIndex];
      }
      offsets[index + 1] = total;
    }
    const bytes = new Uint8Array(total);
    for (let index = 0; index < rows; index += 1) {
      if (validity !== null && validity[index] === 0) {
        continue;
      }
      const dictIndex = indices[index];
      const start = dictionaryOffsets[dictIndex];
      const end = dictionaryOffsets[dictIndex + 1];
      bytes.set(dictionaryValues.subarray(start, end), offsets[index]);
    }
    return { utf8: { offsets, bytes }, values: null };
  }

  // 非 Utf8 字典：按字典值逐行展开为 Float64Array（本期数据集不出现）。
  const expanded = new Float64Array(rows);
  for (let index = 0; index < rows; index += 1) {
    if (validity !== null && validity[index] === 0) {
      continue;
    }
    const value = dictionary.get(indices[index]);
    expanded[index] = typeof value === 'bigint' ? Number(value) : Number(value);
  }
  return { values: expanded };
}

function rawBuffers(data: ArrowDataLike): ArrayBuffer[] {
  const buffers: ArrayBuffer[] = [];
  if (data.values instanceof Uint8Array) {
    buffers.push(data.values.slice().buffer as ArrayBuffer);
  }
  if (data.valueOffsets instanceof Int32Array) {
    buffers.push(data.valueOffsets.slice().buffer as ArrayBuffer);
  }
  return buffers;
}

function boolValues(data: ArrowDataLike, rows: number): Uint8Array {
  const bits = data.values;
  if (!(bits instanceof Uint8Array)) {
    throw new DecodeError('PROTOCOL_ERROR', 'bool column is missing bitmap', false);
  }
  const out = new Uint8Array(rows);
  for (let index = 0; index < rows; index += 1) {
    out[index] = (bits[index >> 3] >>> (index & 7)) & 1;
  }
  return out;
}

interface FixedWidthCopy {
  values: AnyTyped | null;
}

function fixedWidthValues(data: ArrowDataLike, rows: number, logicalType: LogicalType): FixedWidthCopy {
  const values = data.values;
  switch (logicalType) {
    case 'int8':
      return { values: values instanceof Int8Array ? copyTyped(values, rows) : null };
    case 'int16':
      return { values: values instanceof Int16Array ? copyTyped(values, rows) : null };
    case 'int32':
    case 'date32':
    case 'time32':
      return { values: values instanceof Int32Array ? copyTyped(values, rows) : null };
    case 'int64':
    case 'date64':
    case 'time64':
    case 'timestamp':
      return { values: values instanceof BigInt64Array ? copyTyped(values, rows) : null };
    case 'uint8':
      return { values: values instanceof Uint8Array ? copyTyped(values, rows) : null };
    case 'uint16':
      return { values: values instanceof Uint16Array ? copyTyped(values, rows) : null };
    case 'uint32':
      return { values: values instanceof Uint32Array ? copyTyped(values, rows) : null };
    case 'uint64':
      return { values: values instanceof BigUint64Array ? copyTyped(values, rows) : null };
    case 'float32':
      return { values: values instanceof Float32Array ? copyTyped(values, rows) : null };
    case 'float64':
      return { values: values instanceof Float64Array ? copyTyped(values, rows) : null };
    default:
      return { values: null };
  }
}

/** 把一帧 `Table` 转成可 transfer 的列视图。 */
export function buildColumns(
  table: Table,
  schema: ParsedSchema,
  rows: number,
): BuildColumnsResult {
  if (table.numCols !== schema.columns.length) {
    throw new DecodeError(
      'PROTOCOL_ERROR',
      `column count mismatch: table=${table.numCols}, schema=${schema.columns.length}`,
      false,
    );
  }
  const startedAt = performance.now();
  const columns: DecodedColumnWire[] = [];

  for (let index = 0; index < schema.columns.length; index += 1) {
    const meta = schema.columns[index];
    const vector = table.getChildAt(index);
    if (vector === null) {
      throw new DecodeError('PROTOCOL_ERROR', `missing column: ${meta.name}`, false);
    }
    const data = vector.data[0] as unknown as ArrowDataLike;
    const validity = readValidity(data, rows);
    const base: DecodedColumnWire = {
      name: meta.name,
      logicalType: meta.logicalType,
      typeMeta: meta.typeMeta,
      codec: meta.codec,
      values: null,
      validity,
    };

    if (meta.codec === 'delta') {
      const values = data.values;
      if (values instanceof BigInt64Array) {
        base.values = restoreDelta64(values, rows, validity);
      } else if (values instanceof Int32Array) {
        base.values = restoreDelta32(values, rows, validity);
      } else {
        throw new DecodeError(
          'PROTOCOL_ERROR',
          `delta column must be fixed-width integer: ${meta.name}`,
          false,
        );
      }
      columns.push(base);
      continue;
    }

    if (meta.codec === 'dictionary') {
      const materialized = materializeDictionary(data, rows, validity);
      base.values = materialized.values;
      if (materialized.utf8) {
        base.utf8 = materialized.utf8;
      }
      columns.push(base);
      continue;
    }

    switch (meta.logicalType) {
      case 'utf8':
        base.utf8 = utf8View(data, rows);
        break;
      case 'bool':
        base.values = boolValues(data, rows);
        break;
      case 'float16':
      case 'decimal128':
      case 'decimal256':
      case 'binary':
        base.raw = { buffers: rawBuffers(data) };
        break;
      default: {
        const fixed = fixedWidthValues(data, rows, meta.logicalType);
        base.values = fixed.values;
        if (fixed.values === null) {
          base.raw = { buffers: rawBuffers(data) };
        }
        break;
      }
    }

    columns.push(base);
  }

  return { columns, restoreMs: performance.now() - startedAt };
}

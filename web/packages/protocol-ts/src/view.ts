/**
 * 表格视图类型（ADR-0001 v1.3.1 §5.3）与 schema-ready 列描述。
 *
 * 这些类型只描述 Worker → 主线程的结构，不产生运行时依赖。
 */

import type { CodecId } from './generated/CodecId';

/** 逻辑类型（由物理承载推导，不在 schema 里存字符串）。 */
export type LogicalType =
  | 'int8'
  | 'int16'
  | 'int32'
  | 'int64'
  | 'uint8'
  | 'uint16'
  | 'uint32'
  | 'uint64'
  | 'float16'
  | 'float32'
  | 'float64'
  | 'bool'
  | 'utf8'
  | 'binary'
  | 'date32'
  | 'date64'
  | 'time32'
  | 'time64'
  | 'timestamp'
  | 'decimal128'
  | 'decimal256';

export interface LogicalTypeMeta {
  unit?: 's' | 'ms' | 'us' | 'ns';
  precision?: number;
  scale?: number;
}

/** `frameKey = schemaHash.toString(16)`。 */
export type FrameKey = string;

export function makeFrameKey(schemaHash: bigint): FrameKey {
  return schemaHash.toString(16);
}

/** codec 规则编号，与 stats.rule 一致。 */
export type CodecRule = 'r1' | 'r2' | 'r3' | 'r4';

export interface SchemaColumnStats {
  ndvRatio: number;
  monotonicRatio: number;
  runRatio: number;
  sampleRows: number;
}

/** schema-ready 单列描述：codec / rule / stats 与逻辑类型。 */
export interface SchemaReadyColumn {
  index: number;
  name: string;
  codec: CodecId;
  rule?: CodecRule;
  logicalType: LogicalType;
  typeMeta?: LogicalTypeMeta;
  stats?: SchemaColumnStats;
}

/** 主线程拿到的列视图；dictionary 列应物化为同长度数组。 */
export interface ColumnView {
  name: string;
  logicalType: LogicalType;
  typeMeta?: LogicalTypeMeta;
  values:
    | Int8Array
    | Int16Array
    | Int32Array
    | BigInt64Array
    | Uint8Array
    | Uint16Array
    | Uint32Array
    | BigUint64Array
    | Float32Array
    | Float64Array
    | Uint8Array[]
    | null;
  /** 1 = 有效，0 = null；长度必须与 values 一致。 */
  validity?: Uint8Array | null;
}

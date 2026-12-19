/**
 * SCHEMA 载荷解析：`[4B schema_msg_len][schema message][4B stats_len][stats JSON]`
 * （ADR-0001 v1.3.1 §3.4）。
 *
 * stats 不参与 hash、允许 `stats_len = 0`；缺省时 `rule` 与 `stats` 都不产出，
 * UI 显示「未采样」，解码不依赖 `rule`。
 */

import { type DataType, Dictionary, TimeUnit } from 'apache-arrow';

import { DecodeError } from './errors.ts';
import { parseArrowSchema } from './messages.ts';
import type { ParsedColumn, ParsedSchema } from './types.ts';
import type {
  CodecName,
  CodecRule,
  LogicalType,
  LogicalTypeMeta,
  SchemaColumnStats,
} from '@speedteam/protocol-ts';
import { codecIdFromName, codecNameFromId } from '@speedteam/protocol-ts';

interface StatsColumnWire {
  column_index: number;
  ndv_ratio: number;
  monotonic_ratio: number;
  run_ratio: number;
  rule: string;
  sample_rows: number;
}

interface StatsWire {
  stats_version?: number;
  columns?: StatsColumnWire[];
}

const RULES: readonly CodecRule[] = ['r1', 'r2', 'r3', 'r4'];

function readU32(bytes: Uint8Array, offset: number): number {
  if (offset + 4 > bytes.length) {
    throw new DecodeError('PROTOCOL_ERROR', 'schema payload is truncated', false);
  }
  return new DataView(bytes.buffer, bytes.byteOffset + offset, 4).getUint32(0, true);
}

export interface SplitSchemaPayload {
  schemaMessage: Uint8Array;
  stats: StatsWire | null;
}

/** 拆出 schema message 与 stats 段；`stats_len = 0` 记为 `null`。 */
export function splitSchemaPayload(body: Uint8Array): SplitSchemaPayload {
  const schemaLen = readU32(body, 0);
  const schemaEnd = 4 + schemaLen;
  if (schemaEnd + 4 > body.length) {
    throw new DecodeError('PROTOCOL_ERROR', 'schema message length is inconsistent', false);
  }
  const schemaMessage = body.subarray(4, schemaEnd);
  const statsLen = readU32(body, schemaEnd);
  if (schemaEnd + 4 + statsLen > body.length) {
    throw new DecodeError('PROTOCOL_ERROR', 'stats length is inconsistent', false);
  }
  if (statsLen === 0) {
    return { schemaMessage, stats: null };
  }
  const statsBytes = body.subarray(schemaEnd + 4, schemaEnd + 4 + statsLen);
  let stats: StatsWire;
  try {
    stats = JSON.parse(new TextDecoder().decode(statsBytes)) as StatsWire;
  } catch {
    throw new DecodeError('PROTOCOL_ERROR', 'stats json is not valid utf-8 json', false);
  }
  return { schemaMessage, stats };
}

function metadataValue(
  metadata: Map<string, string> | undefined,
  key: string,
): string | undefined {
  return metadata?.get(key);
}

/** 列 metadata → codec；rle（4）与任何未知值硬报错，不按 plain 降级。 */
export function codecFromMetadata(metadata: Map<string, string> | undefined): CodecName {
  const codec = metadataValue(metadata, 'speedteam.codec');
  if (codec === undefined) {
    throw new DecodeError(
      'CODEC_PROFILE_UNSUPPORTED',
      'unsupported column codec: <missing>',
      false,
      { codecId: '<missing>' },
    );
  }
  try {
    return codecNameFromId(codecIdFromName(codec));
  } catch {
    throw new DecodeError(
      'CODEC_PROFILE_UNSUPPORTED',
      `unsupported column codec: ${codec}`,
      false,
      // 客户端本地检出：带命中列的 codec 取值（数值或名字，SDK 侧归一到 CodecId）。
      { codecId: codec },
    );
  }
}

function unitOf(unit: TimeUnit | undefined): 's' | 'ms' | 'us' | 'ns' {
  switch (unit) {
    case TimeUnit.SECOND:
      return 's';
    case TimeUnit.MILLISECOND:
      return 'ms';
    case TimeUnit.MICROSECOND:
      return 'us';
    default:
      return 'ns';
  }
}

function intLogicalType(type: DataType): LogicalType {
  const text = type.toString();
  const width = Number.parseInt(text.replace(/\D+/g, ''), 10);
  const unsigned = text.startsWith('Uint');
  const suffix = `${width}` as '8' | '16' | '32' | '64';
  return `${unsigned ? 'uint' : 'int'}${suffix}` as LogicalType;
}

interface DecimalLike {
  bitWidth?: number;
  precision?: number;
  scale?: number;
}

/** 物理类型 → 逻辑类型（dictionary 取 value type）。 */
export function logicalTypeOf(type: DataType): {
  logicalType: LogicalType;
  typeMeta?: LogicalTypeMeta;
} {
  if (type instanceof Dictionary) {
    return logicalTypeOf(type.dictionary);
  }

  const text = type.toString();
  if (text === 'Bool') {
    return { logicalType: 'bool' };
  }
  if (text === 'Float16') {
    return { logicalType: 'float16' };
  }
  if (text === 'Float32') {
    return { logicalType: 'float32' };
  }
  if (text === 'Float64') {
    return { logicalType: 'float64' };
  }
  if (text === 'Utf8') {
    return { logicalType: 'utf8' };
  }
  if (text === 'LargeUtf8') {
    return { logicalType: 'utf8' };
  }
  if (text === 'Binary' || text === 'LargeBinary') {
    return { logicalType: 'binary' };
  }
  if (text.startsWith('Decimal')) {
    const decimal = type as unknown as DecimalLike;
    return {
      logicalType: decimal.bitWidth === 256 ? 'decimal256' : 'decimal128',
      typeMeta: { precision: decimal.precision, scale: decimal.scale },
    };
  }
  if (text.startsWith('Date')) {
    return { logicalType: text.startsWith('Date64') ? 'date64' : 'date32' };
  }
  if (text.startsWith('Time')) {
    const time = type as unknown as { unit: TimeUnit };
    return {
      logicalType: text.startsWith('Time32') ? 'time32' : 'time64',
      typeMeta: { unit: unitOf(time.unit) },
    };
  }
  if (text.startsWith('Timestamp')) {
    const timestamp = type as unknown as { unit: TimeUnit };
    return { logicalType: 'timestamp', typeMeta: { unit: unitOf(timestamp.unit) } };
  }
  if (text.startsWith('Int') || text.startsWith('Uint')) {
    return { logicalType: intLogicalType(type) };
  }
  return { logicalType: 'binary' };
}

function mapStats(stats: StatsWire | null): Map<number, SchemaColumnStats & { rule?: CodecRule }> {
  const out = new Map<number, SchemaColumnStats & { rule?: CodecRule }>();
  for (const column of stats?.columns ?? []) {
    const rule = RULES.includes(column.rule as CodecRule) ? (column.rule as CodecRule) : undefined;
    out.set(column.column_index, {
      ndvRatio: column.ndv_ratio,
      monotonicRatio: column.monotonic_ratio,
      runRatio: column.run_ratio,
      sampleRows: column.sample_rows,
      rule,
    });
  }
  return out;
}

export function parseSchemaPayload(body: Uint8Array, hashHex: string): ParsedSchema {
  const { schemaMessage, stats } = splitSchemaPayload(body);
  const schema = parseArrowSchema(schemaMessage);

  const profileRaw = metadataValue(schema.metadata, 'speedteam.codec_profile_version');
  const codecProfileVersion = Number(profileRaw);
  if (!Number.isInteger(codecProfileVersion) || codecProfileVersion !== 3) {
    throw new DecodeError(
      'CODEC_PROFILE_UNSUPPORTED',
      `unsupported codec_profile_version: ${profileRaw ?? '<missing>'}`,
      false,
      Number.isFinite(codecProfileVersion) ? { codecProfileVersion } : {},
    );
  }

  const versionRaw = metadataValue(schema.metadata, 'speedteam.schema_version');
  const schemaVersion = Number(versionRaw);
  if (!Number.isInteger(schemaVersion) || schemaVersion < 0) {
    throw new DecodeError(
      'PROTOCOL_ERROR',
      `invalid speedteam.schema_version: ${versionRaw ?? '<missing>'}`,
      false,
    );
  }

  const byIndex = mapStats(stats);
  const columns: ParsedColumn[] = schema.fields.map((field, index) => {
    const { logicalType, typeMeta } = logicalTypeOf(field.type);
    const statsEntry = byIndex.get(index);
    const rule = statsEntry?.rule;
    return {
      index,
      name: field.name,
      codec: codecFromMetadata(field.metadata),
      logicalType,
      typeMeta,
      rule,
      stats: statsEntry
        ? {
            ndvRatio: statsEntry.ndvRatio,
            monotonicRatio: statsEntry.monotonicRatio,
            runRatio: statsEntry.runRatio,
            sampleRows: statsEntry.sampleRows,
          }
        : undefined,
    };
  });

  return {
    hashHex,
    schemaVersion,
    codecProfileVersion,
    schemaMessage,
    columns,
  };
}

/**
 * schema 运行期解析与缓存（契约 §4.7）。
 *
 * 客户端不重算 hash、不做静态列类型生成；`schemaBytes` 为 SCHEMA 帧解压后的载荷
 * （`[4B len][schema message][4B stats_len][stats]`），与 Worker 的解析入口一致。
 */

import type { SchemaReadyColumn } from '@speedteam/protocol-ts';
import { DecodeError, parseSchemaPayload } from '@speedteam/decode-worker';

import { SdkError } from './errors.ts';

/**
 * 首期只支持当前 schema 版本，不做 N-1 双解析路径（契约 §7.3）。
 * 版本不匹配必须硬失败（SCS-SCHEMA-003），不降级、不渲染半截数据。
 */
export const SUPPORTED_SCHEMA_VERSIONS: readonly number[] = [1];

export interface CachedSchema {
  schemaVersion: number;
  /** 8 B hash 的十六进制（不补零，与 frameKey 前缀一致）。 */
  schemaHash: string;
  columns: ReadonlyArray<SchemaReadyColumn>;
}

export interface SchemaCache {
  get(schemaHash: string): CachedSchema | undefined;
  set(schema: CachedSchema): void;
  clear(): void;
  readonly size: number;
}

class LruSchemaCache implements SchemaCache {
  private readonly capacity: number;
  private readonly entries = new Map<string, CachedSchema>();

  constructor(capacity = 8) {
    this.capacity = capacity;
  }

  get(schemaHash: string): CachedSchema | undefined {
    const found = this.entries.get(schemaHash);
    if (found !== undefined) {
      // 触碰即刷新 LRU 顺序。
      this.entries.delete(schemaHash);
      this.entries.set(schemaHash, found);
    }
    return found;
  }

  set(schema: CachedSchema): void {
    this.entries.delete(schema.schemaHash);
    this.entries.set(schema.schemaHash, schema);
    while (this.entries.size > this.capacity) {
      const oldest = this.entries.keys().next().value;
      if (oldest === undefined) {
        break;
      }
      this.entries.delete(oldest);
    }
  }

  clear(): void {
    this.entries.clear();
  }

  get size(): number {
    return this.entries.size;
  }
}

let processCache: SchemaCache | null = null;

/** 进程内 LRU，默认容量 8（契约 §4.7）。 */
export function getSchemaCache(): SchemaCache {
  if (processCache === null) {
    processCache = new LruSchemaCache(8);
  }
  return processCache;
}

export interface LoadSchemaInput {
  schemaBytes: ArrayBuffer;
  /** 8 B，16 进制；客户端不重算、只做不透明比较。 */
  schemaHash: string;
  cache?: SchemaCache;
}

export async function loadSchema(input: LoadSchemaInput): Promise<CachedSchema> {
  const cache = input.cache ?? getSchemaCache();
  const cached = cache.get(input.schemaHash);
  if (cached !== undefined) {
    return cached;
  }

  let parsed;
  try {
    parsed = parseSchemaPayload(new Uint8Array(input.schemaBytes), input.schemaHash);
  } catch (error) {
    if (error instanceof DecodeError) {
      const code = error.code === 'CODEC_PROFILE_UNSUPPORTED' ? 'SCS-SCHEMA-003' : 'SCS-SCHEMA-002';
      throw new SdkError(code, error.message, { schemaVersion: undefined }, error);
    }
    throw new SdkError('SCS-SCHEMA-002', 'schema payload cannot be parsed', {}, error);
  }

  if (!SUPPORTED_SCHEMA_VERSIONS.includes(parsed.schemaVersion)) {
    const error = new SdkError(
      'SCS-SCHEMA-003',
      `schema_version ${parsed.schemaVersion} not in [${SUPPORTED_SCHEMA_VERSIONS.join(',')}]`,
      { schemaVersion: parsed.schemaVersion },
    );
    // 硬失败：不写缓存，避免半截数据被复用。
    throw error;
  }

  const schema: CachedSchema = {
    schemaVersion: parsed.schemaVersion,
    schemaHash: input.schemaHash,
    columns: parsed.columns,
  };
  cache.set(schema);
  return schema;
}

/** 由 Worker `schema-ready` 事件构造缓存条目（同时做版本硬校验）。 */
export function schemaFromReady(event: {
  schemaHash: string;
  schemaVersion: number;
  columns: ReadonlyArray<SchemaReadyColumn>;
}): CachedSchema {
  if (!SUPPORTED_SCHEMA_VERSIONS.includes(event.schemaVersion)) {
    throw new SdkError(
      'SCS-SCHEMA-003',
      `schema_version ${event.schemaVersion} not supported by this client`,
      { schemaVersion: event.schemaVersion },
    );
  }
  return {
    schemaVersion: event.schemaVersion,
    schemaHash: event.schemaHash,
    columns: event.columns,
  };
}

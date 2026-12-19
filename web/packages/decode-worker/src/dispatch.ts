/**
 * 帧分发：CRC32 → Zstd 解压 → 按帧类型处理（ADR-0001 v1.3.1 §5.3）。
 *
 * 主线程只解 36 B 帧头与 12 B 前缀；所有重活都在这里。
 */

import { makeFrameKey, type EndBody, type ErrorBody, type FrameWireHeader } from '@speedteam/protocol-ts';

import { crc32Parts, payloadPrefixBytes } from './checksum.ts';
import { DecodeError } from './errors.ts';
import { inflateZstd } from './inflate.ts';
import { parseArrowTable } from './messages.ts';
import { buildColumns } from './recordBatch.ts';
import { parseSchemaPayload } from './schemaParser.ts';
import type { MainToWorker, ParsedSchema, WorkerToMain } from './types.ts';

const FRAME_SCHEMA = 1;
const FRAME_DATA = 2;
const FRAME_HEARTBEAT = 3;
const FRAME_ERROR = 4;
const FRAME_END = 5;
const FRAME_HEADER_LEN = 36;

function decodeJson<T>(body: Uint8Array, what: string): T {
  try {
    return JSON.parse(new TextDecoder().decode(body)) as T;
  } catch {
    throw new DecodeError('PROTOCOL_ERROR', `${what} payload is not valid json`, false);
  }
}

export class FrameDecoder {
  private readonly schemas = new Map<string, ParsedSchema>();
  private currentHash: string | null = null;
  private keepSchema = true;

  /** 只清帧与字典；schema 按 hash 保留（keepSchema=false 时一并清空）。 */
  reset(): void {
    if (!this.keepSchema) {
      this.schemas.clear();
      this.currentHash = null;
    }
  }

  setKeepSchema(keep: boolean): void {
    this.keepSchema = keep;
  }

  handle(message: MainToWorker): WorkerToMain[] {
    if (message.type === 'reset') {
      this.reset();
      return [];
    }
    if (message.type === 'keepSchema') {
      this.setKeepSchema(message.keep);
      return [];
    }

    try {
      return this.handleFrame(message.header, message.prefix.schemaHash, message.prefix.uncompressedLen, new Uint8Array(message.payload));
    } catch (error) {
      const decodeError =
        error instanceof DecodeError
          ? error
          : new DecodeError('PROTOCOL_ERROR', error instanceof Error ? error.message : String(error), false);
      return [
        {
          type: 'error',
          code: decodeError.code,
          message: decodeError.message,
          recoverable: decodeError.recoverable,
          ...(decodeError.detail?.codecId === undefined
            ? {}
            : { codecId: decodeError.detail.codecId }),
          ...(decodeError.detail?.codecProfileVersion === undefined
            ? {}
            : { codecProfileVersion: decodeError.detail.codecProfileVersion }),
        },
      ];
    }
  }

  private handleFrame(
    header: FrameWireHeader,
    schemaHash: bigint,
    uncompressedLen: number,
    payload: Uint8Array,
  ): WorkerToMain[] {
    if (header.frameType === FRAME_HEARTBEAT) {
      return [];
    }
    if (header.frameType > FRAME_END) {
      // 保留帧：校验 CRC 后跳过（未知帧不阻塞后续解析）。
      this.verifyChecksum(header, schemaHash, uncompressedLen, payload);
      return [];
    }
    if (payload.length !== header.payloadLen - 12) {
      throw new DecodeError(
        'PROTOCOL_ERROR',
        `payload length mismatch: header=${header.payloadLen}, body=${payload.length}`,
        false,
      );
    }

    const crcStartedAt = performance.now();
    this.verifyChecksum(header, schemaHash, uncompressedLen, payload);
    const crcMs = performance.now() - crcStartedAt;

    const inflateStartedAt = performance.now();
    const body = inflateZstd(payload, uncompressedLen);
    const inflateMs = performance.now() - inflateStartedAt;

    switch (header.frameType) {
      case FRAME_SCHEMA:
        return this.handleSchema(body, schemaHash);
      case FRAME_DATA:
        return this.handleData(header, body, schemaHash, crcMs, inflateMs);
      case FRAME_ERROR: {
        const errorBody = decodeJson<ErrorBody>(body, 'error');
        return [
          {
            type: 'server-error',
            code: errorBody.code,
            message: errorBody.message,
            retryable: errorBody.retryable,
          },
        ];
      }
      case FRAME_END: {
        const endBody = decodeJson<EndBody>(body, 'end');
        return [
          {
            type: 'end',
            reason: endBody.reason,
            rowsTotal: endBody.rowsTotal,
            framesSent: endBody.framesSent,
          },
        ];
      }
      default:
        throw new DecodeError('PROTOCOL_ERROR', `unknown frame type: ${header.frameType}`, false);
    }
  }

  private verifyChecksum(
    header: FrameWireHeader,
    schemaHash: bigint,
    uncompressedLen: number,
    payload: Uint8Array,
  ): void {
    const prefix = payloadPrefixBytes(schemaHash, uncompressedLen);
    const actual = crc32Parts(prefix, payload);
    if (actual !== header.crc32) {
      throw new DecodeError(
        'CHECKSUM_MISMATCH',
        `crc32 mismatch: frame=${header.crc32}, computed=${actual}`,
      );
    }
  }

  private handleSchema(body: Uint8Array, schemaHash: bigint): WorkerToMain[] {
    const hashHex = schemaHash.toString(16);
    const parsed = parseSchemaPayload(body, hashHex);
    this.schemas.set(hashHex, parsed);
    this.currentHash = hashHex;
    return [
      {
        type: 'schema-ready',
        schemaHash: hashHex,
        schemaVersion: parsed.schemaVersion,
        codecProfileVersion: parsed.codecProfileVersion,
        columns: parsed.columns.map((column) => ({
          index: column.index,
          name: column.name,
          codec: column.codec,
          rule: column.rule,
          logicalType: column.logicalType,
          typeMeta: column.typeMeta,
          stats: column.stats,
        })),
      },
    ];
  }

  private handleData(
    header: FrameWireHeader,
    body: Uint8Array,
    schemaHash: bigint,
    crcMs: number,
    inflateMs: number,
  ): WorkerToMain[] {
    const hashHex = schemaHash === 0n ? this.currentHash : schemaHash.toString(16);
    if (hashHex === null) {
      throw new DecodeError('SCHEMA_HASH_MISMATCH', 'DATA frame arrived before any SCHEMA');
    }
    const schema = this.schemas.get(hashHex);
    if (schema === undefined) {
      throw new DecodeError(
        'SCHEMA_HASH_MISMATCH',
        `no cached schema for hash ${hashHex}`,
      );
    }

    const parseStartedAt = performance.now();
    const table = parseArrowTable(schema.schemaMessage, body);
    if (table.numRows !== header.rowCount) {
      throw new DecodeError(
        'PROTOCOL_ERROR',
        `row count mismatch: header=${header.rowCount}, decoded=${table.numRows}`,
        false,
      );
    }
    const parseMs = performance.now() - parseStartedAt;

    const { columns, restoreMs } = buildColumns(table, schema, header.rowCount);
    return [
      {
        type: 'frame-decoded',
        frameKey: makeFrameKey(schemaHash, header.rowOffset, header.rowCount),
        frameIndex: header.frameIndex,
        rowOffset: header.rowOffset,
        rowCount: header.rowCount,
        byteLength: FRAME_HEADER_LEN + header.payloadLen,
        columns,
        timing: { crcMs, inflateMs, parseMs, restoreMs },
      },
    ];
  }
}

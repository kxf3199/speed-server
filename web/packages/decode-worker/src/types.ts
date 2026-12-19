/**
 * Worker 消息协议（ADR-0001 v1.3.1 §5.3）。
 *
 * 主线程只解 36 B 帧头与 12 B 前缀；CRC、解压、Arrow 解析全部在 Worker。
 */

import type {
  CodecName,
  CodecRule,
  ColumnView,
  EndReason,
  ErrorCode,
  FrameKey,
  FrameWireHeader,
  LogicalType,
  LogicalTypeMeta,
  SchemaColumnStats,
  SchemaReadyColumn,
} from '@speedteam/protocol-ts';

export interface FramePrefix {
  schemaHash: bigint;
  uncompressedLen: number;
}

export interface FrameTiming {
  crcMs: number;
  inflateMs: number;
  parseMs: number;
  restoreMs: number;
}

/** Worker → 主线程的列载荷：类型化视图直接 transfer。 */
export interface DecodedColumnWire {
  name: string;
  logicalType: LogicalType;
  typeMeta?: LogicalTypeMeta;
  codec: CodecName;
  values: ColumnView['values'];
  utf8?: { offsets: Int32Array; bytes: Uint8Array };
  raw?: { buffers: ArrayBuffer[] };
  validity?: Uint8Array | null;
}

export type MainToWorker =
  | { type: 'frame'; header: FrameWireHeader; prefix: FramePrefix; payload: ArrayBuffer }
  | { type: 'reset' }
  | { type: 'keepSchema'; keep: boolean };

export type WorkerToMain =
  | {
      type: 'schema-ready';
      /** 小写十六进制（不补零），与 frameKey 前缀一致。 */
      schemaHash: string;
      schemaVersion: number;
      codecProfileVersion: number;
      columns: SchemaReadyColumn[];
    }
  | {
      type: 'frame-decoded';
      frameKey: FrameKey;
      frameIndex: number;
      rowOffset: number;
      rowCount: number;
      byteLength: number;
      columns: DecodedColumnWire[];
      timing: FrameTiming;
    }
  | { type: 'server-error'; code: ErrorCode; message: string; retryable: boolean }
  | { type: 'end'; reason: EndReason; rowsTotal: number; framesSent: number }
  | {
      type: 'error';
      code: ErrorCode;
      message: string;
      recoverable: boolean;
      frameKey?: FrameKey;
      /** `CODEC_PROFILE_UNSUPPORTED` 的结构化补充（不进 wire）。 */
      codecId?: string;
      codecProfileVersion?: number;
    };

export interface ParsedColumn extends SchemaReadyColumn {
  stats?: SchemaColumnStats;
  rule?: CodecRule;
}

export interface ParsedSchema {
  /** 不补零的小写十六进制。 */
  hashHex: string;
  schemaVersion: number;
  codecProfileVersion: number;
  /** SCHEMA 载荷中的原始 schema message 字节，逐帧拼接用。 */
  schemaMessage: Uint8Array;
  columns: ParsedColumn[];
}

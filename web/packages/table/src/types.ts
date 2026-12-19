/**
 * 表格视图类型（ADR-0001 v1.3.1 §5.2）。
 *
 * 视图类型一律从 `@speedteam/protocol-ts` 导入，本包不重复定义。
 */

import type { ColumnView, FrameKey, LogicalType, LogicalTypeMeta } from '@speedteam/protocol-ts';

export type { ColumnView, FrameKey, LogicalType, LogicalTypeMeta };

export interface DecodedFrame {
  /** 帧身份：`${schemaHashHex}:${rowOffset}:${rowCount}` */
  frameKey: FrameKey;
  frameIndex: number;
  rowOffset: number;
  rowCount: number;
  byteLength: number;
  columns: ColumnView[];
  decodedAt: number;
}

export interface FrameStore {
  put(frame: DecodedFrame): void;
  getByKey(frameKey: FrameKey): DecodedFrame | undefined;
  /**
   * 按行命中，但必须带当前 schema hash 过滤：只返回键前缀
   * `${schemaHash}:` 与当前 hash 一致的帧，避免旧 schema 帧被按行误命中。
   */
  frameAtRow(rowIndex: number, currentSchemaHash: string): DecodedFrame | undefined;
  resetForSchema(schemaHash: string): void;
  /** 保留当前视口所在帧 ±3 帧，最多 7 帧，返回被释放的帧数。 */
  evictOutsideWindow(centerRowIndex: number): number;
  readonly retained: number;
  readonly retainedBytes: number;
  clearFrames(): void;
}

/**
 * 帧头热路径解析（ADR-0001 v1.3.1 §5.2）。
 *
 * 约束：MAGIC 按字节比较，不做整数转换；`frameIndex` / `rowOffset` 先转 Number
 * 并断言 `< 2^53`，禁止直接做位运算；未使用字段读取方忽略。
 */

import type { FrameType } from '../generated/FrameType.js';

export const PROTOCOL_VERSION = 1;
export const FRAME_HEADER_LEN = 36;
export const MAX_PAYLOAD_COMPRESSED = 8 * 1024 * 1024;
export const MAX_PAYLOAD_UNCOMPRESSED = 8 * 1024 * 1024;
/** ASCII `STRM`。 */
export const MAGIC_BYTES = [0x53, 0x54, 0x52, 0x4d] as const;

export interface FrameWireHeader {
  version: number;
  /** 原始 u16；0 非法，>= 6 保留。 */
  frameType: number;
  frameIndex: number;
  rowOffset: number;
  rowCount: number;
  payloadLen: number;
  crc32: number;
}

/** MAGIC 逐字节比较。 */
export function isFrameMagic(view: DataView, byteOffset = 0): boolean {
  for (let index = 0; index < MAGIC_BYTES.length; index += 1) {
    if (view.getUint8(byteOffset + index) !== MAGIC_BYTES[index]) {
      return false;
    }
  }
  return true;
}

function toSafeNumber(value: bigint, field: string): number {
  if (value > BigInt(Number.MAX_SAFE_INTEGER)) {
    throw new RangeError(`${field} exceeds 2^53-1`);
  }
  return Number(value);
}

export function parseFrameHeader(view: DataView, byteOffset = 0): FrameWireHeader {
  if (byteOffset < 0 || byteOffset + FRAME_HEADER_LEN > view.byteLength) {
    throw new RangeError(
      `frame header needs ${FRAME_HEADER_LEN} bytes at offset ${byteOffset}, got ${view.byteLength}`,
    );
  }
  if (!isFrameMagic(view, byteOffset)) {
    throw new Error(`bad frame magic at offset ${byteOffset}`);
  }

  const version = view.getUint16(byteOffset + 4, true);
  if (version !== PROTOCOL_VERSION) {
    throw new Error(`protocol version unsupported: ${version}`);
  }
  const frameType = view.getUint16(byteOffset + 6, true);
  if (frameType === 0) {
    throw new Error('invalid frame type: 0');
  }
  const payloadLen = view.getUint32(byteOffset + 28, true);
  if (payloadLen > MAX_PAYLOAD_COMPRESSED) {
    throw new RangeError(`payload too large: ${payloadLen}`);
  }

  return {
    version,
    frameType,
    frameIndex: toSafeNumber(view.getBigUint64(byteOffset + 8, true), 'frameIndex'),
    rowOffset: toSafeNumber(view.getBigUint64(byteOffset + 16, true), 'rowOffset'),
    rowCount: view.getUint32(byteOffset + 24, true),
    payloadLen,
    crc32: view.getUint32(byteOffset + 32, true),
  };
}

/** 帧类型是否为已知 1..=5。 */
export function isKnownFrameType(frameType: number): frameType is FrameType {
  return frameType >= 1 && frameType <= 5;
}

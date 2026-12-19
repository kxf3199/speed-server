/**
 * 帧头热路径解析（手写，小端；控制体类型来自 generated/）。
 *
 * 约束：MAGIC 按字节比较，不做整数转换；载荷不在这里解压/解码。
 */

export const FRAME_HEADER_LEN = 36;
export const PAYLOAD_PREFIX_LEN = 12;
export const MAX_PAYLOAD_LEN = 8 * 1024 * 1024;
export const MAX_UNCOMPRESSED_LEN = 8 * 1024 * 1024;
/** ASCII `STRM`。 */
export const MAGIC_BYTES = [0x53, 0x54, 0x52, 0x4d] as const;

/**
 * 帧类型线上是 u16，故手写数值常量而不是使用生成的字符串联合。
 * `1=SCHEMA 2=DATA 3=HEARTBEAT 4=ERROR 5=END`
 */
export const FrameType = {
  Schema: 1,
  Data: 2,
  Heartbeat: 3,
  Error: 4,
  End: 5,
} as const;

export type FrameType = (typeof FrameType)[keyof typeof FrameType];

export interface FrameWireHeader {
  version: number;
  frameType: FrameType;
  frameIndex: bigint;
  rowOffset: bigint;
  rowCount: number;
  payloadLen: number;
  crc32: number;
}

export interface PayloadWirePrefix {
  /** 8 字节 schema_hash，与 SCHEMA 帧一致才允许消费 DATA。 */
  schemaHash: Uint8Array;
  uncompressedLen: number;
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

export function parseFrameHeader(view: DataView, byteOffset = 0): FrameWireHeader {
  if (byteOffset < 0 || byteOffset + FRAME_HEADER_LEN > view.byteLength) {
    throw new RangeError(
      `frame header needs ${FRAME_HEADER_LEN} bytes at offset ${byteOffset}, got ${view.byteLength}`,
    );
  }
  if (!isFrameMagic(view, byteOffset)) {
    throw new Error(`bad frame magic at offset ${byteOffset}`);
  }
  return {
    version: view.getUint16(byteOffset + 4, true),
    frameType: view.getUint16(byteOffset + 6, true) as FrameType,
    frameIndex: view.getBigUint64(byteOffset + 8, true),
    rowOffset: view.getBigUint64(byteOffset + 16, true),
    rowCount: view.getUint32(byteOffset + 24, true),
    payloadLen: view.getUint32(byteOffset + 28, true),
    crc32: view.getUint32(byteOffset + 32, true),
  };
}

/** 解析 SCHEMA / DATA / ERROR / END 的 12B 前置区；HEARTBEAT 没有前缀。 */
export function parsePayloadPrefix(view: DataView, byteOffset = 0): PayloadWirePrefix {
  if (byteOffset < 0 || byteOffset + PAYLOAD_PREFIX_LEN > view.byteLength) {
    throw new RangeError(
      `payload prefix needs ${PAYLOAD_PREFIX_LEN} bytes at offset ${byteOffset}, got ${view.byteLength}`,
    );
  }
  const schemaHash = new Uint8Array(8);
  for (let index = 0; index < 8; index += 1) {
    schemaHash[index] = view.getUint8(byteOffset + index);
  }
  return {
    schemaHash,
    uncompressedLen: view.getUint32(byteOffset + 8, true),
  };
}

/** 8B hash → 16 位小写十六进制，用于 `X-Speedteam-Schema-Hash` 比对。 */
export function schemaHashToHex(hash: Uint8Array): string {
  let hex = '';
  for (const byte of hash) {
    hex += byte.toString(16).padStart(2, '0');
  }
  return hex;
}

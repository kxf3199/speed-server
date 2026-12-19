/**
 * 12 B 载荷前置区 `[8B schema_hash][4B uncompressed_len]`（ADR-0001 v1.3.1 §3.2）。
 *
 * HEARTBEAT 没有前缀也没有正文；其余帧的正文是 Zstd，解码前先校验
 * `payloadLen <= 8 MiB`、`uncompressedLen <= 8 MiB` 与 CRC32。
 */

export const PAYLOAD_PREFIX_LEN = 12;
/** 帧层固定 Zstd 级别；客户端只解压，不关心级别。 */
export const ZSTD_LEVEL = 3;

export interface PayloadWirePrefix {
  /** 当前会话 SCHEMA 的 hash；未知时为 0n。 */
  schemaHash: bigint;
  uncompressedLen: number;
}

export function parsePayloadPrefix(view: DataView, byteOffset = 0): PayloadWirePrefix {
  if (byteOffset < 0 || byteOffset + PAYLOAD_PREFIX_LEN > view.byteLength) {
    throw new RangeError(
      `payload prefix needs ${PAYLOAD_PREFIX_LEN} bytes at offset ${byteOffset}, got ${view.byteLength}`,
    );
  }
  const uncompressedLen = view.getUint32(byteOffset + 8, true);
  if (uncompressedLen > 8 * 1024 * 1024) {
    throw new RangeError(`uncompressed length too large: ${uncompressedLen}`);
  }
  return {
    schemaHash: view.getBigUint64(byteOffset, true),
    uncompressedLen,
  };
}

/** 8B hash（BigInt）→ 小写十六进制，用于 `frameKey`。 */
export function schemaHashToHex(schemaHash: bigint): string {
  return schemaHash.toString(16);
}

/** 定长 16 位小写十六进制，用于与 `X-Speedteam-Schema-Hash` 字符串比对。 */
export function schemaHashToHeaderHex(schemaHash: bigint): string {
  return schemaHash.toString(16).padStart(16, '0');
}

/** 去除 12 B 前缀，返回压缩正文视图（不复制）。 */
export function payloadBody(view: DataView, byteOffset = 0): Uint8Array {
  if (byteOffset < 0 || byteOffset + PAYLOAD_PREFIX_LEN > view.byteLength) {
    throw new RangeError('payload is shorter than the 12-byte prefix');
  }
  return new Uint8Array(view.buffer, view.byteOffset + byteOffset + PAYLOAD_PREFIX_LEN);
}

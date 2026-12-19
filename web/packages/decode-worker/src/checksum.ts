/**
 * CRC-32/IEEE（多项式 0xEDB88320），覆盖 `12 B 前缀 + 压缩正文`。
 *
 * 主线程不做校验，Worker 解压前统一计算。
 */

const TABLE = new Uint32Array(256);

for (let index = 0; index < 256; index += 1) {
  let value = index;
  for (let bit = 0; bit < 8; bit += 1) {
    value = value & 1 ? 0xedb88320 ^ (value >>> 1) : value >>> 1;
  }
  TABLE[index] = value >>> 0;
}

export function crc32(bytes: Uint8Array): number {
  let crc = 0xffffffff;
  for (let index = 0; index < bytes.length; index += 1) {
    crc = TABLE[(crc ^ bytes[index]) & 0xff] ^ (crc >>> 8);
  }
  return (crc ^ 0xffffffff) >>> 0;
}

export function crc32Parts(...parts: Uint8Array[]): number {
  let crc = 0xffffffff;
  for (const part of parts) {
    for (let index = 0; index < part.length; index += 1) {
      crc = TABLE[(crc ^ part[index]) & 0xff] ^ (crc >>> 8);
    }
  }
  return (crc ^ 0xffffffff) >>> 0;
}

/** 重建 12 B 前缀：`[8B schema_hash LE][4B uncompressed_len LE]`。 */
export function payloadPrefixBytes(schemaHash: bigint, uncompressedLen: number): Uint8Array {
  const out = new Uint8Array(12);
  const view = new DataView(out.buffer);
  view.setBigUint64(0, schemaHash, true);
  view.setUint32(8, uncompressedLen, true);
  return out;
}

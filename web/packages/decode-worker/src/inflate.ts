/**
 * Zstd 解压适配层（默认 `fzstd`，可按需替换为 `zstddec`）。
 *
 * 解压长度必须严格等于帧前缀里的 `uncompressed_len`，否则判 `DECOMPRESS_ERROR`。
 */

import { decompress } from 'fzstd';

import { DecodeError } from './errors.ts';

export function inflateZstd(compressed: Uint8Array, uncompressedLen: number): Uint8Array {
  let raw: Uint8Array;
  try {
    raw = decompress(compressed);
  } catch (error) {
    const message = error instanceof Error ? error.message : String(error);
    throw new DecodeError('DECOMPRESS_ERROR', `zstd decompress failed: ${message}`);
  }
  if (raw.length !== uncompressedLen) {
    throw new DecodeError(
      'DECOMPRESS_ERROR',
      `uncompressed length mismatch: got ${raw.length}, expected ${uncompressedLen}`,
    );
  }
  return raw;
}

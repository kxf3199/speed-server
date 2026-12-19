// 本文件由 crates/protocol 的 export-ts 生成，请勿手改。

export type CodecId = 1 | 2 | 3 | 4;

export const CODEC_ID = {
  PLAIN: 1,
  DICTIONARY: 2,
  DELTA: 3,
  /** rle：保留值，v1/v2 均禁用。 */
  RLE: 4,
} as const;

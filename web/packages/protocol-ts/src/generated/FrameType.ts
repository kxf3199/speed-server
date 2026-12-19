// 本文件由 crates/protocol 的 export-ts 生成，请勿手改。

export type FrameType = 1 | 2 | 3 | 4 | 5;

export const FRAME_TYPE = {
  SCHEMA: 1,
  DATA: 2,
  HEARTBEAT: 3,
  ERROR: 4,
  END: 5,
} as const;

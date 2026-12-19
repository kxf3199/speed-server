/**
 * 由 `@speedteam/protocol-ts` 派生的静态信封类型（build 期生成物的再导出，禁止手改字段）。
 *
 * `FrameHeader` 即线上 36 B 帧头的解析结果（magic 已由 `parseFrameHeader` 校验）。
 */

export type {
  CodecId,
  EndBody,
  EndReason,
  ErrorBody,
  ErrorCode,
  FrameType,
} from '@speedteam/protocol-ts';
export type { FrameWireHeader as FrameHeader } from '@speedteam/protocol-ts';

/**
 * `@speedteam/protocol-ts` 公共出口。
 *
 * `generated/` 是 ts-rs 派生物，禁止手改；手写代码只有 `wire/header.ts`。
 */

export type { CodecId } from './generated/CodecId';
export type { EndBody } from './generated/EndBody';
export type { EndReason } from './generated/EndReason';
export type { ErrorBody } from './generated/ErrorBody';
export type { ErrorCode } from './generated/ErrorCode';

export {
  FRAME_HEADER_LEN,
  FrameType,
  MAGIC_BYTES,
  MAX_PAYLOAD_LEN,
  MAX_UNCOMPRESSED_LEN,
  PAYLOAD_PREFIX_LEN,
  isFrameMagic,
  parseFrameHeader,
  parsePayloadPrefix,
  schemaHashToHex,
} from './wire/header';
export type { FrameWireHeader, PayloadWirePrefix } from './wire/header';

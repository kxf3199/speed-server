/**
 * `@speedteam/protocol-ts` 公共出口。
 *
 * `generated/` 是派生物（FrameType/CodecId 数值联合与 ts-rs 类型），禁止手改。
 */

export type { CodecId } from './generated/CodecId';
export { CODEC_ID } from './generated/CodecId';
export type { EndBody } from './generated/EndBody';
export type { EndReason } from './generated/EndReason';
export type { ErrorBody } from './generated/ErrorBody';
export type { ErrorCode } from './generated/ErrorCode';
export type { FrameType } from './generated/FrameType';
export { FRAME_TYPE } from './generated/FrameType';

export {
  FRAME_HEADER_LEN,
  MAGIC_BYTES,
  MAX_PAYLOAD_COMPRESSED,
  MAX_PAYLOAD_UNCOMPRESSED,
  PROTOCOL_VERSION,
  isFrameMagic,
  isKnownFrameType,
  parseFrameHeader,
} from './wire/header';
export type { FrameWireHeader } from './wire/header';

export {
  PAYLOAD_PREFIX_LEN,
  ZSTD_LEVEL,
  parsePayloadPrefix,
  payloadBody,
  schemaHashToHeaderHex,
  schemaHashToHex,
} from './wire/payload';
export type { PayloadWirePrefix } from './wire/payload';

export { makeFrameKey } from './view';
export type {
  CodecRule,
  ColumnView,
  FrameKey,
  LogicalType,
  LogicalTypeMeta,
  SchemaColumnStats,
  SchemaReadyColumn,
} from './view';

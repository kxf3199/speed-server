/**
 * `@speedteam/protocol-ts` 公共出口。
 *
 * `generated/` 是派生物（FrameType/CodecId 数值联合与 ts-rs 类型），禁止手改。
 */

export type { CodecId } from './generated/CodecId.js';
export { CODEC_ID } from './generated/CodecId.js';
export { SUPPORTED_CODEC_IDS, codecIdFromName, codecNameFromId } from './codec.js';
export type { EndBody } from './generated/EndBody.js';
export type { EndReason } from './generated/EndReason.js';
export type { ErrorBody } from './generated/ErrorBody.js';
export type { ErrorCode } from './generated/ErrorCode.js';
export type { FrameType } from './generated/FrameType.js';
export { FRAME_TYPE } from './generated/FrameType.js';

export {
  FRAME_HEADER_LEN,
  MAGIC_BYTES,
  MAX_PAYLOAD_COMPRESSED,
  MAX_PAYLOAD_UNCOMPRESSED,
  PROTOCOL_VERSION,
  isFrameMagic,
  isKnownFrameType,
  parseFrameHeader,
} from './wire/header.js';
export type { FrameWireHeader } from './wire/header.js';

export {
  PAYLOAD_PREFIX_LEN,
  ZSTD_LEVEL,
  parsePayloadPrefix,
  payloadBody,
  schemaHashToHeaderHex,
  schemaHashToHex,
} from './wire/payload.js';
export type { PayloadWirePrefix } from './wire/payload.js';

export { frameKeyPrefix, makeFrameKey } from './view.js';
export type {
  CodecName,
  CodecRule,
  ColumnView,
  FrameKey,
  LogicalType,
  LogicalTypeMeta,
  SchemaColumnStats,
  SchemaReadyColumn,
} from './view.js';

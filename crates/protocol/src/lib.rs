//! Speedteam 二进制流协议真源（ADR-0001 v1.3.1，M1）。
//!
//! 依赖方向：`protocol` 不依赖 `dataset` / `server`，可被 bench 与 TS 生成独立使用。
//!
//! 已实现：帧头/前缀/CRC/Zstd、SCHEMA 与 DATA 载荷、ERROR/END/HEARTBEAT、
//! codec plain/dictionary/delta（profile v3，字典键宽自适应）与 stats。
//! 未实现：rle（保留禁用）；服务端流式写出与前端解码 Worker（M2/M3）。

pub mod codec;
pub mod error;
pub mod frame;
pub mod frame_body;
pub mod payload;
pub mod schema;
pub mod stats;

pub use codec::{
    build_frame_batch, decode_data_payload, encode_data_payload, plan_profile, CodecDecision,
    CodecId, CodecProfile, ColumnCodec, ColumnStats, ProfileConfig, CODEC_PROFILE_VERSION,
};
pub use error::{EndBody, EndReason, ErrorBody, ErrorChannel, ErrorCode};
pub use frame::{
    crc32, FrameClass, FrameDecoder, FrameHeader, FrameType, ProtocolError, RawFrame,
    FRAME_HEADER_LEN, MAGIC, MAX_PAYLOAD_COMPRESSED, MAX_PAYLOAD_UNCOMPRESSED, PROTOCOL_VERSION,
};
pub use frame_body::{
    decode_frame_body, decode_frame_body_with_schema_message, encode_data_frame,
    encode_data_frame_at_level, encode_end_frame,
    encode_error_frame, encode_frame_body, encode_heartbeat_frame, encode_schema_frame,
    DecodedFrameBody, FrameBodyInput,
};
pub use payload::{
    decode_payload, encode_payload, encode_payload_at_level, schema_hash_hex, verify_crc,
    EncodedPayload, PayloadPrefix,
    PAYLOAD_PREFIX_LEN, ZSTD_BULK_AFTER_FRAMES, ZSTD_LEVEL, ZSTD_LEVEL_BULK,
    zstd_level_for_frame,
};
pub use schema::{
    build_codec_schema, codec_id_from_field, codec_profile_version, column_codecs,
    decode_schema_body, decode_schema_message, encode_schema_body, encode_schema_message,
    logical_type, schema_hash, schema_version, LogicalType, SchemaBody, SchemaHash, ARROW_RS_MIN,
    CODEC_METADATA_KEY, CODEC_PROFILE_VERSION_METADATA_KEY, SCHEMA_VERSION_METADATA_KEY,
};
pub use stats::{
    decode_stats_json, encode_stats_json, ColumnStatRow, RuleId, SchemaStats, STATS_VERSION,
};

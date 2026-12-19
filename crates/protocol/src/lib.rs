//! Speedteam 二进制流协议真源（v1 基础骨架）。
//!
//! 实现边界（对齐 ADR-0001 v1.1 待定稿口径）：
//! - 已实现：36 字节帧头小端编解码、粘包/半包增量解帧、12B 载荷前缀、
//!   CRC32、错误码/错误体/结束体、codec 声明读取与 schema_hash 计算。
//! - 未实现（等 v1.1 定稿）：SCHEMA payload 编码、`encode/decode_frame_body`、
//!   codec 具体编码器（dictionary/delta/rle/plain 的列级变换）。
//!
//! 依赖方向：`protocol` 不依赖 `dataset` / `server`，可被 bench 与 TS 生成独立使用。

pub mod codec;
pub mod error;
pub mod frame;
pub mod schema;

pub use codec::CodecId;
pub use error::{EndBody, EndReason, ErrorBody, ErrorChannel, ErrorCode};
pub use frame::{
    crc32, FrameDecoder, FrameHeader, FrameType, PayloadPrefix, ProtocolError, FRAME_HEADER_LEN,
    MAGIC, MAX_PAYLOAD_LEN, MAX_UNCOMPRESSED_LEN, PAYLOAD_PREFIX_LEN, PROTOCOL_VERSION,
};
pub use schema::{codec_id_from_field, schema_hash, SchemaHash, CODEC_METADATA_KEY};

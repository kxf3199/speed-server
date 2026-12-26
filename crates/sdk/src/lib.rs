//! Speedteam 首期 SDK（协议与写入端）。
//!
//! 范围：schema 解析与 hash、36 B 帧头与 12 B 载荷前缀、codec profile v3 规划、
//! 流写入端（SCHEMA / DATA / HEARTBEAT / END）、`/frames` 分页降级、统一错误码。
//! 不含 UI、数据源连接器与写入回写链路。
//!
//! 稳定级别（对齐《SDK 需求与接口契约 草案 v0.2》§1）：
//! - `FrameHeader` / `PayloadPrefix` / 生成的静态信封：**计划稳定**
//! - `SchemaHandle` / `CodecProfile` / `FrameConfig` / `SdkError`：**0.x 可能破坏**
//! - `StreamWriter` / `FrameObserver` / `fetch_frames`：**staging**
//!
//! wire 口径以 ADR-0001 为准，差异见仓库 `sdk/CONFLICTS.md`；
//! 重试口径按 ADR v1.4：流不重开、单帧 1 次、整表 3 次、预算耗尽转 JSON 降级状态。

pub mod codec;
pub mod error;
pub mod frame;
pub mod frames;
pub mod observer;
pub mod retry;
pub mod schema;
pub mod writer;

pub use codec::{
    Codec, CodecProfile, ColumnChoice, ColumnPlan, FrameConfig, FramePlan, SampleStats,
};
pub use error::{ErrorCode, ErrorContext, ErrorLayer, SdkError};
pub use frame::{
    FrameHeader, FrameType, PayloadPrefix, FRAME_HEADER_LEN, MAGIC_BYTES, PAYLOAD_PREFIX_LEN,
    PROTOCOL_VERSION,
};
pub use frames::{
    fetch_frames, fetch_frames_with_retry, parse_frames_response, FrameStream, FramesFetchError,
    FramesHttpRequest, FramesHttpResponse, FramesRequest, FramesRetrier, WireFrame,
};
pub use observer::{FrameMeta, FrameObserver};
pub use retry::{
    frame_key, is_retryable, RetryLedger, RetryPolicy, RetryState, DEFAULT_PER_FRAME_RETRIES,
    DEFAULT_TOTAL_RETRIES,
};
pub use schema::{ColumnDescriptor, SchemaHandle, SchemaHash};
pub use writer::{StreamConfig, StreamWriter};

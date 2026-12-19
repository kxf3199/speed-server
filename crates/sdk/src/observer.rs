//! 帧观测与指标（契约 §2.8，staging）。
//!
//! SDK 不安装全局 tracing subscriber，只提供回调；调用方自行接入日志/指标。

use std::time::{Duration, Instant};

/// 单帧元数据。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrameMeta {
    pub frame_index: u64,
    pub row_count: u32,
    pub row_offset: u64,
    pub compressed_bytes: u32,
    pub uncompressed_bytes: u32,
    pub encode_ms: f64,
    pub queue_wait_ms: f64,
}

/// 帧级观测回调。
pub trait FrameObserver: Send + Sync {
    fn on_frame(&self, meta: &FrameMeta);
    fn on_heartbeat(&self, at: Instant);
    fn on_backpressure(&self, waited: Duration, queued: usize);
}

//! `crates/dataset`：只读数据访问与会话级分帧规划。
//!
//! 依赖方向：`dataset → arrow`（不依赖 `protocol` / `server`）。
//! 本 crate 不做编码、不做分帧写出、不认识 HTTP。

pub mod parquet_source;
pub mod planner;
pub mod registry;
pub mod source;

use std::path::PathBuf;

pub use parquet_source::ParquetSource;
pub use planner::{
    frame_cache_key, validate_frame_rows, FramePlan, FramePlanner, FrameSpan, PlannerError,
    SessionPlan, DEFAULT_FRAME_ROWS, FIRST_FRAME_ROWS, FRAME_ROWS_PRESETS, MAX_FRAME_ROWS,
    MIN_FRAME_ROWS, TARGET_MAX_BYTES, TARGET_MIN_BYTES,
};
pub use registry::{DatasetRegistry, RegistryStats};
pub use source::DatasetSource;

/// 数据集访问错误。
#[derive(Debug, thiserror::Error)]
pub enum DatasetError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("parquet error: {0}")]
    Parquet(#[from] parquet::errors::ParquetError),
    #[error("arrow error: {0}")]
    Arrow(#[from] arrow::error::ArrowError),
    #[error("dataset root is not a directory: {0}")]
    InvalidRoot(PathBuf),
    #[error("duplicate dataset key `{0}`")]
    DuplicateKey(String),
}

//! 会话准备：采样 → codec 规划 → schema/hash → 会话帧行数。

use std::sync::Arc;

use arrow::datatypes::Schema;
use speedteam_dataset::{DatasetError, DatasetSource, FramePlanner, PlannerError, SessionPlan};
use speedteam_protocol::{
    build_codec_schema, encode_schema_frame, encode_schema_message, plan_profile, schema_hash,
    CodecProfile, ProfileConfig, ProtocolError, SchemaHash, SchemaStats,
    SCHEMA_VERSION_METADATA_KEY,
};

/// 采样、profile 与 SCHEMA 帧的不可变产物。
#[derive(Debug)]
pub struct Prepared {
    pub schema_hash: SchemaHash,
    pub schema_version: u32,
    /// 已编码好的 SCHEMA 帧（含帧头），可直接写出。
    pub schema_frame: Vec<u8>,
    pub profile: CodecProfile,
}

#[derive(Debug, thiserror::Error)]
pub enum PrepareError {
    #[error(transparent)]
    Dataset(#[from] DatasetError),
    #[error(transparent)]
    Protocol(#[from] ProtocolError),
    #[error(transparent)]
    Planner(#[from] PlannerError),
}

impl PrepareError {
    pub fn code(&self) -> speedteam_protocol::ErrorCode {
        match self {
            Self::Planner(_) => speedteam_protocol::ErrorCode::InvalidQuery,
            Self::Dataset(_) | Self::Protocol(_) => speedteam_protocol::ErrorCode::InternalError,
        }
    }

    /// 对外文案：codec/profile 类细节只在日志里，不写进响应体
    /// （`CODEC_PROFILE_UNSUPPORTED` 是客户端本地错误，服务端不得下发）。
    pub fn public_message(&self) -> String {
        match self {
            Self::Protocol(_) => "dataset schema is not streamable".to_string(),
            other => other.to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use speedteam_protocol::{ErrorCode, ProtocolError};

    #[test]
    fn codec_profile_errors_are_never_server_error_frames() {
        let error = PrepareError::Protocol(ProtocolError::UnsupportedCodecProfile(3));
        assert_eq!(error.code(), ErrorCode::InternalError);
        assert_ne!(error.code(), ErrorCode::CodecProfileUnsupported);
        assert_eq!(error.public_message(), "dataset schema is not streamable");

        let codec = PrepareError::Protocol(ProtocolError::UnsupportedCodec {
            column: "region".to_string(),
            value: "rle".to_string(),
        });
        assert_eq!(codec.code(), ErrorCode::InternalError);
        assert!(!codec.public_message().contains("codec"));
    }
}

/// 读取数据集 `Schema.metadata.speedteam.schema_version`；缺失时按 1。
pub fn dataset_schema_version(schema: &Schema) -> u32 {
    schema
        .metadata()
        .get(SCHEMA_VERSION_METADATA_KEY)
        .and_then(|raw| raw.parse::<u32>().ok())
        .unwrap_or(1)
}

/// 采样 2,000 行 → profile → SCHEMA 帧与 hash → 会话规划。
pub fn prepare(
    source: &dyn DatasetSource,
    sample_rows: usize,
    requested_frame_rows: Option<usize>,
    env_frame_rows: Option<usize>,
) -> Result<(Arc<Prepared>, SessionPlan), PrepareError> {
    let schema = source.schema();
    let sample = source.sample(sample_rows.max(1))?;
    let profile_config = ProfileConfig {
        sample_rows: u32::try_from(sample.num_rows().max(1)).unwrap_or(u32::MAX),
        ..ProfileConfig::default()
    };
    let profile = plan_profile(&sample, &profile_config);
    let schema_version = dataset_schema_version(&schema);
    let physical = build_codec_schema(&schema, schema_version, &profile)?;
    let schema_message = encode_schema_message(&physical)?;
    let hash = schema_hash(&schema_message);
    let stats = SchemaStats::from_profile(&profile);
    let schema_frame = encode_schema_frame(&schema_message, Some(&stats), hash.0)?;

    let planner = FramePlanner::new(env_frame_rows)?;
    // ADR v1.5 §3.7：按物理列宽估算（字典按索引宽度 + 摊销），故传入物理 schema。
    let session = planner.plan_session(&physical, Some(&sample), requested_frame_rows)?;

    Ok((
        Arc::new(Prepared {
            schema_hash: hash,
            schema_version,
            schema_frame,
            profile,
        }),
        session,
    ))
}

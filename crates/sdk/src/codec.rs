//! codec 枚举、profile v3 规划与分帧预算（契约 §2.3/§2.4）。
//!
//! 规则表以 ADR §3.5 为准：r1 强制 plain、r2 低基数文本 dictionary、
//! r3 单调数值/时间 delta、r4 兜底 plain；RLE 不参与，`run_ratio` 仅展示。

use std::ops::RangeInclusive;

use arrow::record_batch::RecordBatch;
use speedteam_protocol::{
    plan_profile, CodecId, CodecProfile as WireProfile, ColumnStats, ProfileConfig, RuleId,
    CODEC_PROFILE_VERSION,
};

use crate::error::{ErrorCode, SdkError};
use crate::schema::SchemaHandle;

/// 对外 codec 集合，不含 RLE。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Codec {
    Plain,
    Dictionary,
    Delta,
}

impl Codec {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Plain => "plain",
            Self::Dictionary => "dictionary",
            Self::Delta => "delta",
        }
    }

    /// 严格解析数值 CodecId：仅 1/2/3；rle（4）与未知值硬报错，不静默降级。
    pub fn from_id(id: CodecId) -> Result<Self, SdkError> {
        Self::from_wire_id(id.as_u8())
    }

    pub fn from_wire_id(raw: u8) -> Result<Self, SdkError> {
        match CodecId::try_from_wire(raw) {
            Ok(CodecId::Plain) => Ok(Self::Plain),
            Ok(CodecId::Dictionary) => Ok(Self::Dictionary),
            Ok(CodecId::Delta) => Ok(Self::Delta),
            Ok(CodecId::Rle) => Err(unsupported_codec(raw)),
            Err(_) => Err(unsupported_codec(raw)),
        }
    }

    pub const fn to_id(self) -> CodecId {
        match self {
            Self::Plain => CodecId::Plain,
            Self::Dictionary => CodecId::Dictionary,
            Self::Delta => CodecId::Delta,
        }
    }
}

/// codec 数值不合法：SCS-SCHEMA-004（不静默按 plain 解释）。
fn unsupported_codec(raw: u8) -> SdkError {
    SdkError::codec_profile_unsupported(format!("unsupported codec id: {raw}"), Some(raw), None)
}

/// 首帧前样本统计（契约 §2.3）。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SampleStats {
    pub rows: u32,
    /// NDV / 非空样本数。
    pub ndv_ratio: Vec<f64>,
    /// 相邻非空对同向占比（取较大者）。
    pub monotonic_ratio: Vec<f64>,
    /// 仅诊断展示，不参与 v3 决策。
    pub run_ratio: Vec<f64>,
}

/// 单列命中结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ColumnChoice {
    pub ordinal: u16,
    pub codec: Codec,
    pub rule: RuleId,
}

/// profile 规划结果（未带完整 stats 时可直接转 wire profile）。
#[derive(Debug, Clone, PartialEq)]
pub struct ColumnPlan {
    pub columns: Vec<ColumnChoice>,
}

impl ColumnPlan {
    /// 转为协议层 `CodecProfile`；统计值填 0（写端编码只依赖 codec 与顺序）。
    pub fn into_codec_profile(self) -> WireProfile {
        let decisions = self
            .columns
            .into_iter()
            .map(|choice| speedteam_protocol::CodecDecision {
                codec: choice.codec.to_id(),
                rule: choice.rule,
                stats: ColumnStats::ZERO,
            })
            .collect();
        WireProfile::new(decisions)
    }
}

/// codec_profile v2。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CodecProfile {
    pub version: u16,
}

impl Default for CodecProfile {
    fn default() -> Self {
        Self::v2()
    }
}

impl CodecProfile {
    pub const fn v2() -> Self {
        Self {
            version: CODEC_PROFILE_VERSION,
        }
    }

    /// 规格签名：按 schema + 样本比例给出列规划。
    ///
    /// 说明：样本比例不含 min/max，delta 的 `i128` 范围约束在编码期由协议层断言；
    /// 需要与线上完全一致的规划时用 [`Self::plan_record_batch`]。
    pub fn plan(&self, schema: &SchemaHandle, sample: &SampleStats) -> ColumnPlan {
        let columns = schema
            .columns()
            .iter()
            .map(|column| {
                let index = column.ordinal as usize;
                let ndv = sample.ndv_ratio.get(index).copied().unwrap_or(1.0);
                let monotonic = sample.monotonic_ratio.get(index).copied().unwrap_or(0.0);
                let (codec, rule) = decide(&column.logical_type, ndv, monotonic);
                ColumnChoice {
                    ordinal: column.ordinal,
                    codec,
                    rule,
                }
            })
            .collect();
        ColumnPlan { columns }
    }

    /// 直接用样本 batch 走协议层的权威规划（含 delta 范围校验）。
    pub fn plan_record_batch(&self, sample: &RecordBatch) -> Result<WireProfile, SdkError> {
        if self.version != CODEC_PROFILE_VERSION {
            return Err(SdkError::codec_profile_unsupported(
                format!("codec_profile_version {} is not supported", self.version),
                None,
                Some(self.version),
            ));
        }
        if sample.num_columns() == 0 {
            return Err(SdkError::new(
                ErrorCode::SchemaInvalidColumn,
                "sample batch has no columns",
            ));
        }
        Ok(plan_profile(sample, &ProfileConfig::default()))
    }

    pub fn wire_profile(&self, batch: &RecordBatch) -> Result<WireProfile, SdkError> {
        self.plan_record_batch(batch)
    }
}

fn decide(
    logical_type: &speedteam_protocol::LogicalType,
    ndv_ratio: f64,
    monotonic_ratio: f64,
) -> (Codec, RuleId) {
    use speedteam_protocol::LogicalType as L;
    // r1：精度与还原成本考虑，浮点与 decimal 强制 plain。
    if matches!(
        logical_type,
        L::Decimal128(_, _) | L::Decimal256(_, _) | L::Float16 | L::Float32 | L::Float64
    ) {
        return (Codec::Plain, RuleId::R1);
    }
    // r2：低基数文本。
    if matches!(logical_type, L::Utf8 | L::Binary) && ndv_ratio < 0.5 {
        return (Codec::Dictionary, RuleId::R2);
    }
    // r3：delta 白名单 + 单调。
    if is_delta_logical_type(logical_type) && monotonic_ratio >= 0.95 {
        return (Codec::Delta, RuleId::R3);
    }
    (Codec::Plain, RuleId::R4)
}

/// ADR §3.5.1 白名单：无符号、浮点、decimal 不参与 delta。
pub fn is_delta_logical_type(logical_type: &speedteam_protocol::LogicalType) -> bool {
    use speedteam_protocol::LogicalType as L;
    matches!(
        logical_type,
        L::Int32 | L::Date32 | L::Time32(_) | L::Int64 | L::Date64 | L::Timestamp(_) | L::Time64(_)
    )
}

/// 分帧配置（契约 §2.4）。硬边界 [500, 4,000]，首帧固定 1,000。
#[derive(Debug, Clone, PartialEq)]
pub struct FrameConfig {
    pub first_frame_rows: u32,
    pub steady_rows: u32,
    pub min_rows: u32,
    pub max_rows: u32,
    pub target_bytes: RangeInclusive<u32>,
}

impl Default for FrameConfig {
    fn default() -> Self {
        Self {
            first_frame_rows: 1_000,
            steady_rows: 2_000,
            min_rows: 500,
            max_rows: 4_000,
            target_bytes: 256 * 1024..=512 * 1024,
        }
    }
}

/// 单帧规划结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FramePlan {
    pub rows: u32,
    pub estimated_bytes: u32,
}

impl FrameConfig {
    /// 按行宽估算给出本帧行数；首帧固定，稳态在 [min, max] 内按字节预算增减。
    pub fn plan(&self, estimated_row_bytes: u32, is_first: bool) -> Result<FramePlan, SdkError> {
        if self.min_rows == 0
            || self.min_rows > self.max_rows
            || self.first_frame_rows < self.min_rows
            || self.first_frame_rows > self.max_rows
            || self.steady_rows < self.min_rows
            || self.steady_rows > self.max_rows
            || self.target_bytes.is_empty()
            || estimated_row_bytes == 0
        {
            return Err(SdkError::new(
                ErrorCode::FrameRowCountInvalid,
                "invalid frame config or estimated row bytes",
            ));
        }

        let row_bytes = u64::from(estimated_row_bytes);
        let min = u64::from(self.min_rows);
        let max = u64::from(self.max_rows);
        let target_min = u64::from(*self.target_bytes.start());
        let target_max = u64::from(*self.target_bytes.end());

        let mut rows = if is_first {
            u64::from(self.first_frame_rows)
        } else {
            let mut rows = u64::from(self.steady_rows);
            // 超出预算对半减行，低于 128 KiB 可翻倍，最终夹紧 [min, max]。
            for _ in 0..32 {
                let bytes = rows * row_bytes;
                if bytes > target_max && rows > min {
                    rows = (rows / 2).max(min);
                } else if bytes < 128 * 1024 && rows < max {
                    let doubled = (rows * 2).min(max);
                    if doubled == rows {
                        break;
                    }
                    rows = doubled;
                } else {
                    break;
                }
            }
            rows
        };
        rows = rows.clamp(min, max);

        let bytes = (rows * row_bytes).min(u64::from(u32::MAX)) as u32;
        let _ = target_min;
        Ok(FramePlan {
            rows: rows as u32,
            estimated_bytes: bytes,
        })
    }
}

#[cfg(test)]
mod tests {
    use arrow::array::{ArrayRef, Float64Array, Int32Array, StringArray};
    use arrow::datatypes::{DataType, Field, Schema};
    use std::sync::Arc;

    use super::*;
    use crate::schema::SchemaHandle;
    use speedteam_protocol::{build_codec_schema, plan_profile};

    fn schema() -> Arc<Schema> {
        Arc::new(Schema::new(vec![
            Field::new("id", DataType::Int32, false),
            Field::new("amount", DataType::Float64, true),
            Field::new("region", DataType::Utf8, true),
            Field::new("note", DataType::Utf8, true),
        ]))
    }

    fn sample() -> RecordBatch {
        RecordBatch::try_new(
            schema(),
            vec![
                Arc::new(Int32Array::from_iter_values(0..100)) as ArrayRef,
                Arc::new(Float64Array::from_iter_values((0..100).map(f64::from))) as ArrayRef,
                Arc::new(StringArray::from_iter_values((0..100).map(|_| "cn-east"))) as ArrayRef,
                Arc::new(StringArray::from_iter_values(
                    (0..100).map(|i| format!("note-{i}")),
                )) as ArrayRef,
            ],
        )
        .unwrap()
    }

    #[test]
    fn v2_rule_table_matches_adr() {
        let profile = plan_profile(&sample(), &ProfileConfig::default());
        let physical = build_codec_schema(&schema(), 1, &profile).unwrap();
        let handle = SchemaHandle::from_schema(physical).unwrap();

        let stats = SampleStats {
            rows: 100,
            ndv_ratio: vec![1.0, 1.0, 0.001, 0.99],
            monotonic_ratio: vec![1.0, 1.0, 0.0, 0.0],
            run_ratio: vec![0.0; 4],
        };
        let plan = CodecProfile::v2().plan(&handle, &stats);
        let codecs: Vec<Codec> = plan.columns.iter().map(|column| column.codec).collect();
        assert_eq!(
            codecs,
            vec![Codec::Delta, Codec::Plain, Codec::Dictionary, Codec::Plain]
        );
        let rules: Vec<RuleId> = plan.columns.iter().map(|column| column.rule).collect();
        assert_eq!(rules, vec![RuleId::R3, RuleId::R1, RuleId::R2, RuleId::R4]);

        let wire = CodecProfile::v2().plan_record_batch(&sample()).unwrap();
        assert_eq!(
            wire.codecs().collect::<Vec<_>>(),
            vec![
                CodecId::Delta,
                CodecId::Plain,
                CodecId::Dictionary,
                CodecId::Plain,
            ]
        );
    }

    #[test]
    fn rejects_non_v2_profile() {
        let error = CodecProfile { version: 1 }
            .plan_record_batch(&sample())
            .unwrap_err();
        // v0.6：codec_profile_version 不支持归 004，不再复用 schema 版本码。
        assert_eq!(error.code, ErrorCode::CodecProfileUnsupported);
        assert_eq!(error.code.as_str(), "SCS-SCHEMA-004");
    }

    #[test]
    fn rejects_rle_and_unknown_numeric_codec_ids() {
        for raw in [4u8, 0, 5, 255] {
            let error = Codec::from_wire_id(raw).unwrap_err();
            assert_eq!(error.code, ErrorCode::CodecProfileUnsupported);
            assert_eq!(error.codec_id, Some(raw), "codec id 必须带出定位字段");
            assert!(error.detail.contains(&raw.to_string()));
        }
        for raw in [1u8, 2, 3] {
            assert!(
                Codec::from_wire_id(raw).is_ok(),
                "codec {raw} should be accepted"
            );
        }
        assert_eq!(
            Codec::from_id(CodecId::Rle).unwrap_err().code,
            ErrorCode::CodecProfileUnsupported
        );
    }

    #[test]
    fn frame_plan_halves_and_doubles_within_bounds() {
        let config = FrameConfig::default();
        // 行宽 1024 B → 2000 行 ≈ 2 MB，超过 512 KB，对半减到 500（下限）。
        let plan = config.plan(1024, false).unwrap();
        assert_eq!(plan.rows, 500);
        // 行宽 20 B → 2000 行 ≈ 40 KB，低于 128 KB，翻倍到 4000 上限。
        let plan = config.plan(20, false).unwrap();
        assert_eq!(plan.rows, 4_000);
        // 首帧固定 1000。
        let plan = config.plan(64, true).unwrap();
        assert_eq!(plan.rows, 1_000);
        assert_eq!(plan.estimated_bytes, 64 * 1_000);
    }

    #[test]
    fn frame_plan_rejects_invalid_inputs() {
        let config = FrameConfig::default();
        assert_eq!(
            config.plan(0, false).unwrap_err().code,
            ErrorCode::FrameRowCountInvalid
        );
        let mut broken = FrameConfig::default();
        broken.min_rows = 5_000;
        assert_eq!(
            broken.plan(64, false).unwrap_err().code,
            ErrorCode::FrameRowCountInvalid
        );
    }
}

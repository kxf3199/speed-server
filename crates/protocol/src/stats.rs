//! SCHEMA stats 段（stats_v1，ADR-0001 v1.3.1 §3.4）。
//!
//! stats **不参与 schema_hash**，且允许缺省（`stats_len = 0`）。
//! UI 只读展示的数值唯一来源就是这里。

use serde::{Deserialize, Serialize};

use crate::codec::CodecProfile;
use crate::frame::ProtocolError;

/// stats 结构版本。
pub const STATS_VERSION: u16 = 1;

/// 命中规则编号，JSON 中为 `"r1"`..`"r4"`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RuleId {
    R1,
    R2,
    R3,
    R4,
}

impl RuleId {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::R1 => "r1",
            Self::R2 => "r2",
            Self::R3 => "r3",
            Self::R4 => "r4",
        }
    }
}

/// 单列统计与命中规则。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ColumnStatRow {
    pub column_index: u32,
    pub ndv_ratio: f64,
    pub monotonic_ratio: f64,
    /// 仅展示，不参与 v2 决策。
    pub run_ratio: f64,
    pub rule: RuleId,
    pub sample_rows: u32,
}

/// `{"stats_version":1,"columns":[...]}`。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SchemaStats {
    pub stats_version: u16,
    pub columns: Vec<ColumnStatRow>,
}

impl SchemaStats {
    pub fn new(columns: Vec<ColumnStatRow>) -> Self {
        Self {
            stats_version: STATS_VERSION,
            columns,
        }
    }

    /// 由 codec profile 生成 stats（每列一行）。
    pub fn from_profile(profile: &CodecProfile) -> Self {
        let columns = profile
            .decisions
            .iter()
            .enumerate()
            .map(|(index, decision)| ColumnStatRow {
                column_index: u32::try_from(index).unwrap_or(u32::MAX),
                ndv_ratio: decision.stats.ndv_ratio,
                monotonic_ratio: decision.stats.monotonic_ratio,
                run_ratio: decision.stats.run_ratio,
                rule: decision.rule,
                sample_rows: decision.stats.sample_rows,
            })
            .collect();
        Self::new(columns)
    }
}

pub fn encode_stats_json(stats: &SchemaStats) -> Result<Vec<u8>, ProtocolError> {
    Ok(serde_json::to_vec(stats)?)
}

pub fn decode_stats_json(bytes: &[u8]) -> Result<SchemaStats, ProtocolError> {
    let stats: SchemaStats = serde_json::from_slice(bytes)?;
    if stats.stats_version != STATS_VERSION {
        return Err(ProtocolError::StatsVersionUnsupported(stats.stats_version));
    }
    Ok(stats)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> SchemaStats {
        SchemaStats::new(vec![
            ColumnStatRow {
                column_index: 0,
                ndv_ratio: 0.125,
                monotonic_ratio: 1.0,
                run_ratio: 0.5,
                rule: RuleId::R2,
                sample_rows: 2_000,
            },
            ColumnStatRow {
                column_index: 1,
                ndv_ratio: 1.0,
                monotonic_ratio: 0.0,
                run_ratio: 0.0,
                rule: RuleId::R4,
                sample_rows: 2_000,
            },
        ])
    }

    #[test]
    fn stats_json_is_deterministic() {
        let json = String::from_utf8(encode_stats_json(&sample()).unwrap()).unwrap();
        assert_eq!(
            json,
            r#"{"stats_version":1,"columns":[{"column_index":0,"ndv_ratio":0.125,"monotonic_ratio":1.0,"run_ratio":0.5,"rule":"r2","sample_rows":2000},{"column_index":1,"ndv_ratio":1.0,"monotonic_ratio":0.0,"run_ratio":0.0,"rule":"r4","sample_rows":2000}]}"#
        );
        assert_eq!(decode_stats_json(json.as_bytes()).unwrap(), sample());
    }

    #[test]
    fn rejects_future_stats_version() {
        let json = br#"{"stats_version":2,"columns":[]}"#;
        assert_eq!(
            decode_stats_json(json).unwrap_err(),
            ProtocolError::StatsVersionUnsupported(2)
        );
    }

    #[test]
    fn rule_ids_serialize_lowercase() {
        assert_eq!(serde_json::to_string(&RuleId::R1).unwrap(), "\"r1\"");
        assert_eq!(RuleId::R3.as_str(), "r3");
    }
}

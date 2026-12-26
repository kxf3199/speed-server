//! codec 声明、统计与 profile 结构（ADR-0001 v1.3.1 §3.5）。

pub mod delta;
pub mod dictionary;
pub mod plain;
pub mod profile;

use arrow::array::ArrayRef;
use arrow::datatypes::DataType;

use crate::frame::ProtocolError;

pub use delta::DeltaCodec;
pub use dictionary::DictionaryCodec;
pub use plain::PlainCodec;
pub use profile::{
    build_frame_batch, decode_data_payload, encode_data_payload, plan_profile, ProfileConfig,
};

/// codec profile 版本；规则或承载任一变更都必须 +1。
///
/// v3：字典键宽按基数选 Int8/Int16/Int32（规则表与帧层 Zstd 分级见 `payload`）。
pub const CODEC_PROFILE_VERSION: u16 = 3;

/// codec 标识；线上元数据字符串与数值联合同时存在。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum CodecId {
    Plain = 1,
    Dictionary = 2,
    Delta = 3,
    /// 保留值：v1/v2 均不使用，遇到即判不支持。
    Rle = 4,
}

impl CodecId {
    pub const ALL: [CodecId; 4] = [
        CodecId::Plain,
        CodecId::Dictionary,
        CodecId::Delta,
        CodecId::Rle,
    ];

    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    /// 枚举解码用：仅 1/2/3；`4`（rle 保留值）与未知值均返回 `None`。
    pub const fn from_u8(raw: u8) -> Option<Self> {
        match raw {
            1 => Some(Self::Plain),
            2 => Some(Self::Dictionary),
            3 => Some(Self::Delta),
            _ => None,
        }
    }

    /// 严格解析线上 CodecId：只接受 1/2/3，其余（含 4）一律报错。
    pub fn try_from_wire(raw: u8) -> Result<Self, ProtocolError> {
        match raw {
            1 => Ok(Self::Plain),
            2 => Ok(Self::Dictionary),
            3 => Ok(Self::Delta),
            4 => Err(ProtocolError::UnsupportedCodec {
                column: String::new(),
                value: "rle".to_string(),
            }),
            other => Err(ProtocolError::UnsupportedCodec {
                column: String::new(),
                value: other.to_string(),
            }),
        }
    }

    /// 写入 `Field.custom_metadata["speedteam.codec"]` 的字符串。
    pub const fn as_metadata(self) -> &'static str {
        match self {
            Self::Plain => "plain",
            Self::Dictionary => "dictionary",
            Self::Delta => "delta",
            Self::Rle => "rle",
        }
    }

    /// 解析元数据字符串；未知值与 `rle` 都判 `CODEC_PROFILE_UNSUPPORTED` 语义的错误。
    pub fn from_metadata(value: &str) -> Result<Self, ProtocolError> {
        match value {
            "plain" => Ok(Self::Plain),
            "dictionary" => Ok(Self::Dictionary),
            "delta" => Ok(Self::Delta),
            "rle" => Err(ProtocolError::UnsupportedCodec {
                column: String::new(),
                value: "rle".to_string(),
            }),
            other => Err(ProtocolError::UnsupportedCodec {
                column: String::new(),
                value: other.to_string(),
            }),
        }
    }
}

/// 单列统计（全部只统计非空值）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ColumnStats {
    pub sample_rows: u32,
    pub non_null_rows: u32,
    pub ndv_ratio: f64,
    /// 相邻非空对同向占比取较大者；null 断邻。
    pub monotonic_ratio: f64,
    /// 仅展示，不参与 v2 决策。
    pub run_ratio: f64,
}

impl ColumnStats {
    pub const ZERO: Self = Self {
        sample_rows: 0,
        non_null_rows: 0,
        ndv_ratio: 0.0,
        monotonic_ratio: 0.0,
        run_ratio: 0.0,
    };
}

/// 单列 codec 决策。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CodecDecision {
    pub codec: CodecId,
    pub rule: crate::stats::RuleId,
    pub stats: ColumnStats,
}

/// 一次会话的 codec profile。
#[derive(Debug, Clone, PartialEq)]
pub struct CodecProfile {
    pub version: u16,
    pub decisions: Vec<CodecDecision>,
}

impl CodecProfile {
    pub fn new(decisions: Vec<CodecDecision>) -> Self {
        Self {
            version: CODEC_PROFILE_VERSION,
            decisions,
        }
    }

    pub fn decision(&self, column_index: usize) -> Result<&CodecDecision, ProtocolError> {
        self.decisions.get(column_index).ok_or_else(|| {
            ProtocolError::Body(format!("missing codec decision for column {column_index}"))
        })
    }

    pub fn codecs(&self) -> impl Iterator<Item = CodecId> + '_ {
        self.decisions.iter().map(|decision| decision.codec)
    }
}

/// 编码期临时上下文（当前只需列序号与行数）。
#[derive(Debug, Default)]
pub struct EncodeScratch {
    pub column_index: usize,
    pub rows: usize,
}

/// 单列编码结果（物理承载）。
#[derive(Debug, Clone)]
pub struct EncodedColumn {
    pub array: ArrayRef,
}

/// 列 codec 抽象；帧级组装仍由 `profile::build_frame_batch` 负责。
pub trait ColumnCodec: Send + Sync {
    fn id(&self) -> CodecId;
    fn can_encode(&self, data_type: &DataType) -> bool;
    fn encode(
        &self,
        array: &ArrayRef,
        scratch: &mut EncodeScratch,
    ) -> Result<EncodedColumn, ProtocolError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codec_ids_match_contract() {
        assert_eq!(CodecId::Plain.as_u8(), 1);
        assert_eq!(CodecId::Dictionary.as_u8(), 2);
        assert_eq!(CodecId::Delta.as_u8(), 3);
        assert_eq!(CodecId::Rle.as_u8(), 4);
        for codec in [CodecId::Plain, CodecId::Dictionary, CodecId::Delta] {
            assert_eq!(CodecId::from_u8(codec.as_u8()), Some(codec));
            assert_eq!(CodecId::try_from_wire(codec.as_u8()).unwrap(), codec);
        }
        assert_eq!(CodecId::from_u8(0), None);
        assert_eq!(
            CodecId::from_u8(4),
            None,
            "rle 是保留值，不得解为可用 codec"
        );
        assert_eq!(CodecId::from_u8(5), None);
    }

    #[test]
    fn wire_ids_reject_rle_and_unknown_values() {
        assert_eq!(
            CodecId::try_from_wire(4).unwrap_err(),
            ProtocolError::UnsupportedCodec {
                column: String::new(),
                value: "rle".to_string(),
            }
        );
        assert_eq!(
            CodecId::try_from_wire(9).unwrap_err(),
            ProtocolError::UnsupportedCodec {
                column: String::new(),
                value: "9".to_string(),
            }
        );
    }

    #[test]
    fn metadata_strings_roundtrip_and_rle_is_rejected() {
        assert_eq!(CodecId::Plain.as_metadata(), "plain");
        assert_eq!(CodecId::Dictionary.as_metadata(), "dictionary");
        assert_eq!(CodecId::Delta.as_metadata(), "delta");
        assert_eq!(CodecId::Rle.as_metadata(), "rle");
        assert_eq!(CodecId::from_metadata("delta").unwrap(), CodecId::Delta);
        for value in ["rle", "bz2", ""] {
            assert!(matches!(
                CodecId::from_metadata(value),
                Err(ProtocolError::UnsupportedCodec { .. })
            ));
        }
    }
}

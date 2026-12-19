//! codec 声明（不包含具体列级编码实现）。
//!
//! 定稿口径：codec 只声明在 Arrow `Field.custom_metadata["speedteam.codec"]`，
//! 逻辑类型按物理承载推导（dictionary → value type；rle → Struct 的 values 子列类型），
//! 不额外存类型字符串。

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// codec profile 版本；规则或承载表任一变更都必须 +1。
pub const CODEC_PROFILE_VERSION: u16 = 1;

/// codec 标识；线上以 `speedteam.codec` 元数据字符串出现。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum CodecId {
    Dictionary,
    Delta,
    Rle,
    Plain,
}

impl CodecId {
    pub const ALL: [CodecId; 4] = [
        CodecId::Dictionary,
        CodecId::Delta,
        CodecId::Rle,
        CodecId::Plain,
    ];

    /// 写入 `Field.custom_metadata` 的字符串值。
    pub const fn as_metadata_value(self) -> &'static str {
        match self {
            Self::Dictionary => "dictionary",
            Self::Delta => "delta",
            Self::Rle => "rle",
            Self::Plain => "plain",
        }
    }

    pub fn from_metadata_value(value: &str) -> Option<Self> {
        match value {
            "dictionary" => Some(Self::Dictionary),
            "delta" => Some(Self::Delta),
            "rle" => Some(Self::Rle),
            "plain" => Some(Self::Plain),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metadata_values_are_stable() {
        assert_eq!(CodecId::Dictionary.as_metadata_value(), "dictionary");
        assert_eq!(CodecId::Delta.as_metadata_value(), "delta");
        assert_eq!(CodecId::Rle.as_metadata_value(), "rle");
        assert_eq!(CodecId::Plain.as_metadata_value(), "plain");
        for codec in CodecId::ALL {
            assert_eq!(
                CodecId::from_metadata_value(codec.as_metadata_value()),
                Some(codec)
            );
        }
        assert_eq!(CodecId::from_metadata_value("bogus"), None);
    }

    #[test]
    fn serializes_as_metadata_value() {
        assert_eq!(
            serde_json::to_string(&CodecId::Dictionary).unwrap(),
            "\"dictionary\""
        );
    }
}

//! SCHEMA 相关骨架：codec 声明读取与 schema_hash。
//!
//! 明确未实现（等 ADR v1.1 定稿）：SCHEMA payload 的组装/解析（含 Arrow IPC 序列化、
//! `speedteam.schema_version` 等元数据写入）。本文件只提供定稿口径中已经确定的两件事：
//! 1. codec 声明位于 `Field.custom_metadata["speedteam.codec"]`，逻辑类型按物理承载推导；
//! 2. `schema_hash` = SHA-256(SCHEMA payload) 前 8 字节，天然覆盖 codec 声明。

use arrow::datatypes::{Field, Schema};
use sha2::{Digest, Sha256};

use crate::codec::CodecId;
use crate::frame::ProtocolError;

/// codec 声明在 Arrow Field 元数据中的 key。
pub const CODEC_METADATA_KEY: &str = "speedteam.codec";
/// schema 版本元数据 key（仅约定，写入逻辑随 SCHEMA payload 一起留到 v1.1）。
pub const SCHEMA_VERSION_METADATA_KEY: &str = "speedteam.schema_version";
/// codec profile 版本元数据 key（同理）。
pub const CODEC_PROFILE_VERSION_METADATA_KEY: &str = "speedteam.codec_profile_version";

/// SHA-256 前 8 字节的 schema 指纹。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SchemaHash(pub [u8; 8]);

impl SchemaHash {
    /// 16 位小写十六进制。
    pub fn to_hex(self) -> String {
        self.0.iter().map(|byte| format!("{byte:02x}")).collect()
    }
}

impl std::fmt::Display for SchemaHash {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.to_hex())
    }
}

/// 对完整 SCHEMA payload 取 SHA-256 并截断前 8 字节。
///
/// payload 内含 Arrow schema 的 codec 声明，因此 hash 天然覆盖 codec 声明。
pub fn schema_hash(payload: &[u8]) -> SchemaHash {
    let digest = Sha256::digest(payload);
    let mut out = [0u8; 8];
    out.copy_from_slice(&digest[..8]);
    SchemaHash(out)
}

/// 读取单列的 codec 声明。
pub fn codec_id_from_field(field: &Field) -> Result<CodecId, ProtocolError> {
    let value = field.metadata().get(CODEC_METADATA_KEY).ok_or_else(|| {
        ProtocolError::MissingCodecMetadata {
            column: field.name().clone(),
            key: CODEC_METADATA_KEY.to_string(),
        }
    })?;
    CodecId::from_metadata_value(value).ok_or_else(|| ProtocolError::InvalidCodecMetadata {
        column: field.name().clone(),
        value: value.clone(),
    })
}

/// 按 schema 字段顺序读取全部 codec 声明。
pub fn column_codecs(schema: &Schema) -> Result<Vec<CodecId>, ProtocolError> {
    schema
        .fields()
        .iter()
        .map(|f| codec_id_from_field(f))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use arrow::datatypes::DataType;
    use std::collections::HashMap;

    fn field_with_metadata(value: Option<&str>) -> Field {
        let mut metadata = HashMap::new();
        if let Some(value) = value {
            metadata.insert(CODEC_METADATA_KEY.to_string(), value.to_string());
        }
        Field::new("c1", DataType::Int64, true).with_metadata(metadata)
    }

    #[test]
    fn schema_hash_uses_sha256_prefix() {
        // SHA-256("") = e3b0c44298fc1c149afbf4c8996fb924...
        assert_eq!(schema_hash(b"").to_hex(), "e3b0c44298fc1c14");
        // SHA-256("abc") = ba7816bf8f01cfea414140de5dae2223...
        assert_eq!(schema_hash(b"abc").to_hex(), "ba7816bf8f01cfea");
        assert_eq!(schema_hash(b"abc").0.len(), 8);
    }

    #[test]
    fn schema_hash_changes_when_codec_declaration_changes() {
        let plain = b"[{\"name\":\"c1\",\"metadata\":{\"speedteam.codec\":\"plain\"}}]";
        let rle = b"[{\"name\":\"c1\",\"metadata\":{\"speedteam.codec\":\"rle\"}}]";
        assert_ne!(schema_hash(plain), schema_hash(rle));
    }

    #[test]
    fn reads_codec_declaration_from_field_metadata() {
        assert_eq!(
            codec_id_from_field(&field_with_metadata(Some("dictionary"))).unwrap(),
            CodecId::Dictionary
        );
        assert_eq!(
            codec_id_from_field(&field_with_metadata(Some("rle"))).unwrap(),
            CodecId::Rle
        );
    }

    #[test]
    fn missing_or_invalid_codec_declaration_is_an_error() {
        assert_eq!(
            codec_id_from_field(&field_with_metadata(None)).unwrap_err(),
            ProtocolError::MissingCodecMetadata {
                column: "c1".to_string(),
                key: CODEC_METADATA_KEY.to_string(),
            }
        );
        assert_eq!(
            codec_id_from_field(&field_with_metadata(Some("bz2"))).unwrap_err(),
            ProtocolError::InvalidCodecMetadata {
                column: "c1".to_string(),
                value: "bz2".to_string(),
            }
        );
    }

    #[test]
    fn reads_column_codecs_in_field_order() {
        let schema = Schema::new(vec![
            field_with_metadata(Some("plain")),
            Field::new("c2", DataType::Utf8, true).with_metadata(HashMap::from([(
                CODEC_METADATA_KEY.to_string(),
                "dictionary".to_string(),
            )])),
        ]);
        assert_eq!(
            column_codecs(&schema).unwrap(),
            vec![CodecId::Plain, CodecId::Dictionary]
        );
    }
}

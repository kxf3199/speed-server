//! SCHEMA 段：metadata、schema message、schema_hash 与 stats 容器（ADR-0001 v1.3.1 §3.4）。
//!
//! 载荷明文：`[4B schema_msg_len][schema message][4B stats_len][stats JSON]`。
//! `schema_hash` 只对 **schema message 段** 取 SHA-256 前 8 字节（按 u64 LE 使用），
//! 不含 4 B 长度前缀、不含 stats 段。

use std::sync::Arc;

use arrow::datatypes::{DataType, Field, Metadata, Schema, SchemaRef, TimeUnit};
use arrow::ipc::reader::StreamReader;
use arrow::ipc::writer::StreamWriter;
use sha2::{Digest, Sha256};

use crate::codec::{CodecId, CodecProfile, CODEC_PROFILE_VERSION};
use crate::frame::{ProtocolError, MAX_PAYLOAD_UNCOMPRESSED};
use crate::stats::{decode_stats_json, encode_stats_json, SchemaStats};

/// ADR 要求的最低 arrow-rs 版本（Cargo.lock 必须锁定）。
pub const ARROW_RS_MIN: (u16, u16, u16) = (60, 0, 0);

/// codec 声明 key（每个 Field 一个）。
pub const CODEC_METADATA_KEY: &str = "speedteam.codec";
/// schema 版本 key（`Schema.metadata`，权威源）。
pub const SCHEMA_VERSION_METADATA_KEY: &str = "speedteam.schema_version";
/// codec profile 版本 key（`Schema.metadata`）。
pub const CODEC_PROFILE_VERSION_METADATA_KEY: &str = "speedteam.codec_profile_version";

const IPC_EOS: [u8; 8] = [0xFF, 0xFF, 0xFF, 0xFF, 0, 0, 0, 0];

/// SHA-256 前 8 字节，按 `u64` LE 使用。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SchemaHash(pub u64);

impl SchemaHash {
    /// 16 位小写十六进制，供响应头与 `frameKey` 使用。
    pub fn to_hex(self) -> String {
        format!("{:016x}", self.0)
    }
}

impl std::fmt::Display for SchemaHash {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.to_hex())
    }
}

/// 对 schema message 段取 SHA-256 前 8 字节。
pub fn schema_hash(schema_message: &[u8]) -> SchemaHash {
    let digest = Sha256::digest(schema_message);
    let mut prefix = [0u8; 8];
    prefix.copy_from_slice(&digest[..8]);
    SchemaHash(u64::from_le_bytes(prefix))
}

/// 编码单条 Arrow IPC schema message（含 IPC 长度帧，`schema_hash` 的输入就是它）。
pub fn encode_schema_message(schema: &SchemaRef) -> Result<Vec<u8>, ProtocolError> {
    let writer = StreamWriter::try_new(Vec::new(), schema.as_ref())?;
    let mut bytes = writer.into_inner()?;
    if bytes.ends_with(&IPC_EOS) {
        bytes.truncate(bytes.len() - IPC_EOS.len());
    }
    if bytes.is_empty() {
        return Err(ProtocolError::SchemaBodyMalformed(
            "schema message is empty",
        ));
    }
    Ok(bytes)
}

/// 从 schema message 段解析出 Arrow Schema（bench / 单测）。
pub fn decode_schema_message(schema_message: &[u8]) -> Result<SchemaRef, ProtocolError> {
    let mut stream = Vec::with_capacity(schema_message.len() + IPC_EOS.len());
    stream.extend_from_slice(schema_message);
    stream.extend_from_slice(&IPC_EOS);
    let reader = StreamReader::try_new(std::io::Cursor::new(stream), None)?;
    Ok(reader.schema())
}

/// 读取 `Schema.metadata["speedteam.schema_version"]`。
pub fn schema_version(schema: &Schema) -> Result<u32, ProtocolError> {
    schema
        .metadata()
        .get(SCHEMA_VERSION_METADATA_KEY)
        .ok_or(ProtocolError::InvalidSchemaVersion)?
        .parse::<u32>()
        .map_err(|_| ProtocolError::InvalidSchemaVersion)
}

/// 读取并要求 `codec_profile_version == 2`。
pub fn codec_profile_version(schema: &Schema) -> Result<u16, ProtocolError> {
    let version = schema
        .metadata()
        .get(CODEC_PROFILE_VERSION_METADATA_KEY)
        .ok_or(ProtocolError::UnsupportedCodecProfile(0))?
        .parse::<u16>()
        .map_err(|_| ProtocolError::UnsupportedCodecProfile(0))?;
    if version != CODEC_PROFILE_VERSION {
        return Err(ProtocolError::UnsupportedCodecProfile(version));
    }
    Ok(version)
}

/// 读取单列 codec；缺失、`rle`、未知值都报错。
pub fn codec_id_from_field(field: &Field) -> Result<CodecId, ProtocolError> {
    let value = field.metadata().get(CODEC_METADATA_KEY).ok_or_else(|| {
        ProtocolError::MissingCodecMetadata {
            column: field.name().clone(),
            key: CODEC_METADATA_KEY.to_string(),
        }
    })?;
    CodecId::from_metadata(value).map_err(|error| match error {
        ProtocolError::UnsupportedCodec { value, .. } => ProtocolError::UnsupportedCodec {
            column: field.name().clone(),
            value,
        },
        other => other,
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

/// 逻辑类型（由物理承载 + codec 推导，不落盘字符串）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LogicalType {
    Int8,
    Int16,
    Int32,
    Int64,
    UInt8,
    UInt16,
    UInt32,
    UInt64,
    Float16,
    Float32,
    Float64,
    Bool,
    Utf8,
    Binary,
    Date32,
    Date64,
    Time32(TimeUnit),
    Time64(TimeUnit),
    Timestamp(TimeUnit),
    Decimal128(u8, i8),
    Decimal256(u8, i8),
}

/// 各帧的首行逻辑类型（dictionary 取 value type，delta/plain 取物理类型）。
pub fn logical_type(field: &Field) -> Result<LogicalType, ProtocolError> {
    let codec = codec_id_from_field(field)?;
    let data_type = match (codec, field.data_type()) {
        (CodecId::Dictionary, DataType::Dictionary(_, value)) => value.as_ref(),
        (CodecId::Rle, _) => {
            return Err(ProtocolError::UnsupportedCodec {
                column: field.name().clone(),
                value: "rle".to_string(),
            })
        }
        (_, data_type) => data_type,
    };
    logical_type_of_data_type(data_type)
}

fn logical_type_of_data_type(data_type: &DataType) -> Result<LogicalType, ProtocolError> {
    Ok(match data_type {
        DataType::Int8 => LogicalType::Int8,
        DataType::Int16 => LogicalType::Int16,
        DataType::Int32 => LogicalType::Int32,
        DataType::Int64 => LogicalType::Int64,
        DataType::UInt8 => LogicalType::UInt8,
        DataType::UInt16 => LogicalType::UInt16,
        DataType::UInt32 => LogicalType::UInt32,
        DataType::UInt64 => LogicalType::UInt64,
        DataType::Float16 => LogicalType::Float16,
        DataType::Float32 => LogicalType::Float32,
        DataType::Float64 => LogicalType::Float64,
        DataType::Boolean => LogicalType::Bool,
        DataType::Utf8 | DataType::LargeUtf8 => LogicalType::Utf8,
        DataType::Binary | DataType::LargeBinary | DataType::FixedSizeBinary(_) => {
            LogicalType::Binary
        }
        DataType::Date32 => LogicalType::Date32,
        DataType::Date64 => LogicalType::Date64,
        DataType::Time32(unit) => LogicalType::Time32(*unit),
        DataType::Time64(unit) => LogicalType::Time64(*unit),
        DataType::Timestamp(unit, _) => LogicalType::Timestamp(*unit),
        DataType::Decimal128(precision, scale) => LogicalType::Decimal128(*precision, *scale),
        DataType::Decimal256(precision, scale) => LogicalType::Decimal256(*precision, *scale),
        other => {
            return Err(ProtocolError::UnsupportedLogicalType(other.to_string()));
        }
    })
}

/// 构造会话 schema：写入 version / profile / 每列 codec，dictionary 列改物理类型。
///
/// 说明：arrow-rs 60 起 `DictionaryBatch.id` 由 IPC writer 按「字典列出现顺序」递增分配，
/// 这里把同一序号写进 `Field.dict_id`，保证 schema 声明与实际消息一致。
#[allow(deprecated)]
pub fn build_codec_schema(
    schema: &SchemaRef,
    schema_version: u32,
    profile: &CodecProfile,
) -> Result<SchemaRef, ProtocolError> {
    if schema.fields().len() != profile.decisions.len() {
        return Err(ProtocolError::Body(format!(
            "profile has {} decisions for {} fields",
            profile.decisions.len(),
            schema.fields().len()
        )));
    }

    let mut fields = Vec::with_capacity(schema.fields().len());
    let mut dictionary_id = 0i64;
    for (field, decision) in schema.fields().iter().zip(&profile.decisions) {
        let mut metadata: Metadata = field.metadata().clone();
        metadata.insert(CODEC_METADATA_KEY, decision.codec.as_metadata());

        let output = match decision.codec {
            CodecId::Dictionary => {
                // profile v3：键宽按样本基数选，必须与 `build_frame_batch` 完全一致。
                let data_type = DataType::Dictionary(
                    Box::new(crate::codec::dictionary::key_type_for(&decision.stats)),
                    Box::new(field.data_type().clone()),
                );
                let output = Field::new_dict(
                    field.name(),
                    data_type,
                    field.is_nullable(),
                    dictionary_id,
                    false,
                );
                dictionary_id += 1;
                output
            }
            CodecId::Rle => {
                return Err(ProtocolError::UnsupportedCodec {
                    column: field.name().clone(),
                    value: "rle".to_string(),
                })
            }
            CodecId::Plain | CodecId::Delta => {
                Field::new(field.name(), field.data_type().clone(), field.is_nullable())
            }
        };
        fields.push(output.with_metadata(metadata));
    }

    let mut metadata = schema.metadata().clone();
    metadata.insert(SCHEMA_VERSION_METADATA_KEY, schema_version.to_string());
    metadata.insert(
        CODEC_PROFILE_VERSION_METADATA_KEY,
        CODEC_PROFILE_VERSION.to_string(),
    );

    Ok(Arc::new(Schema::new_with_metadata(fields, metadata)))
}

/// 组装 SCHEMA 载荷明文。
pub fn encode_schema_body(
    schema_message: &[u8],
    stats: Option<&SchemaStats>,
) -> Result<Vec<u8>, ProtocolError> {
    let schema_len = u32::try_from(schema_message.len())
        .map_err(|_| ProtocolError::SchemaBodyMalformed("schema message exceeds u32 length"))?;
    let stats_bytes = match stats {
        Some(stats) => encode_stats_json(stats)?,
        None => Vec::new(),
    };
    let stats_len = u32::try_from(stats_bytes.len())
        .map_err(|_| ProtocolError::SchemaBodyMalformed("stats exceeds u32 length"))?;

    let total = 4 + schema_message.len() + 4 + stats_bytes.len();
    if total > MAX_PAYLOAD_UNCOMPRESSED as usize {
        return Err(ProtocolError::UncompressedTooLarge(
            u32::try_from(total).unwrap_or(u32::MAX),
        ));
    }

    let mut body = Vec::with_capacity(total);
    body.extend_from_slice(&schema_len.to_le_bytes());
    body.extend_from_slice(schema_message);
    body.extend_from_slice(&stats_len.to_le_bytes());
    body.extend_from_slice(&stats_bytes);
    Ok(body)
}

/// 解析后的 SCHEMA 载荷。
#[derive(Debug, Clone, PartialEq)]
pub struct SchemaBody {
    pub schema_message: Vec<u8>,
    pub stats: Option<SchemaStats>,
}

/// 解析 SCHEMA 载荷明文；`stats_len = 0` 时 `stats` 为 None。
pub fn decode_schema_body(body: &[u8]) -> Result<SchemaBody, ProtocolError> {
    if body.len() < 8 {
        return Err(ProtocolError::SchemaBodyMalformed(
            "body shorter than 8 bytes",
        ));
    }
    let schema_len = u32::from_le_bytes(body[0..4].try_into().expect("slice is 4 bytes")) as usize;
    let schema_start: usize = 4;
    let schema_end = schema_start
        .checked_add(schema_len)
        .ok_or(ProtocolError::SchemaBodyMalformed("schema length overflow"))?;
    if schema_end + 4 > body.len() {
        return Err(ProtocolError::SchemaBodyMalformed(
            "schema length exceeds body",
        ));
    }
    let schema_message = body[schema_start..schema_end].to_vec();

    let stats_len = u32::from_le_bytes(
        body[schema_end..schema_end + 4]
            .try_into()
            .expect("slice is 4 bytes"),
    ) as usize;
    let stats_start: usize = schema_end + 4;
    let stats_end = stats_start
        .checked_add(stats_len)
        .ok_or(ProtocolError::SchemaBodyMalformed("stats length overflow"))?;
    if stats_end > body.len() {
        return Err(ProtocolError::SchemaBodyMalformed(
            "stats length exceeds body",
        ));
    }
    if stats_end != body.len() {
        return Err(ProtocolError::SchemaBodyMalformed(
            "trailing bytes after stats",
        ));
    }

    let stats = if stats_len == 0 {
        None
    } else {
        Some(decode_stats_json(&body[stats_start..stats_end])?)
    };
    Ok(SchemaBody {
        schema_message,
        stats,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::{CodecDecision, ColumnStats};
    use crate::stats::{ColumnStatRow, RuleId};
    use arrow::datatypes::Field;

    fn schema_with_codecs() -> SchemaRef {
        let metadata = Metadata::new()
            .with(SCHEMA_VERSION_METADATA_KEY, "1")
            .with(CODEC_PROFILE_VERSION_METADATA_KEY, "3");
        Arc::new(Schema::new_with_metadata(
            vec![
                Field::new("category", DataType::Utf8, true)
                    .with_metadata(Metadata::new().with(CODEC_METADATA_KEY, "dictionary")),
                Field::new("counter", DataType::Int32, true)
                    .with_metadata(Metadata::new().with(CODEC_METADATA_KEY, "delta")),
                Field::new("ratio", DataType::Float64, true)
                    .with_metadata(Metadata::new().with(CODEC_METADATA_KEY, "plain")),
            ],
            metadata,
        ))
    }

    fn profile_for(schema: &SchemaRef) -> CodecProfile {
        let decisions = schema
            .fields()
            .iter()
            .map(|field| CodecDecision {
                codec: codec_id_from_field(field).unwrap(),
                rule: RuleId::R4,
                stats: ColumnStats::ZERO,
            })
            .collect();
        CodecProfile::new(decisions)
    }

    #[test]
    fn schema_hash_uses_sha256_prefix_as_u64_le() {
        // SHA-256("abc") = ba7816bf8f01cfea...
        assert_eq!(
            schema_hash(b"abc").to_hex(),
            format!(
                "{:016x}",
                u64::from_le_bytes([0xba, 0x78, 0x16, 0xbf, 0x8f, 0x01, 0xcf, 0xea])
            )
        );
        // SHA-256("") = e3b0c44298fc1c14...
        assert_eq!(
            schema_hash(b"").to_hex(),
            format!(
                "{:016x}",
                u64::from_le_bytes([0xe3, 0xb0, 0xc4, 0x42, 0x98, 0xfc, 0x1c, 0x14])
            )
        );
    }

    #[test]
    fn schema_hash_changes_with_codec_declaration_but_not_metadata_order() {
        let first = schema_with_codecs();
        let mut fields_a: Vec<Field> = first.fields().iter().map(|f| f.as_ref().clone()).collect();
        fields_a[0] = fields_a[0].clone().with_metadata(
            Metadata::new()
                .with("aaa", "2")
                .with(CODEC_METADATA_KEY, "dictionary")
                .with("zzz", "1"),
        );
        let mut fields_b: Vec<Field> = first.fields().iter().map(|f| f.as_ref().clone()).collect();
        // 逆序插入同一组 metadata，编码结果必须一致（arrow-rs 60 的 Metadata 为 BTreeMap）。
        fields_b[0] = fields_b[0].clone().with_metadata(
            Metadata::new()
                .with("zzz", "1")
                .with(CODEC_METADATA_KEY, "dictionary")
                .with("aaa", "2"),
        );
        let schema_a = Arc::new(Schema::new_with_metadata(
            fields_a,
            first.metadata().clone(),
        ));
        let schema_b = Arc::new(Schema::new_with_metadata(
            fields_b,
            first.metadata().clone(),
        ));
        assert_eq!(
            encode_schema_message(&schema_a).unwrap(),
            encode_schema_message(&schema_b).unwrap()
        );

        let mut changed_fields: Vec<Field> =
            first.fields().iter().map(|f| f.as_ref().clone()).collect();
        changed_fields[0] = changed_fields[0]
            .clone()
            .with_metadata(Metadata::new().with(CODEC_METADATA_KEY, "plain"));
        let changed = Arc::new(Schema::new_with_metadata(
            changed_fields,
            first.metadata().clone(),
        ));
        assert_ne!(
            schema_hash(&encode_schema_message(&schema_a).unwrap()),
            schema_hash(&encode_schema_message(&changed).unwrap())
        );
    }

    #[test]
    fn schema_message_roundtrip() {
        let schema = schema_with_codecs();
        let message = encode_schema_message(&schema).unwrap();
        let decoded = decode_schema_message(&message).unwrap();
        assert_eq!(decoded.fields().len(), 3);
        assert_eq!(decoded.field(0).name(), "category");
        assert_eq!(
            decoded
                .field(0)
                .metadata()
                .get(CODEC_METADATA_KEY)
                .map(String::as_str),
            Some("dictionary")
        );
        assert_eq!(schema_version(&decoded).unwrap(), 1);
        assert_eq!(codec_profile_version(&decoded).unwrap(), 3);
        assert_eq!(column_codecs(&decoded).unwrap().len(), 3);
    }

    #[test]
    fn schema_message_encoding_is_deterministic() {
        let schema = schema_with_codecs();
        let first = encode_schema_message(&schema).unwrap();
        let second = encode_schema_message(&schema).unwrap();
        assert_eq!(first, second);
        assert_eq!(schema_hash(&first), schema_hash(&second));
    }

    #[test]
    fn schema_body_roundtrip_with_and_without_stats() {
        let schema = schema_with_codecs();
        let message = encode_schema_message(&schema).unwrap();

        let body = encode_schema_body(&message, None).unwrap();
        assert_eq!(&body[0..4], &(message.len() as u32).to_le_bytes());
        assert_eq!(&body[4 + message.len()..8 + message.len()], &[0, 0, 0, 0]);
        let decoded = decode_schema_body(&body).unwrap();
        assert_eq!(decoded.schema_message, message);
        assert_eq!(decoded.stats, None);

        let stats = SchemaStats::new(vec![ColumnStatRow {
            column_index: 0,
            ndv_ratio: 0.1,
            monotonic_ratio: 0.0,
            run_ratio: 0.2,
            rule: RuleId::R2,
            sample_rows: 6,
        }]);
        let body = encode_schema_body(&message, Some(&stats)).unwrap();
        let decoded = decode_schema_body(&body).unwrap();
        assert_eq!(decoded.stats, Some(stats.clone()));
        assert!(decoded.stats.unwrap() != SchemaStats::new(vec![]));
    }

    #[test]
    fn schema_body_rejects_malformed_lengths() {
        let message = encode_schema_message(&schema_with_codecs()).unwrap();
        let body = encode_schema_body(&message, None).unwrap();

        let mut truncated = body.clone();
        truncated.truncate(4 + message.len());
        assert!(matches!(
            decode_schema_body(&truncated),
            Err(ProtocolError::SchemaBodyMalformed(_))
        ));

        let mut too_long = body.clone();
        too_long[0..4].copy_from_slice(&(message.len() as u32 + 1).to_le_bytes());
        assert!(matches!(
            decode_schema_body(&too_long),
            Err(ProtocolError::SchemaBodyMalformed(_))
        ));

        let mut trailing = body.clone();
        trailing.push(0);
        assert!(matches!(
            decode_schema_body(&trailing),
            Err(ProtocolError::SchemaBodyMalformed(_))
        ));
    }

    #[test]
    #[allow(deprecated)]
    fn build_codec_schema_writes_metadata_and_dictionary_fields() {
        let schema = Arc::new(Schema::new(vec![
            Field::new("category", DataType::Utf8, true),
            Field::new("counter", DataType::Int32, true),
        ]));
        let profile = profile_for(&schema_with_codecs());
        // profile_for 用了 3 列 schema，这里单独构造 2 列 profile。
        let profile = CodecProfile::new(profile.decisions[..2].to_vec());
        let built = build_codec_schema(&schema, 3, &profile).unwrap();

        assert_eq!(schema_version(&built).unwrap(), 3);
        assert_eq!(codec_profile_version(&built).unwrap(), 3);
        assert_eq!(
            built.field(0).data_type(),
            &DataType::Dictionary(Box::new(DataType::Int8), Box::new(DataType::Utf8))
        );
        assert_eq!(built.field(0).dict_id(), Some(0));
        assert_eq!(
            built
                .field(1)
                .metadata()
                .get(CODEC_METADATA_KEY)
                .map(String::as_str),
            Some("delta")
        );
    }

    #[test]
    fn logical_type_derives_from_physical_carrier() {
        let dict = Field::new(
            "d",
            DataType::Dictionary(Box::new(DataType::Int32), Box::new(DataType::Utf8)),
            true,
        )
        .with_metadata(Metadata::new().with(CODEC_METADATA_KEY, "dictionary"));
        assert_eq!(logical_type(&dict).unwrap(), LogicalType::Utf8);

        let delta = Field::new("t", DataType::Timestamp(TimeUnit::Millisecond, None), true)
            .with_metadata(Metadata::new().with(CODEC_METADATA_KEY, "delta"));
        assert_eq!(
            logical_type(&delta).unwrap(),
            LogicalType::Timestamp(TimeUnit::Millisecond)
        );

        let plain_decimal = Field::new("p", DataType::Decimal128(18, 2), true)
            .with_metadata(Metadata::new().with(CODEC_METADATA_KEY, "plain"));
        assert_eq!(
            logical_type(&plain_decimal).unwrap(),
            LogicalType::Decimal128(18, 2)
        );
    }

    #[test]
    fn codec_profile_version_must_be_two() {
        let metadata = Metadata::new()
            .with(SCHEMA_VERSION_METADATA_KEY, "1")
            .with(CODEC_PROFILE_VERSION_METADATA_KEY, "1");
        let schema =
            Schema::new_with_metadata(vec![Field::new("a", DataType::Int32, true)], metadata);
        assert_eq!(
            codec_profile_version(&schema).unwrap_err(),
            ProtocolError::UnsupportedCodecProfile(1)
        );

        let mut field = Field::new("a", DataType::Int32, true);
        field = field.with_metadata(Metadata::new().with(CODEC_METADATA_KEY, "rle"));
        let schema = Schema::new(vec![field]);
        assert!(matches!(
            codec_id_from_field(schema.field(0)).unwrap_err(),
            ProtocolError::UnsupportedCodec { value, .. } if value == "rle"
        ));
    }
}

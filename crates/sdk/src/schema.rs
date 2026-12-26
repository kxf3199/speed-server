//! Schema 类型与列描述（契约 §2.1）。
//!
//! schema 只解析一次；`schema_hash` 由服务端计算（SHA-256 前 8 B，u64 LE），
//! 客户端只做不透明比较。列顺序与线上一致。

use arrow::datatypes::{DataType, SchemaRef};
use speedteam_protocol::{
    codec_profile_version, column_codecs, decode_schema_message, encode_schema_message,
    logical_type, schema_hash, schema_version, LogicalType,
};

use crate::codec::Codec;
use crate::error::{ErrorContext, SdkError};

pub use speedteam_protocol::SchemaHash;

/// 单列描述（顺序与线上列顺序一致）。
#[derive(Debug, Clone, PartialEq)]
pub struct ColumnDescriptor {
    pub ordinal: u16,
    pub name: String,
    pub arrow_type: DataType,
    /// 由物理承载 + codec 推导的逻辑类型（dictionary 取 value type）。
    pub logical_type: LogicalType,
    pub nullable: bool,
    pub codec: Codec,
    /// 字典基数默认不下发（stats 可选），保留字段供上层填充。
    pub dictionary_ndv: Option<u64>,
}

/// 会话 schema 句柄。
#[derive(Debug, Clone)]
pub struct SchemaHandle {
    schema: SchemaRef,
    schema_message: Vec<u8>,
    hash: SchemaHash,
    version: u32,
    profile_version: u16,
    columns: Vec<ColumnDescriptor>,
}

impl SchemaHandle {
    /// 解析流首下发的 Arrow IPC schema message（SCHEMA 载荷中的 schema message 段）。
    pub fn from_ipc(bytes: &[u8]) -> Result<Self, SdkError> {
        let schema = decode_schema_message(bytes)
            .map_err(|error| SdkError::from_protocol(error, ErrorContext::default()))?;
        Self::from_schema_with_message(schema, bytes.to_vec())
    }

    /// 由写端 Arrow Schema 构造：写 IPC（含 metadata 排序）并计算 hash。
    pub fn from_schema(schema: SchemaRef) -> Result<Self, SdkError> {
        let schema_message = encode_schema_message(&schema)
            .map_err(|error| SdkError::from_protocol(error, ErrorContext::default()))?;
        Self::from_schema_with_message(schema, schema_message)
    }

    fn from_schema_with_message(
        schema: SchemaRef,
        schema_message: Vec<u8>,
    ) -> Result<Self, SdkError> {
        let context = ErrorContext::default();
        let version = schema_version(schema.as_ref())
            .map_err(|error| SdkError::from_protocol(error, context.clone()))?;
        let profile_version = codec_profile_version(schema.as_ref())
            .map_err(|error| SdkError::from_protocol(error, context.clone()))?;
        // 缺失 codec 或出现 rle / 未知值都在这里拒绝（ADR §3.5）。
        let codecs = column_codecs(schema.as_ref())
            .map_err(|error| SdkError::from_protocol(error, context.clone()))?;

        let mut columns = Vec::with_capacity(schema.fields().len());
        for (ordinal, (field, codec_id)) in schema.fields().iter().zip(&codecs).enumerate() {
            let codec = Codec::from_id(*codec_id)?;
            let logical = logical_type(field)
                .map_err(|error| SdkError::from_protocol(error, context.clone()))?;
            columns.push(ColumnDescriptor {
                ordinal: ordinal as u16,
                name: field.name().clone(),
                arrow_type: field.data_type().clone(),
                logical_type: logical,
                nullable: field.is_nullable(),
                codec,
                dictionary_ndv: None,
            });
        }

        let hash = schema_hash(&schema_message);
        Ok(Self {
            schema,
            schema_message,
            hash,
            version,
            profile_version,
            columns,
        })
    }

    pub fn schema(&self) -> &SchemaRef {
        &self.schema
    }

    /// schema message 段原样字节（DATA 帧解码上下文 / SCHEMA 帧写出）。
    pub fn schema_message(&self) -> &[u8] {
        &self.schema_message
    }

    pub fn schema_hash(&self) -> SchemaHash {
        self.hash
    }

    pub fn schema_version(&self) -> u32 {
        self.version
    }

    pub fn codec_profile_version(&self) -> u16 {
        self.profile_version
    }

    pub fn columns(&self) -> &[ColumnDescriptor] {
        &self.columns
    }

    pub fn column(&self, name: &str) -> Option<&ColumnDescriptor> {
        self.columns.iter().find(|column| column.name == name)
    }

    /// 便捷构造：写端先按 profile 生成物理 schema，再交给 StreamWriter。
    pub fn from_physical_schema(schema: SchemaRef) -> Result<Self, SdkError> {
        Self::from_schema(schema)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use arrow::array::{ArrayRef, Int32Array, StringArray};
    use arrow::datatypes::{Field, Schema};
    use arrow::record_batch::RecordBatch;
    use speedteam_protocol::{
        build_codec_schema, plan_profile, ProfileConfig, CODEC_PROFILE_VERSION,
    };

    use super::*;
    use crate::error::ErrorCode;

    fn sample_schema() -> SchemaRef {
        Arc::new(Schema::new(vec![
            Field::new("id", DataType::Int32, false),
            Field::new("region", DataType::Utf8, true),
        ]))
    }

    fn physical_schema() -> SchemaRef {
        let batch = RecordBatch::try_new(
            sample_schema(),
            vec![
                Arc::new(Int32Array::from_iter_values(0..100)) as ArrayRef,
                Arc::new(StringArray::from_iter_values((0..100).map(|_| "cn-east"))) as ArrayRef,
            ],
        )
        .unwrap();
        let profile = plan_profile(&batch, &ProfileConfig::default());
        build_codec_schema(&sample_schema(), 1, &profile).unwrap()
    }

    #[test]
    fn parses_columns_and_hash_from_ipc_message() {
        let physical = physical_schema();
        let message = encode_schema_message(&physical).unwrap();
        let handle = SchemaHandle::from_ipc(&message).unwrap();

        assert_eq!(handle.schema_version(), 1);
        assert_eq!(handle.codec_profile_version(), CODEC_PROFILE_VERSION);
        assert_eq!(
            handle.schema_hash(),
            speedteam_protocol::schema_hash(&message)
        );
        assert_eq!(handle.schema_message(), message.as_slice());

        let columns = handle.columns();
        assert_eq!(columns.len(), 2);
        assert_eq!(columns[0].name, "id");
        assert_eq!(columns[0].codec, Codec::Delta);
        assert_eq!(columns[1].name, "region");
        assert_eq!(columns[1].codec, Codec::Dictionary);
        assert_eq!(columns[1].logical_type, LogicalType::Utf8);
        assert_eq!(handle.column("region").unwrap().ordinal, 1);
        assert!(handle.column("missing").is_none());
    }

    #[test]
    fn hash_is_stable_across_repeated_encoding() {
        let physical = physical_schema();
        let first = SchemaHandle::from_schema(physical.clone()).unwrap();
        let second = SchemaHandle::from_schema(physical).unwrap();
        assert_eq!(first.schema_hash(), second.schema_hash());
        assert_eq!(first.schema_message(), second.schema_message());
    }

    #[test]
    fn rejects_ipc_without_codec_profile() {
        // 只带 schema_version，不带 codec_profile_version → 必须按 profile 不支持拒绝。
        let fields = sample_schema().fields().clone();
        let mut metadata = std::collections::HashMap::new();
        metadata.insert(
            speedteam_protocol::SCHEMA_VERSION_METADATA_KEY.to_string(),
            "1".to_string(),
        );
        let schema = Arc::new(Schema::new_with_metadata(fields, metadata));
        let message = encode_schema_message(&schema).unwrap();
        let error = SchemaHandle::from_ipc(&message).unwrap_err();
        // v0.6：codec profile 版本不支持归到 CODEC_PROFILE_UNSUPPORTED → SCS-SCHEMA-004。
        assert_eq!(error.code, ErrorCode::CodecProfileUnsupported);
        assert!(
            error.codec_profile_version.is_some(),
            "必须带出 codecProfileVersion"
        );
    }
}

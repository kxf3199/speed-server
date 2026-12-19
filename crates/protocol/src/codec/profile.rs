//! codec 规则表 v2 与 DATA 载荷编解码。
//!
//! 规则（按序判定，命中即停）：
//! - r1：Decimal128/256、Float16/32/64 → plain（强制）；
//! - r2：Utf8/LargeUtf8/Binary 且 `ndv_ratio < 0.5` → dictionary；
//! - r3：delta 白名单 + `monotonic_ratio >= 0.95` + §3.5.1 范围约束 → delta；
//! - r4：其余 → plain。

use std::collections::HashSet;
use std::sync::Arc;

use arrow::array::{Array, ArrayRef, Int64Array, RecordBatch};
use arrow::compute::{cast, concat_batches};
use arrow::datatypes::{DataType, Field, Schema};
use arrow::ipc::reader::StreamReader;
use arrow::ipc::writer::{write_message, DictionaryTracker, IpcDataGenerator, IpcWriteOptions};
use arrow::util::display::array_value_to_string;

use super::delta::{self, DELTA_MAX_ABS, DELTA_MAX_SPAN, DELTA_MAX_SPAN_I32};
use super::dictionary;
use super::{CodecDecision, CodecId, CodecProfile, ColumnStats};
use crate::frame::ProtocolError;
use crate::schema::CODEC_METADATA_KEY;
use crate::stats::RuleId;

/// profile 规划配置。
#[derive(Debug, Clone, PartialEq)]
pub struct ProfileConfig {
    pub sample_rows: u32,
    pub ndv_ratio_max: f64,
    pub monotonic_min: f64,
    /// 32 位组极差上界（严格小于）。
    pub delta_max_span_i32: i128,
    /// 64 位组 |min| / |max| 上界（严格小于）。
    pub delta_max_abs: i128,
    /// 64 位组极差上界（严格小于）。
    pub delta_max_span: i128,
}

impl Default for ProfileConfig {
    fn default() -> Self {
        Self {
            sample_rows: 2_000,
            ndv_ratio_max: 0.5,
            monotonic_min: 0.95,
            delta_max_span_i32: DELTA_MAX_SPAN_I32,
            delta_max_abs: DELTA_MAX_ABS,
            delta_max_span: DELTA_MAX_SPAN,
        }
    }
}

/// 对样本按列规划 codec。
pub fn plan_profile(sample: &RecordBatch, cfg: &ProfileConfig) -> CodecProfile {
    let decisions = sample
        .columns()
        .iter()
        .map(|array| decide_column(array, cfg))
        .collect();
    CodecProfile::new(decisions)
}

fn decide_column(array: &ArrayRef, cfg: &ProfileConfig) -> CodecDecision {
    let data_type = array.data_type();
    let signed = signed_values(array);
    let keys = display_keys(array);
    let stats = compute_stats(&keys, signed.as_deref());

    if matches!(
        data_type,
        DataType::Decimal128(_, _)
            | DataType::Decimal256(_, _)
            | DataType::Float16
            | DataType::Float32
            | DataType::Float64
    ) {
        return CodecDecision {
            codec: CodecId::Plain,
            rule: RuleId::R1,
            stats,
        };
    }

    if matches!(
        data_type,
        DataType::Utf8 | DataType::LargeUtf8 | DataType::Binary
    ) && stats.ndv_ratio < cfg.ndv_ratio_max
    {
        return CodecDecision {
            codec: CodecId::Dictionary,
            rule: RuleId::R2,
            stats,
        };
    }

    if let Some(group) = delta::group_of(data_type) {
        if stats.monotonic_ratio >= cfg.monotonic_min {
            if let Some(values) = &signed {
                let non_null: Vec<i128> = values.iter().flatten().copied().collect();
                if let (Some(min), Some(max)) = (non_null.iter().min(), non_null.iter().max()) {
                    if range_ok(group, *min, *max, cfg) {
                        return CodecDecision {
                            codec: CodecId::Delta,
                            rule: RuleId::R3,
                            stats,
                        };
                    }
                }
            }
        }
    }

    CodecDecision {
        codec: CodecId::Plain,
        rule: RuleId::R4,
        stats,
    }
}

fn range_ok(group: delta::DeltaGroup, min: i128, max: i128, cfg: &ProfileConfig) -> bool {
    let span = max - min;
    match group {
        delta::DeltaGroup::I32 => span < cfg.delta_max_span_i32,
        delta::DeltaGroup::I64 => {
            min.abs() < cfg.delta_max_abs
                && max.abs() < cfg.delta_max_abs
                && span < cfg.delta_max_span
        }
    }
}

/// 用于 NDV / run 判定的规范字符串；null 保持 None。
fn display_keys(array: &ArrayRef) -> Vec<Option<String>> {
    (0..array.len())
        .map(|index| {
            if array.is_null(index) {
                None
            } else {
                array_value_to_string(array.as_ref(), index).ok()
            }
        })
        .collect()
}

/// 有符号整型/时间类型转 `i128`；其余返回 None。
fn signed_values(array: &ArrayRef) -> Option<Vec<Option<i128>>> {
    if !matches!(
        array.data_type(),
        DataType::Int8
            | DataType::Int16
            | DataType::Int32
            | DataType::Int64
            | DataType::Date32
            | DataType::Date64
            | DataType::Time32(_)
            | DataType::Time64(_)
            | DataType::Timestamp(_, _)
    ) {
        return None;
    }
    let casted = cast(array, &DataType::Int64).ok()?;
    let values = casted.as_any().downcast_ref::<Int64Array>()?;
    Some(
        (0..values.len())
            .map(|index| {
                if values.is_null(index) {
                    None
                } else {
                    Some(values.value(index) as i128)
                }
            })
            .collect(),
    )
}

/// 统计口径：只统计非空值，null 断邻且打断 run。
fn compute_stats(keys: &[Option<String>], signed: Option<&[Option<i128>]>) -> ColumnStats {
    let sample_rows = u32::try_from(keys.len()).unwrap_or(u32::MAX);
    let mut distinct: HashSet<&str> = HashSet::new();
    let mut non_null_rows = 0u32;
    let mut runs = 0u32;
    let mut prev_key: Option<&str> = None;

    let mut pairs = 0u32;
    let mut non_decreasing = 0u32;
    let mut non_increasing = 0u32;
    let mut prev_signed: Option<i128> = None;
    let mut prev_text: Option<&str> = None;

    for (index, key) in keys.iter().enumerate() {
        let Some(key) = key.as_deref() else {
            // null 断邻、打断 run。
            prev_key = None;
            prev_signed = None;
            prev_text = None;
            continue;
        };

        non_null_rows += 1;
        distinct.insert(key);
        if prev_key != Some(key) {
            runs += 1;
        }
        prev_key = Some(key);

        if let Some(values) = signed {
            let value = values[index];
            if let (Some(current), Some(previous)) = (value, prev_signed) {
                pairs += 1;
                if current >= previous {
                    non_decreasing += 1;
                }
                if current <= previous {
                    non_increasing += 1;
                }
            }
            prev_signed = value;
        } else {
            if let Some(previous) = prev_text {
                pairs += 1;
                if key >= previous {
                    non_decreasing += 1;
                }
                if key <= previous {
                    non_increasing += 1;
                }
            }
            prev_text = Some(key);
        }
    }

    let ndv_ratio = if non_null_rows == 0 {
        0.0
    } else {
        distinct.len() as f64 / non_null_rows as f64
    };
    let monotonic_ratio = if pairs == 0 {
        0.0
    } else {
        non_decreasing.max(non_increasing) as f64 / pairs as f64
    };
    let run_ratio = if non_null_rows < 2 {
        0.0
    } else {
        (non_null_rows - runs) as f64 / (non_null_rows - 1) as f64
    };

    ColumnStats {
        sample_rows,
        non_null_rows,
        ndv_ratio,
        monotonic_ratio,
        run_ratio,
    }
}

/// 把逻辑 batch 转成物理承载 batch（dictionary 列改 `Dictionary<Int32, T>`）。
#[allow(deprecated)]
pub fn build_frame_batch(
    batch: &RecordBatch,
    profile: &CodecProfile,
) -> Result<RecordBatch, ProtocolError> {
    if batch.num_columns() != profile.decisions.len() {
        return Err(ProtocolError::Body(format!(
            "profile has {} decisions for {} columns",
            profile.decisions.len(),
            batch.num_columns()
        )));
    }

    let input_schema = batch.schema();
    let mut fields = Vec::with_capacity(batch.num_columns());
    let mut columns = Vec::with_capacity(batch.num_columns());
    let mut dictionary_id = 0i64;

    for ((field, array), decision) in input_schema
        .fields()
        .iter()
        .zip(batch.columns())
        .zip(&profile.decisions)
    {
        let encoded = match decision.codec {
            CodecId::Plain => array.clone(),
            CodecId::Dictionary => dictionary::encode(array)?.array,
            CodecId::Delta => delta::encode(array)?.array,
            CodecId::Rle => {
                return Err(ProtocolError::UnsupportedCodec {
                    column: field.name().clone(),
                    value: "rle".to_string(),
                })
            }
        };

        let mut metadata = field.metadata().clone();
        metadata.insert(CODEC_METADATA_KEY, decision.codec.as_metadata());

        let output_field = if decision.codec == CodecId::Dictionary {
            let data_type = DataType::Dictionary(
                Box::new(DataType::Int32),
                Box::new(field.data_type().clone()),
            );
            let field = Field::new_dict(
                field.name(),
                data_type,
                field.is_nullable(),
                dictionary_id,
                false,
            );
            dictionary_id += 1;
            field
        } else {
            Field::new(field.name(), field.data_type().clone(), field.is_nullable())
        };

        fields.push(output_field.with_metadata(metadata));
        columns.push(encoded);
    }

    let schema = Arc::new(Schema::new_with_metadata(
        fields,
        input_schema.metadata().clone(),
    ));
    RecordBatch::try_new(schema, columns).map_err(ProtocolError::from)
}

/// 生成 DATA 明文载荷：`[DictionaryBatch...][RecordBatch]`，不含 Schema message。
///
/// 每次调用新建 `DictionaryTracker`，保证字典每帧全量下发（`isDelta=false`）。
#[allow(deprecated)]
pub fn encode_data_payload(
    batch: &RecordBatch,
    profile: &CodecProfile,
) -> Result<Vec<u8>, ProtocolError> {
    let physical = build_frame_batch(batch, profile)?;
    let options = IpcWriteOptions::default();
    let generator = IpcDataGenerator::default();
    let mut tracker = DictionaryTracker::new(false);
    // arrow-rs 60 由 tracker 按 schema 顺序分配字典 id（0..N-1），先按字典列数预置序列。
    let dictionary_columns = physical
        .schema()
        .fields()
        .iter()
        .filter(|field| matches!(field.data_type(), DataType::Dictionary(_, _)))
        .count();
    for _ in 0..dictionary_columns {
        tracker.next_dict_id();
    }
    let (dictionaries, record_batch) =
        generator.encoded_batch(&physical, &mut tracker, &options)?;

    let mut out = Vec::new();
    for dictionary in dictionaries {
        write_message(&mut out, dictionary, &options)?;
    }
    write_message(&mut out, record_batch, &options)?;
    Ok(out)
}

/// 解码 DATA 明文载荷（bench / 单测），并还原 delta 列。
///
/// `schema_message` 为 SCHEMA 帧下发的 schema message 原样字节（实现 A 的缓存上下文）。
pub fn decode_data_payload(
    payload: &[u8],
    schema_message: &[u8],
    schema: &arrow::datatypes::SchemaRef,
) -> Result<RecordBatch, ProtocolError> {
    let mut stream = Vec::with_capacity(schema_message.len() + payload.len() + 8);
    stream.extend_from_slice(schema_message);
    stream.extend_from_slice(payload);
    stream.extend_from_slice(&[0xFF, 0xFF, 0xFF, 0xFF, 0, 0, 0, 0]);

    let mut reader = StreamReader::try_new(std::io::Cursor::new(stream), None)?;
    let mut batches = Vec::new();
    for batch in &mut reader {
        batches.push(batch?);
    }
    let decoded_schema = reader.schema();
    if decoded_schema.fields().len() != schema.fields().len() {
        return Err(ProtocolError::Body(format!(
            "decoded schema has {} columns, expected {}",
            decoded_schema.fields().len(),
            schema.fields().len()
        )));
    }

    let batch = if batches.is_empty() {
        RecordBatch::new_empty(decoded_schema.clone())
    } else {
        concat_batches(&decoded_schema, &batches)?
    };

    // delta 列前缀和还原；dictionary 由 Arrow 原生解码，plain 原样。
    let mut columns = Vec::with_capacity(batch.num_columns());
    for (field, array) in decoded_schema.fields().iter().zip(batch.columns()) {
        let codec = crate::schema::codec_id_from_field(field)?;
        columns.push(match codec {
            CodecId::Delta => delta::restore(array)?,
            _ => array.clone(),
        });
    }
    RecordBatch::try_new(decoded_schema, columns).map_err(ProtocolError::from)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::CODEC_PROFILE_VERSION;
    use arrow::array::{DictionaryArray, Float64Array, Int64Array, StringArray};
    use arrow::datatypes::Int32Type;

    fn sample_batch() -> RecordBatch {
        let schema = Arc::new(Schema::new(vec![
            Field::new("category", DataType::Utf8, true),
            Field::new("counter", DataType::Int32, true),
            Field::new("code", DataType::Int64, true),
            Field::new("ratio", DataType::Float64, true),
        ]));
        let category: ArrayRef = Arc::new(StringArray::from(vec![
            Some("a"),
            Some("b"),
            None,
            Some("a"),
            Some("a"),
            Some("b"),
        ]));
        let counter: ArrayRef = Arc::new(arrow::array::Int32Array::from(vec![
            Some(1),
            Some(2),
            None,
            Some(4),
            Some(5),
            Some(6),
        ]));
        let code: ArrayRef = Arc::new(Int64Array::from(vec![
            Some(100),
            Some(5),
            Some(2),
            Some(9),
            Some(1),
            Some(7),
        ]));
        let ratio: ArrayRef = Arc::new(Float64Array::from(vec![1.0; 6]));
        RecordBatch::try_new(schema, vec![category, counter, code, ratio]).unwrap()
    }

    #[test]
    fn plan_profile_hits_rules_in_order() {
        let profile = plan_profile(&sample_batch(), &ProfileConfig::default());
        assert_eq!(profile.version, CODEC_PROFILE_VERSION);
        let codecs: Vec<CodecId> = profile.codecs().collect();
        let rules: Vec<RuleId> = profile.decisions.iter().map(|d| d.rule).collect();
        assert_eq!(
            codecs,
            vec![
                CodecId::Dictionary,
                CodecId::Delta,
                CodecId::Plain,
                CodecId::Plain
            ]
        );
        assert_eq!(rules, vec![RuleId::R2, RuleId::R3, RuleId::R4, RuleId::R1]);

        let category = &profile.decisions[0].stats;
        assert_eq!(category.sample_rows, 6);
        assert_eq!(category.non_null_rows, 5);
        assert!((category.ndv_ratio - 2.0 / 5.0).abs() < 1e-9);

        // null 断邻：4 个相邻对，全部非降。
        let counter = &profile.decisions[1].stats;
        assert_eq!(counter.non_null_rows, 5);
        assert!((counter.monotonic_ratio - 1.0).abs() < 1e-9);
    }

    #[test]
    #[allow(deprecated)]
    fn profile_decisions_and_physical_schema() {
        let batch = sample_batch();
        let profile = plan_profile(&batch, &ProfileConfig::default());
        let physical = build_frame_batch(&batch, &profile).unwrap();
        let schema = physical.schema();
        assert_eq!(
            schema.field(0).data_type(),
            &DataType::Dictionary(Box::new(DataType::Int32), Box::new(DataType::Utf8))
        );
        assert_eq!(schema.field(0).dict_id(), Some(0));
        assert_eq!(
            schema
                .field(0)
                .metadata()
                .get(CODEC_METADATA_KEY)
                .map(String::as_str),
            Some("dictionary")
        );
        assert_eq!(schema.field(1).data_type(), &DataType::Int32);
        assert_eq!(
            schema
                .field(1)
                .metadata()
                .get(CODEC_METADATA_KEY)
                .map(String::as_str),
            Some("delta")
        );
        assert_eq!(
            schema
                .field(3)
                .metadata()
                .get(CODEC_METADATA_KEY)
                .map(String::as_str),
            Some("plain")
        );
    }

    #[test]
    fn data_payload_roundtrip_restores_all_codecs() {
        let batch = sample_batch();
        let profile = plan_profile(&batch, &ProfileConfig::default());
        let physical = build_frame_batch(&batch, &profile).unwrap();
        let schema_message = crate::schema::encode_schema_message(&physical.schema()).unwrap();
        let payload = encode_data_payload(&batch, &profile).unwrap();
        let decoded = decode_data_payload(&payload, &schema_message, &physical.schema()).unwrap();

        // plain / delta 直接按逻辑值比较。
        let decoded_counter = decoded
            .column(1)
            .as_any()
            .downcast_ref::<arrow::array::Int32Array>()
            .unwrap();
        assert_eq!(
            (0..6)
                .map(|i| decoded_counter
                    .is_valid(i)
                    .then(|| decoded_counter.value(i)))
                .collect::<Vec<_>>(),
            vec![Some(1), Some(2), None, Some(4), Some(5), Some(6)]
        );

        // dictionary 列立即物化后比较字符串。
        let dict = decoded
            .column(0)
            .as_any()
            .downcast_ref::<DictionaryArray<Int32Type>>()
            .unwrap();
        let values = dict
            .values()
            .as_any()
            .downcast_ref::<StringArray>()
            .unwrap();
        let materialized: Vec<Option<String>> = (0..dict.len())
            .map(|i| {
                dict.is_valid(i)
                    .then(|| values.value(dict.keys().value(i) as usize).to_string())
            })
            .collect();
        assert_eq!(
            materialized,
            vec![
                Some("a".to_string()),
                Some("b".to_string()),
                None,
                Some("a".to_string()),
                Some("a".to_string()),
                Some("b".to_string())
            ]
        );
    }

    #[test]
    fn each_frame_carries_full_dictionary() {
        let batch = sample_batch();
        let profile = plan_profile(&batch, &ProfileConfig::default());
        let physical = build_frame_batch(&batch, &profile).unwrap();
        let schema_message = crate::schema::encode_schema_message(&physical.schema()).unwrap();

        let first = encode_data_payload(&batch, &profile).unwrap();
        let second = encode_data_payload(&batch, &profile).unwrap();
        assert_eq!(first, second, "同一帧重复编码必须确定");
        for payload in [first, second] {
            let decoded =
                decode_data_payload(&payload, &schema_message, &physical.schema()).unwrap();
            assert_eq!(decoded.num_rows(), 6);
        }
    }

    #[test]
    fn encode_time_delta_range_violation_fails() {
        let schema = Arc::new(Schema::new(vec![Field::new("n", DataType::Int32, true)]));
        let monotonic: ArrayRef = Arc::new(arrow::array::Int32Array::from(vec![0, 1, 2]));
        let ok_batch = RecordBatch::try_new(schema.clone(), vec![monotonic]).unwrap();
        let profile = plan_profile(&ok_batch, &ProfileConfig::default());
        assert_eq!(profile.decisions[0].codec, CodecId::Delta);

        // 规划样本之外的数据越界：编码期必须拒绝，而不是静默改 codec。
        let out_of_range: ArrayRef =
            Arc::new(arrow::array::Int32Array::from(vec![-1, i32::MAX - 1]));
        let bad_batch = RecordBatch::try_new(schema, vec![out_of_range]).unwrap();
        assert!(matches!(
            encode_data_payload(&bad_batch, &profile),
            Err(ProtocolError::DeltaRangeViolation { .. })
        ));
    }
}

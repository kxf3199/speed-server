//! `dictionary`：每帧全量字典（`isDelta=false`），字典序 = 帧内首次出现序。
//!
//! profile v3 起键宽按基数选：样本基数 ≤127 → `Int8`，≤32767 → `Int16`，其余 `Int32`；
//! 宽度由 `CodecDecision.stats` 推出，SCHEMA 声明与帧内承载使用同一函数，保证一致。
//! 物理承载 `Dictionary<K, T>`，`dict_id = 字典列序号`（由 `build_frame_batch` 写入 Field）。

use std::collections::HashMap;
use std::sync::Arc;

use arrow::array::{
    Array, ArrayRef, BinaryBuilder, DictionaryArray, Int16Array, Int32Array, Int8Array,
    LargeStringBuilder, StringBuilder,
};
use arrow::datatypes::{DataType, Int16Type, Int32Type, Int8Type};

use super::{CodecId, ColumnCodec, ColumnStats, EncodeScratch, EncodedColumn};
use crate::frame::ProtocolError;

/// 样本基数 → 字典键类型。
pub fn key_type_for_distinct(distinct: usize) -> DataType {
    if distinct <= i8::MAX as usize {
        DataType::Int8
    } else if distinct <= i16::MAX as usize {
        DataType::Int16
    } else {
        DataType::Int32
    }
}

/// 由样本统计推出基数上界（四舍五入；样本为空时为 0）。
pub fn distinct_bound(stats: &ColumnStats) -> usize {
    (stats.ndv_ratio * f64::from(stats.non_null_rows)).round() as usize
}

/// 列声明与帧承载共用的键类型。
pub fn key_type_for(stats: &ColumnStats) -> DataType {
    key_type_for_distinct(distinct_bound(stats))
}

/// 键容量（按声明宽度的上界）。
fn key_capacity(key_type: &DataType) -> usize {
    match key_type {
        DataType::Int8 => i8::MAX as usize,
        DataType::Int16 => i16::MAX as usize,
        _ => i32::MAX as usize,
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct DictionaryCodec;

impl ColumnCodec for DictionaryCodec {
    fn id(&self) -> CodecId {
        CodecId::Dictionary
    }

    fn can_encode(&self, data_type: &DataType) -> bool {
        matches!(
            data_type,
            DataType::Utf8 | DataType::LargeUtf8 | DataType::Binary
        )
    }

    fn encode(
        &self,
        array: &ArrayRef,
        _scratch: &mut EncodeScratch,
    ) -> Result<EncodedColumn, ProtocolError> {
        encode(array, &DataType::Int32)
    }
}

/// 按帧内首次出现序构建字典列；null 由索引 validity 位图表达，字典项不含 null。
///
/// `key_type` 必须来自 `key_type_for`（SCHEMA 声明的类型），否则客户端解不出来。
pub fn encode(array: &ArrayRef, key_type: &DataType) -> Result<EncodedColumn, ProtocolError> {
    let (keys, values) = match array.data_type() {
        DataType::Utf8 => {
            let values = array
                .as_any()
                .downcast_ref::<arrow::array::StringArray>()
                .ok_or_else(|| not_applicable(array.data_type(), "dictionary"))?;
            let mut ids: HashMap<&str, i32> = HashMap::new();
            let mut dict = StringBuilder::new();
            let mut next_id = 0i32;
            let mut keys: Vec<Option<i32>> = Vec::with_capacity(values.len());
            for index in 0..values.len() {
                if values.is_null(index) {
                    keys.push(None);
                    continue;
                }
                let value = values.value(index);
                let key = *ids.entry(value).or_insert_with(|| {
                    dict.append_value(value);
                    let id = next_id;
                    next_id += 1;
                    id
                });
                keys.push(Some(key));
            }
            (keys, Arc::new(dict.finish()) as ArrayRef)
        }
        DataType::LargeUtf8 => {
            let values = array
                .as_any()
                .downcast_ref::<arrow::array::LargeStringArray>()
                .ok_or_else(|| not_applicable(array.data_type(), "dictionary"))?;
            let mut ids: HashMap<&str, i32> = HashMap::new();
            let mut dict = LargeStringBuilder::new();
            let mut next_id = 0i32;
            let mut keys: Vec<Option<i32>> = Vec::with_capacity(values.len());
            for index in 0..values.len() {
                if values.is_null(index) {
                    keys.push(None);
                    continue;
                }
                let value = values.value(index);
                let key = *ids.entry(value).or_insert_with(|| {
                    dict.append_value(value);
                    let id = next_id;
                    next_id += 1;
                    id
                });
                keys.push(Some(key));
            }
            (keys, Arc::new(dict.finish()) as ArrayRef)
        }
        DataType::Binary => {
            let values = array
                .as_any()
                .downcast_ref::<arrow::array::BinaryArray>()
                .ok_or_else(|| not_applicable(array.data_type(), "dictionary"))?;
            let mut ids: HashMap<&[u8], i32> = HashMap::new();
            let mut dict = BinaryBuilder::new();
            let mut next_id = 0i32;
            let mut keys: Vec<Option<i32>> = Vec::with_capacity(values.len());
            for index in 0..values.len() {
                if values.is_null(index) {
                    keys.push(None);
                    continue;
                }
                let value = values.value(index);
                let key = *ids.entry(value).or_insert_with(|| {
                    dict.append_value(value);
                    let id = next_id;
                    next_id += 1;
                    id
                });
                keys.push(Some(key));
            }
            (keys, Arc::new(dict.finish()) as ArrayRef)
        }
        other => return Err(not_applicable(other, "dictionary")),
    };

    if values.len() > key_capacity(key_type) {
        return Err(ProtocolError::Body(format!(
            "dictionary cardinality {} exceeds declared {key_type} key width",
            values.len()
        )));
    }

    let encoded: ArrayRef = match key_type {
        DataType::Int8 => Arc::new(
            DictionaryArray::<Int8Type>::try_new(
                keys.iter()
                    .map(|key| key.map(|value| value as i8))
                    .collect::<Int8Array>(),
                values,
            )
            .map_err(ProtocolError::from)?,
        ),
        DataType::Int16 => Arc::new(
            DictionaryArray::<Int16Type>::try_new(
                keys.iter()
                    .map(|key| key.map(|value| value as i16))
                    .collect::<Int16Array>(),
                values,
            )
            .map_err(ProtocolError::from)?,
        ),
        _ => Arc::new(
            DictionaryArray::<Int32Type>::try_new(Int32Array::from(keys), values)
                .map_err(ProtocolError::from)?,
        ),
    };

    Ok(EncodedColumn { array: encoded })
}

fn not_applicable(data_type: &DataType, codec: &'static str) -> ProtocolError {
    ProtocolError::CodecNotApplicable {
        column: String::new(),
        data_type: data_type.to_string(),
        codec,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use arrow::array::StringArray;

    fn decode_dict(array: &ArrayRef) -> Vec<Option<String>> {
        let dict = array
            .as_any()
            .downcast_ref::<DictionaryArray<Int32Type>>()
            .expect("dictionary array");
        let values = dict
            .values()
            .as_any()
            .downcast_ref::<StringArray>()
            .expect("utf8 values");
        (0..dict.len())
            .map(|index| {
                if dict.is_null(index) {
                    None
                } else {
                    let key = dict.keys().value(index) as usize;
                    Some(values.value(key).to_string())
                }
            })
            .collect()
    }

    #[test]
    fn dictionary_uses_first_occurrence_order() {
        let array: ArrayRef = Arc::new(StringArray::from(vec![
            Some("b"),
            Some("a"),
            None,
            Some("b"),
            Some("c"),
            Some("a"),
        ]));
        let encoded = encode(&array, &DataType::Int32).unwrap();
        let dict = encoded
            .array
            .as_any()
            .downcast_ref::<DictionaryArray<Int32Type>>()
            .unwrap();
        let values = dict
            .values()
            .as_any()
            .downcast_ref::<StringArray>()
            .unwrap();
        assert_eq!(
            (0..values.len())
                .map(|i| values.value(i).to_string())
                .collect::<Vec<_>>(),
            vec!["b", "a", "c"]
        );
        assert_eq!(
            decode_dict(&encoded.array),
            vec![
                Some("b".to_string()),
                Some("a".to_string()),
                None,
                Some("b".to_string()),
                Some("c".to_string()),
                Some("a".to_string())
            ]
        );
        // null 不进入字典项。
        assert_eq!(values.null_count(), 0);
    }

    #[test]
    fn dictionary_handles_all_null_and_empty() {
        let all_null: ArrayRef = Arc::new(StringArray::from(vec![None::<&str>, None]));
        let encoded = encode(&all_null, &DataType::Int8).unwrap();
        let dict = encoded
            .array
            .as_any()
            .downcast_ref::<DictionaryArray<Int8Type>>()
            .unwrap();
        assert_eq!(dict.len(), 2);
        assert_eq!(dict.null_count(), 2);
        assert_eq!(dict.values().len(), 0);

        let empty: ArrayRef = Arc::new(StringArray::from(Vec::<&str>::new()));
        assert_eq!(encode(&empty, &DataType::Int8).unwrap().array.len(), 0);
    }

    #[test]
    fn key_width_follows_sample_cardinality() {
        let stats = |distinct: u32| ColumnStats {
            sample_rows: 2_000,
            non_null_rows: 2_000,
            ndv_ratio: f64::from(distinct) / 2_000.0,
            monotonic_ratio: 0.0,
            run_ratio: 0.0,
        };
        assert_eq!(key_type_for(&stats(8)), DataType::Int8);
        assert_eq!(key_type_for(&stats(127)), DataType::Int8);
        assert_eq!(key_type_for(&stats(300)), DataType::Int16);
        assert_eq!(key_type_for(&stats(1_000)), DataType::Int16);
        assert_eq!(key_type_for(&stats(40_000)), DataType::Int32);

        // 声明宽度与帧内承载一致才能被客户端按 SCHEMA 解开。
        let array: ArrayRef = Arc::new(StringArray::from(vec!["a", "b", "a", "c"]));
        let encoded = encode(&array, &key_type_for(&stats(3))).unwrap();
        assert_eq!(
            encoded.array.data_type(),
            &DataType::Dictionary(Box::new(DataType::Int8), Box::new(DataType::Utf8))
        );
        let dict = encoded
            .array
            .as_any()
            .downcast_ref::<DictionaryArray<Int8Type>>()
            .unwrap();
        assert_eq!(dict.keys().value(1), 1);
    }

    #[test]
    fn declared_narrow_key_rejects_overflow() {
        // 声明 Int8（样本基数小）但帧内出现 200 个不同值时必须报错，不得静默截断。
        let values: Vec<String> = (0..200).map(|value| format!("v{value:03}")).collect();
        let array: ArrayRef = Arc::new(StringArray::from(values));
        assert!(matches!(
            encode(&array, &DataType::Int8),
            Err(ProtocolError::Body(_))
        ));
        assert!(encode(&array, &DataType::Int16).is_ok());
    }

    #[test]
    fn dictionary_rejects_non_text_types() {
        let array: ArrayRef = Arc::new(arrow::array::Int32Array::from(vec![1, 2]));
        assert!(matches!(
            encode(&array, &DataType::Int8),
            Err(ProtocolError::CodecNotApplicable { .. })
        ));
    }
}

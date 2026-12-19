//! `dictionary`：每帧全量字典（`isDelta=false`），字典序 = 帧内首次出现序。
//!
//! 物理承载 `Dictionary<Int32, T>`，`dict_id = 列序号`（由 `build_frame_batch` 写入 Field）。

use std::collections::HashMap;
use std::sync::Arc;

use arrow::array::{
    Array, ArrayRef, BinaryBuilder, DictionaryArray, Int32Array, LargeStringBuilder, StringBuilder,
};
use arrow::datatypes::{DataType, Int32Type};

use super::{CodecId, ColumnCodec, EncodeScratch, EncodedColumn};
use crate::frame::ProtocolError;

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
        encode(array)
    }
}

/// 按帧内首次出现序构建字典列；null 由索引 validity 位图表达，字典项不含 null。
pub fn encode(array: &ArrayRef) -> Result<EncodedColumn, ProtocolError> {
    let encoded: ArrayRef = match array.data_type() {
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
            let dict = dict.finish();
            Arc::new(
                DictionaryArray::<Int32Type>::try_new(Int32Array::from(keys), Arc::new(dict))
                    .map_err(ProtocolError::from)?,
            )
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
            let dict = dict.finish();
            Arc::new(
                DictionaryArray::<Int32Type>::try_new(Int32Array::from(keys), Arc::new(dict))
                    .map_err(ProtocolError::from)?,
            )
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
            let dict = dict.finish();
            Arc::new(
                DictionaryArray::<Int32Type>::try_new(Int32Array::from(keys), Arc::new(dict))
                    .map_err(ProtocolError::from)?,
            )
        }
        other => return Err(not_applicable(other, "dictionary")),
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
        let encoded = encode(&array).unwrap();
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
        let encoded = encode(&all_null).unwrap();
        let dict = encoded
            .array
            .as_any()
            .downcast_ref::<DictionaryArray<Int32Type>>()
            .unwrap();
        assert_eq!(dict.len(), 2);
        assert_eq!(dict.null_count(), 2);
        assert_eq!(dict.values().len(), 0);

        let empty: ArrayRef = Arc::new(StringArray::from(Vec::<&str>::new()));
        assert_eq!(encode(&empty).unwrap().array.len(), 0);
    }

    #[test]
    fn dictionary_rejects_non_text_types() {
        let array: ArrayRef = Arc::new(arrow::array::Int32Array::from(vec![1, 2]));
        assert!(matches!(
            encode(&array),
            Err(ProtocolError::CodecNotApplicable { .. })
        ));
    }
}

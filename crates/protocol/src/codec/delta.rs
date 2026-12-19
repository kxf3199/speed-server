//! `delta`：帧内首个非空值存绝对值，其后存与前一个非空值之差。
//!
//! 范围约束严格按 ADR §3.5.1：
//! - 32 位组 `Int32 / Date32 / Time32`：`max - min < 2^31 - 1`；
//! - 64 位组 `Int64 / Date64 / Timestamp(ms|us) / Time64`：
//!   `|min| < 2^53`、`|max| < 2^53`、`max - min < 2^53`；
//! - 统一用 `i128` 计算 min/max/极差，边界一律严格小于。
//!
//! 空行写 0 且不更新基准；空值由 validity 位图表达。

use std::sync::Arc;

use arrow::array::{Array, ArrayRef, Int64Array};
use arrow::compute::cast;
use arrow::datatypes::{DataType, TimeUnit};

use super::{CodecId, ColumnCodec, EncodeScratch, EncodedColumn};
use crate::frame::ProtocolError;

/// 32 位组极差上界（严格小于）。
pub const DELTA_MAX_SPAN_I32: i128 = (1i128 << 31) - 1;
/// 64 位组 |min| / |max| 上界（严格小于）。
pub const DELTA_MAX_ABS: i128 = 1i128 << 53;
/// 64 位组极差上界（严格小于）。
pub const DELTA_MAX_SPAN: i128 = 1i128 << 53;

/// delta 白名单位宽分组。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeltaGroup {
    I32,
    I64,
}

/// 仅这些物理类型允许 delta；无符号、浮点、decimal 一律排除。
pub fn group_of(data_type: &DataType) -> Option<DeltaGroup> {
    match data_type {
        DataType::Int32 | DataType::Date32 | DataType::Time32(_) => Some(DeltaGroup::I32),
        DataType::Int64
        | DataType::Date64
        | DataType::Time64(_)
        | DataType::Timestamp(TimeUnit::Millisecond | TimeUnit::Microsecond, _) => {
            Some(DeltaGroup::I64)
        }
        _ => None,
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct DeltaCodec;

impl ColumnCodec for DeltaCodec {
    fn id(&self) -> CodecId {
        CodecId::Delta
    }

    fn can_encode(&self, data_type: &DataType) -> bool {
        group_of(data_type).is_some()
    }

    fn encode(
        &self,
        array: &ArrayRef,
        _scratch: &mut EncodeScratch,
    ) -> Result<EncodedColumn, ProtocolError> {
        encode(array)
    }
}

/// 编码期范围断言；越界视为数据与规划样本严重不符（上层映射 `INTERNAL_ERROR`）。
pub fn check_range(array: &ArrayRef) -> Result<(), ProtocolError> {
    let Some(group) = group_of(array.data_type()) else {
        return Err(ProtocolError::CodecNotApplicable {
            column: String::new(),
            data_type: array.data_type().to_string(),
            codec: "delta",
        });
    };
    let Some((min, max)) = min_max_i128(array)? else {
        // 全 null：无值可编码，交由规划期回落 plain。
        return Err(ProtocolError::DeltaRangeViolation {
            column: String::new(),
            detail: "column has no non-null values".to_string(),
        });
    };
    let span = max - min;
    let violation = match group {
        DeltaGroup::I32 => span >= DELTA_MAX_SPAN_I32,
        DeltaGroup::I64 => {
            min.abs() >= DELTA_MAX_ABS || max.abs() >= DELTA_MAX_ABS || span >= DELTA_MAX_SPAN
        }
    };
    if violation {
        return Err(ProtocolError::DeltaRangeViolation {
            column: String::new(),
            detail: format!(
                "{} min={min}, max={max}, span={span} exceeds {} bounds",
                array.data_type(),
                match group {
                    DeltaGroup::I32 => "32-bit",
                    DeltaGroup::I64 => "64-bit",
                }
            ),
        });
    }
    Ok(())
}

pub(crate) fn min_max_i128(array: &ArrayRef) -> Result<Option<(i128, i128)>, ProtocolError> {
    let ints = cast(array, &DataType::Int64)?;
    let values = ints
        .as_any()
        .downcast_ref::<Int64Array>()
        .ok_or_else(|| ProtocolError::Body("delta column is not a 64-bit backed array".into()))?;
    let mut min: Option<i128> = None;
    let mut max: Option<i128> = None;
    for index in 0..values.len() {
        if values.is_null(index) {
            continue;
        }
        let value = values.value(index) as i128;
        min = Some(min.map_or(value, |current| current.min(value)));
        max = Some(max.map_or(value, |current| current.max(value)));
    }
    Ok(min.zip(max))
}

/// 编码为与逻辑类型同宽度的定宽列。
pub fn encode(array: &ArrayRef) -> Result<EncodedColumn, ProtocolError> {
    check_range(array)?;
    let data_type = array.data_type().clone();
    let ints = cast(array, &DataType::Int64)?;
    let values = ints
        .as_any()
        .downcast_ref::<Int64Array>()
        .ok_or_else(|| ProtocolError::Body("delta column is not a 64-bit backed array".into()))?;

    let mut encoded: Vec<Option<i64>> = Vec::with_capacity(values.len());
    let mut base: Option<i64> = None;
    for index in 0..values.len() {
        if values.is_null(index) {
            // 空行写 0（由 None 的底层缓冲保证）且不更新基准。
            encoded.push(None);
            continue;
        }
        let current = values.value(index);
        let value =
            match base {
                Some(previous) => current.checked_sub(previous).ok_or_else(|| {
                    ProtocolError::DeltaRangeViolation {
                        column: String::new(),
                        detail: format!("diff overflow at row {index}"),
                    }
                })?,
                None => current,
            };
        base = Some(current);
        encoded.push(Some(value));
    }

    let array = cast(&Int64Array::from(encoded), &data_type)?;
    Ok(EncodedColumn {
        array: Arc::from(array),
    })
}

/// 解码侧前缀和还原（bench / 单测；前端 Worker 用 Number 做同样的事）。
pub fn restore(array: &ArrayRef) -> Result<ArrayRef, ProtocolError> {
    let data_type = array.data_type().clone();
    if group_of(&data_type).is_none() {
        return Err(ProtocolError::CodecNotApplicable {
            column: String::new(),
            data_type: data_type.to_string(),
            codec: "delta",
        });
    }
    let ints = cast(array, &DataType::Int64)?;
    let values = ints
        .as_any()
        .downcast_ref::<Int64Array>()
        .ok_or_else(|| ProtocolError::Body("delta column is not a 64-bit backed array".into()))?;

    let mut restored: Vec<Option<i64>> = Vec::with_capacity(values.len());
    let mut acc: i64 = 0;
    for index in 0..values.len() {
        if values.is_null(index) {
            restored.push(None);
            continue;
        }
        acc = acc.checked_add(values.value(index)).ok_or_else(|| {
            ProtocolError::DeltaRangeViolation {
                column: String::new(),
                detail: format!("prefix sum overflow at row {index}"),
            }
        })?;
        restored.push(Some(acc));
    }

    Ok(Arc::from(cast(&Int64Array::from(restored), &data_type)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use arrow::array::{
        Array, Date32Array, Int32Array, TimestampMicrosecondArray, TimestampMillisecondArray,
    };

    fn values_i32(array: &ArrayRef) -> Vec<Option<i32>> {
        let array = array.as_any().downcast_ref::<Int32Array>().unwrap();
        (0..array.len())
            .map(|i| (!array.is_null(i)).then(|| array.value(i)))
            .collect()
    }

    #[test]
    fn delta_roundtrip_with_nulls() {
        let array: ArrayRef = Arc::new(Int32Array::from(vec![
            Some(10),
            Some(12),
            None,
            Some(20),
            Some(18),
        ]));
        let encoded = encode(&array).unwrap();
        assert_eq!(
            values_i32(&encoded.array),
            vec![Some(10), Some(2), None, Some(8), Some(-2)]
        );
        let restored = restore(&encoded.array).unwrap();
        assert_eq!(
            values_i32(&restored),
            vec![Some(10), Some(12), None, Some(20), Some(18)]
        );
    }

    #[test]
    fn first_non_null_stores_absolute_value() {
        let array: ArrayRef = Arc::new(Int32Array::from(vec![None, Some(7), Some(9)]));
        let encoded = encode(&array).unwrap();
        assert_eq!(values_i32(&encoded.array), vec![None, Some(7), Some(2)]);
        assert_eq!(
            values_i32(&restore(&encoded.array).unwrap()),
            vec![None, Some(7), Some(9)]
        );
    }

    #[test]
    fn delta_accepts_temporal_types() {
        let dates: ArrayRef = Arc::new(Date32Array::from(vec![Some(19_000), Some(19_001), None]));
        let encoded = encode(&dates).unwrap();
        let restored = restore(&encoded.array).unwrap();
        let restored = restored.as_any().downcast_ref::<Date32Array>().unwrap();
        assert_eq!(restored.value(0), 19_000);
        assert_eq!(restored.value(1), 19_001);
        assert!(restored.is_null(2));

        let timestamps: ArrayRef = Arc::new(TimestampMillisecondArray::from(vec![
            Some(1_700_000_000_000),
            Some(1_700_000_000_500),
        ]));
        let encoded = encode(&timestamps).unwrap();
        assert!(group_of(encoded.array.data_type()).is_some());
        let restored = restore(&encoded.array).unwrap();
        assert_eq!(
            restored
                .as_any()
                .downcast_ref::<TimestampMillisecondArray>()
                .unwrap()
                .value(1),
            1_700_000_000_500
        );
    }

    #[test]
    fn rejects_timestamp_seconds_and_unsigned() {
        assert_eq!(group_of(&DataType::Timestamp(TimeUnit::Second, None)), None);
        assert_eq!(
            group_of(&DataType::Timestamp(TimeUnit::Nanosecond, None)),
            None
        );
        assert_eq!(group_of(&DataType::UInt32), None);
        assert_eq!(group_of(&DataType::Float64), None);
        assert_eq!(group_of(&DataType::Decimal128(10, 2)), None);

        // us 精度允许。
        let us: ArrayRef = Arc::new(TimestampMicrosecondArray::from(vec![1, 3]));
        assert!(encode(&us).is_ok());
    }

    #[test]
    fn enforces_i32_span_strictly() {
        let ok: ArrayRef = Arc::new(Int32Array::from(vec![0, i32::MAX - 1]));
        assert!(encode(&ok).is_ok());

        let boundary: ArrayRef = Arc::new(Int32Array::from(vec![-1, i32::MAX - 1]));
        assert!(matches!(
            encode(&boundary),
            Err(ProtocolError::DeltaRangeViolation { .. })
        ));
    }

    #[test]
    fn enforces_i64_abs_and_span_strictly() {
        let max = (1i64 << 53) - 1;
        let ok: ArrayRef = Arc::new(arrow::array::Int64Array::from(vec![0, max]));
        assert!(encode(&ok).is_ok());

        let too_large: ArrayRef = Arc::new(arrow::array::Int64Array::from(vec![0, 1i64 << 53]));
        assert!(matches!(
            encode(&too_large),
            Err(ProtocolError::DeltaRangeViolation { .. })
        ));

        let negative: ArrayRef = Arc::new(arrow::array::Int64Array::from(vec![-(1i64 << 53), 0]));
        assert!(matches!(
            encode(&negative),
            Err(ProtocolError::DeltaRangeViolation { .. })
        ));
    }

    #[test]
    fn rejects_all_null_columns() {
        let array: ArrayRef = Arc::new(Int32Array::from(vec![None::<i32>, None]));
        assert!(matches!(
            encode(&array),
            Err(ProtocolError::DeltaRangeViolation { .. })
        ));
    }
}

//! 会话级分帧规划（ADR-0001 v1.3.1 §3.7）。
//!
//! - 帧行数合法区间 `[500, 4000]`，会话内固定，不逐帧调整；
//! - 优先级：请求 `frame_rows` > `SPEEDTEAM_FRAME_ROWS` > 按列宽估算；
//! - 估算优先吸附 UI 预设档位（500/1000/2000/4000）；
//! - `/stream` 首帧固定 1,000 行，末帧可不满。

use arrow::array::{Array, BinaryArray, LargeBinaryArray, LargeStringArray, StringArray};
use arrow::datatypes::{DataType, SchemaRef};
use arrow::record_batch::RecordBatch;

/// `/stream` 首帧固定行数。
pub const FIRST_FRAME_ROWS: usize = 1_000;
/// `/frames` 单帧默认行数（ADR v1.5 §3.7）。
pub const DEFAULT_FRAME_ROWS: usize = 2_000;
/// `/stream` 会话默认帧行数（profile v3，估算起算值兼上限）。
pub const DEFAULT_SESSION_FRAME_ROWS: usize = 4_000;
/// 帧行数硬下界。
pub const MIN_FRAME_ROWS: usize = 500;
/// 帧行数硬上界。
pub const MAX_FRAME_ROWS: usize = 4_000;
/// UI 预设档位，仅用于估算吸附。
pub const FRAME_ROWS_PRESETS: [usize; 4] = [500, 1_000, 2_000, 4_000];
/// 目标单帧未压缩体积下界：256 KB（低于它不下调、也不上调）。
pub const TARGET_MIN_BYTES: usize = 256 * 1024;
/// 目标单帧未压缩体积上界：1 MB（profile v3 放宽）。
pub const TARGET_MAX_BYTES: usize = 1024 * 1024;
/// 估算时 Utf8/Binary 无样本的平均长度兜底。
const FALLBACK_VAR_BYTES: f64 = 16.0;

/// 前端帧缓存键：`${row_offset}:${row_count}`。
pub fn frame_cache_key(row_offset: u64, row_count: usize) -> String {
    format!("{row_offset}:{row_count}")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PlannerError {
    #[error("frame_rows {0} out of range [{MIN_FRAME_ROWS}, {MAX_FRAME_ROWS}]")]
    FrameRowsOutOfRange(usize),
}

/// 会话规划器；`env_override` 来自 `SPEEDTEAM_FRAME_ROWS`（未设置则不参与）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FramePlanner {
    env_override: Option<usize>,
    first_frame_rows: usize,
}

impl FramePlanner {
    pub fn new(env_override: Option<usize>) -> Result<Self, PlannerError> {
        if let Some(rows) = env_override {
            validate_frame_rows(rows)?;
        }
        Ok(Self {
            env_override,
            first_frame_rows: FIRST_FRAME_ROWS,
        })
    }

    pub fn env_override(&self) -> Option<usize> {
        self.env_override
    }

    /// 会话级一次确定：请求值 > 环境变量 > 估算，全部夹在 `[500, 4000]`。
    pub fn plan_session(
        &self,
        schema: &SchemaRef,
        sample: Option<&RecordBatch>,
        requested: Option<usize>,
    ) -> Result<SessionPlan, PlannerError> {
        if let Some(rows) = requested {
            validate_frame_rows(rows)?;
        }
        let frame_rows = if let Some(rows) = requested {
            rows
        } else if let Some(rows) = self.env_override {
            rows
        } else {
            estimate_frame_rows(schema, sample)
        };
        let row_bytes = estimated_row_bytes(schema, sample);
        Ok(SessionPlan {
            frame_rows,
            first_frame_rows: self.first_frame_rows,
            est_bytes: (row_bytes * frame_rows as f64).round() as usize,
        })
    }
}

impl Default for FramePlanner {
    fn default() -> Self {
        Self::new(None).expect("no env override is always valid")
    }
}

pub fn validate_frame_rows(rows: usize) -> Result<usize, PlannerError> {
    if (MIN_FRAME_ROWS..=MAX_FRAME_ROWS).contains(&rows) {
        Ok(rows)
    } else {
        Err(PlannerError::FrameRowsOutOfRange(rows))
    }
}

/// 一次会话的分帧参数。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionPlan {
    pub frame_rows: usize,
    pub first_frame_rows: usize,
    pub est_bytes: usize,
}

impl SessionPlan {
    /// 第 `frame_index` 帧的计划行数：首帧固定 1,000，其余为会话基准值。
    pub const fn rows_for_frame(&self, frame_index: u64) -> usize {
        if frame_index == 0 {
            self.first_frame_rows
        } else {
            self.frame_rows
        }
    }

    /// 生成从 `from` 开始、到 `rows_total` 结束的分帧计划；末尾帧按剩余行数截断。
    pub fn plan_from(&self, from: u64, rows_total: u64) -> FramePlan {
        FramePlan {
            session: *self,
            next_offset: from.min(rows_total),
            rows_total,
            frame_index: 0,
        }
    }
}

/// 单个帧的绝对行范围。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameSpan {
    pub frame_index: u64,
    pub row_offset: u64,
    pub row_count: usize,
}

impl FrameSpan {
    pub fn cache_key(&self) -> String {
        frame_cache_key(self.row_offset, self.row_count)
    }
}

/// 顺序产出的分帧计划。
#[derive(Debug, Clone)]
pub struct FramePlan {
    session: SessionPlan,
    next_offset: u64,
    rows_total: u64,
    frame_index: u64,
}

impl Iterator for FramePlan {
    type Item = FrameSpan;

    fn next(&mut self) -> Option<Self::Item> {
        if self.next_offset >= self.rows_total {
            return None;
        }
        let planned = self.session.rows_for_frame(self.frame_index) as u64;
        let remaining = self.rows_total - self.next_offset;
        let row_count = planned.min(remaining) as usize;
        let span = FrameSpan {
            frame_index: self.frame_index,
            row_offset: self.next_offset,
            row_count,
        };
        self.next_offset += row_count as u64;
        self.frame_index += 1;
        Some(span)
    }
}

/// 估算单行未压缩字节（定宽按 byte width，变长按样本平均长度 + 4 B offset）。
fn estimated_row_bytes(schema: &SchemaRef, sample: Option<&RecordBatch>) -> f64 {
    let total: f64 = schema
        .fields()
        .iter()
        .enumerate()
        .map(|(index, field)| {
            let array = sample.map(|batch| batch.column(index));
            column_width(field.data_type(), array)
        })
        .sum();
    total.max(0.125)
}

fn column_width(data_type: &DataType, sample: Option<&arrow::array::ArrayRef>) -> f64 {
    match data_type {
        DataType::Boolean => 0.125,
        DataType::Int8 | DataType::UInt8 => 1.0,
        DataType::Int16 | DataType::UInt16 => 2.0,
        DataType::Int32 | DataType::UInt32 | DataType::Float32 | DataType::Date32 => 4.0,
        DataType::Time32(_) => 4.0,
        DataType::Int64
        | DataType::UInt64
        | DataType::Float64
        | DataType::Date64
        | DataType::Time64(_)
        | DataType::Timestamp(_, _) => 8.0,
        DataType::Decimal128(_, _) => 16.0,
        DataType::Decimal256(_, _) => 32.0,
        DataType::FixedSizeBinary(size) => (*size).max(1) as f64,
        DataType::Utf8 | DataType::LargeUtf8 | DataType::Binary | DataType::LargeBinary => {
            sample
                .and_then(average_value_bytes)
                .unwrap_or(FALLBACK_VAR_BYTES)
                + 4.0
        }
        DataType::Dictionary(key, _) => {
            // profile v3：索引宽度 + 字典摊销（按样本 NDV 比例摊到每行）。
            let key_width = match **key {
                DataType::Int8 => 1.0,
                DataType::Int16 => 2.0,
                _ => 4.0,
            };
            match sample {
                Some(array) => {
                    let average = average_value_bytes(array).unwrap_or(FALLBACK_VAR_BYTES);
                    key_width + distinct_ratio(array) * (average + 4.0)
                }
                None => key_width + FALLBACK_VAR_BYTES + 4.0,
            }
        }
        _ => 8.0,
    }
}

/// 样本内不同取值占比（用于字典摊销）；非变长类型返回 0。
fn distinct_ratio(array: &arrow::array::ArrayRef) -> f64 {
    use std::collections::HashSet;
    let mut distinct: HashSet<&str> = HashSet::new();
    let mut rows = 0usize;
    if let Some(values) = array.as_any().downcast_ref::<StringArray>() {
        for index in 0..values.len() {
            if values.is_valid(index) {
                rows += 1;
                distinct.insert(values.value(index));
            }
        }
    } else if let Some(values) = array.as_any().downcast_ref::<LargeStringArray>() {
        for index in 0..values.len() {
            if values.is_valid(index) {
                rows += 1;
                distinct.insert(values.value(index));
            }
        }
    } else {
        return 0.0;
    }
    if rows == 0 {
        0.0
    } else {
        distinct.len() as f64 / rows as f64
    }
}

fn average_value_bytes(array: &arrow::array::ArrayRef) -> Option<f64> {
    let (mut total, mut count) = (0usize, 0usize);
    if let Some(values) = array.as_any().downcast_ref::<StringArray>() {
        for index in 0..values.len() {
            if values.is_valid(index) {
                total += values.value(index).len();
                count += 1;
            }
        }
    } else if let Some(values) = array.as_any().downcast_ref::<LargeStringArray>() {
        for index in 0..values.len() {
            if values.is_valid(index) {
                total += values.value(index).len();
                count += 1;
            }
        }
    } else if let Some(values) = array.as_any().downcast_ref::<BinaryArray>() {
        for index in 0..values.len() {
            if values.is_valid(index) {
                total += values.value(index).len();
                count += 1;
            }
        }
    } else {
        let values = array.as_any().downcast_ref::<LargeBinaryArray>()?;
        for index in 0..values.len() {
            if values.is_valid(index) {
                total += values.value(index).len();
                count += 1;
            }
        }
    }
    (count > 0).then(|| total as f64 / count as f64)
}

/// 估算帧行数（ADR v1.5 §3.7）：从默认 4,000 起算，若估算单帧 > 1 MB 则按
/// 4,000 → 2,000 → 1,000 → 500 逐档下调；低于 256 KB 不下调也不上调。
fn estimate_frame_rows(schema: &SchemaRef, sample: Option<&RecordBatch>) -> usize {
    let row_bytes = estimated_row_bytes(schema, sample);
    let mut rows = DEFAULT_SESSION_FRAME_ROWS;
    while rows > MIN_FRAME_ROWS && row_bytes * rows as f64 > TARGET_MAX_BYTES as f64 {
        rows = FRAME_ROWS_PRESETS
            .iter()
            .copied()
            .filter(|preset| *preset < rows)
            .max()
            .unwrap_or(MIN_FRAME_ROWS);
    }
    rows.clamp(MIN_FRAME_ROWS, MAX_FRAME_ROWS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use arrow::array::{ArrayRef, Int64Array, StringArray};
    use arrow::datatypes::{DataType, Field, Schema};
    use std::sync::Arc;

    fn schema() -> SchemaRef {
        Arc::new(Schema::new(vec![
            Field::new("id", DataType::Int64, false),
            Field::new("name", DataType::Utf8, true),
        ]))
    }

    fn sample(value_bytes: usize, rows: usize) -> RecordBatch {
        let id: ArrayRef = Arc::new(Int64Array::from_iter_values(0..rows as i64));
        let name: ArrayRef = Arc::new(StringArray::from_iter_values(
            (0..rows).map(|_| "x".repeat(value_bytes)),
        ));
        RecordBatch::try_new(schema(), vec![id, name]).unwrap()
    }

    #[test]
    fn rejects_frame_rows_out_of_range() {
        assert_eq!(
            validate_frame_rows(499).unwrap_err(),
            PlannerError::FrameRowsOutOfRange(499)
        );
        assert_eq!(
            validate_frame_rows(4_001).unwrap_err(),
            PlannerError::FrameRowsOutOfRange(4_001)
        );
        assert!(validate_frame_rows(MIN_FRAME_ROWS).is_ok());
        assert!(validate_frame_rows(MAX_FRAME_ROWS).is_ok());
        assert!(FramePlanner::new(Some(100)).is_err());
    }

    #[test]
    fn requested_frame_rows_win_over_env_and_estimate() {
        let planner = FramePlanner::new(Some(500)).unwrap();
        let plan = planner
            .plan_session(&schema(), Some(&sample(10, 20)), Some(4_000))
            .unwrap();
        assert_eq!(plan.frame_rows, 4_000);
        assert_eq!(plan.first_frame_rows, 1_000);
        assert!(plan.est_bytes > 0);
    }

    #[test]
    fn env_override_wins_over_estimate() {
        let planner = FramePlanner::new(Some(800)).unwrap();
        let plan = planner
            .plan_session(&schema(), Some(&sample(10, 20)), None)
            .unwrap();
        assert_eq!(plan.frame_rows, 800);
    }

    #[test]
    fn estimate_starts_at_default_and_only_steps_down_over_one_mb() {
        // 单行约 8 + 4 + 200 = 212 B；4,000 行约 848 KB ≤ 1 MB → 保持默认 4,000。
        let plan = FramePlanner::default()
            .plan_session(&schema(), Some(&sample(200, 50)), None)
            .unwrap();
        assert_eq!(plan.frame_rows, DEFAULT_SESSION_FRAME_ROWS);
        assert!(plan.est_bytes <= TARGET_MAX_BYTES);
    }

    #[test]
    fn estimate_steps_down_to_keep_frame_under_one_mb() {
        // 单行约 8 + 4 + 600 = 612 B：4,000 行 ≈ 2.4 MB 超界 → 2,000 行 ≈ 1.2 MB 仍超 → 1,000 行 ≈ 612 KB。
        let plan = FramePlanner::default()
            .plan_session(&schema(), Some(&sample(600, 50)), None)
            .unwrap();
        assert_eq!(plan.frame_rows, 1_000);
        assert!(plan.est_bytes <= TARGET_MAX_BYTES);
    }

    #[test]
    fn estimate_clamps_when_row_is_wide_or_narrow() {
        // 宽行：即使 500 行也超过上界，取下界。
        let wide = FramePlanner::default()
            .plan_session(&schema(), Some(&sample(2_000, 10)), None)
            .unwrap();
        assert_eq!(wide.frame_rows, MIN_FRAME_ROWS);

        // 窄行：即使 4,000 行也不足下界，取上界。
        let narrow = FramePlanner::default()
            .plan_session(&schema(), Some(&sample(1, 10)), None)
            .unwrap();
        assert_eq!(narrow.frame_rows, MAX_FRAME_ROWS);
    }

    #[test]
    fn first_frame_is_fixed_and_rest_are_session_level() {
        let plan = FramePlanner::default()
            .plan_session(&schema(), Some(&sample(200, 50)), None)
            .unwrap();
        assert_eq!(plan.rows_for_frame(0), 1_000);
        for index in 1..10 {
            assert_eq!(plan.rows_for_frame(index), plan.frame_rows);
        }
    }

    #[test]
    fn plan_covers_rows_without_gaps_or_overlap() {
        let plan = FramePlanner::default()
            .plan_session(&schema(), Some(&sample(200, 50)), None)
            .unwrap();
        let spans: Vec<FrameSpan> = plan.plan_from(0, 5_000).collect();
        assert_eq!(spans.len(), 2);
        assert_eq!(
            spans,
            vec![
                FrameSpan {
                    frame_index: 0,
                    row_offset: 0,
                    row_count: 1_000
                },
                FrameSpan {
                    frame_index: 1,
                    row_offset: 1_000,
                    row_count: 4_000
                },
            ]
        );
        assert_eq!(spans.iter().map(|s| s.row_count).sum::<usize>(), 5_000);
    }

    #[test]
    fn plan_truncates_last_frame_and_stops_at_eof() {
        let plan = FramePlanner::default()
            .plan_session(&schema(), Some(&sample(200, 50)), None)
            .unwrap();
        let spans: Vec<FrameSpan> = plan.plan_from(0, 2_500).collect();
        assert_eq!(spans.len(), 2);
        assert_eq!(spans[0].row_count, 1_000);
        assert_eq!(spans[1].row_count, 1_500);
        assert_eq!(plan.plan_from(2_500, 2_500).collect::<Vec<_>>(), Vec::new());
        assert!(plan.plan_from(99, 10).next().is_none());
    }

    #[test]
    fn unaligned_offset_still_uses_first_frame_size_once() {
        let plan = FramePlanner::default()
            .plan_session(&schema(), Some(&sample(200, 50)), None)
            .unwrap();
        let spans: Vec<FrameSpan> = plan.plan_from(12_345, 20_000).collect();
        assert_eq!(spans[0].row_offset, 12_345);
        assert_eq!(spans[0].row_count, 1_000);
        assert_eq!(spans[1].row_offset, 13_345);
    }

    #[test]
    fn cache_key_matches_contract() {
        assert_eq!(frame_cache_key(12_000, 2_000), "12000:2000");
        let span = FrameSpan {
            frame_index: 0,
            row_offset: 0,
            row_count: 1_000,
        };
        assert_eq!(span.cache_key(), "0:1000");
    }
}

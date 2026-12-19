//! 会话级固定分帧规划。
//!
//! 定稿口径（优先于 ADR 现状）：
//! - 帧大小在一个会话内固定，仅 `/stream` 首帧固定 1,000 行；
//! - 删除逐帧对半减行 / 翻倍的自适应逻辑；
//! - 缓存键固定为 `${row_offset}:${row_count}`。

/// `/stream` 首帧固定行数。
pub const FIRST_FRAME_ROWS: usize = 1_000;
/// 帧行数默认档位。
pub const DEFAULT_FRAME_ROWS: usize = 2_000;
/// 帧行数硬下界。
pub const MIN_FRAME_ROWS: usize = 500;
/// 帧行数硬上界。
pub const MAX_FRAME_ROWS: usize = 4_000;

/// 前端帧缓存键：`${row_offset}:${row_count}`。
pub fn frame_cache_key(row_offset: u64, row_count: usize) -> String {
    format!("{row_offset}:{row_count}")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PlannerError {
    #[error("frame_rows {0} out of range [{MIN_FRAME_ROWS}, {MAX_FRAME_ROWS}]")]
    FrameRowsOutOfRange(usize),
}

/// 一次会话内的分帧器；创建后帧行数不再变化。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FramePlanner {
    frame_rows: usize,
    first_frame_rows: usize,
}

impl FramePlanner {
    pub fn new(frame_rows: usize) -> Result<Self, PlannerError> {
        if !(MIN_FRAME_ROWS..=MAX_FRAME_ROWS).contains(&frame_rows) {
            return Err(PlannerError::FrameRowsOutOfRange(frame_rows));
        }
        Ok(Self {
            frame_rows,
            first_frame_rows: FIRST_FRAME_ROWS,
        })
    }

    /// 会话基准帧行数（`/frames` 的 `frame_rows` 参数同样受此约束）。
    pub const fn frame_rows(&self) -> usize {
        self.frame_rows
    }

    /// 首帧行数，固定 1,000，不随配置变化。
    pub const fn first_frame_rows(&self) -> usize {
        self.first_frame_rows
    }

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
            planner: *self,
            next_offset: from.min(rows_total),
            rows_total,
            frame_index: 0,
        }
    }
}

impl Default for FramePlanner {
    fn default() -> Self {
        Self::new(DEFAULT_FRAME_ROWS).expect("default frame rows are in range")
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
    planner: FramePlanner,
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
        let planned = self.planner.rows_for_frame(self.frame_index) as u64;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_frame_rows_out_of_range() {
        assert_eq!(
            FramePlanner::new(499).unwrap_err(),
            PlannerError::FrameRowsOutOfRange(499)
        );
        assert_eq!(
            FramePlanner::new(4_001).unwrap_err(),
            PlannerError::FrameRowsOutOfRange(4_001)
        );
        assert!(FramePlanner::new(MIN_FRAME_ROWS).is_ok());
        assert!(FramePlanner::new(MAX_FRAME_ROWS).is_ok());
    }

    #[test]
    fn first_frame_is_fixed_and_rest_are_session_level() {
        let planner = FramePlanner::new(2_000).unwrap();
        assert_eq!(planner.first_frame_rows(), 1_000);
        assert_eq!(planner.rows_for_frame(0), 1_000);
        // 会话级固定：后续帧不随上一帧体积变化。
        for index in 1..10 {
            assert_eq!(planner.rows_for_frame(index), 2_000);
        }

        let planner = FramePlanner::new(4_000).unwrap();
        assert_eq!(planner.rows_for_frame(0), 1_000);
        assert_eq!(planner.rows_for_frame(1), 4_000);
        assert_eq!(planner.rows_for_frame(2), 4_000);
    }

    #[test]
    fn plan_covers_rows_without_gaps_or_overlap() {
        let planner = FramePlanner::new(2_000).unwrap();
        let spans: Vec<FrameSpan> = planner.plan_from(0, 5_000).collect();
        assert_eq!(spans.len(), 3);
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
                    row_count: 2_000
                },
                FrameSpan {
                    frame_index: 2,
                    row_offset: 3_000,
                    row_count: 2_000
                },
            ]
        );
        assert_eq!(spans.iter().map(|s| s.row_count).sum::<usize>(), 5_000);
    }

    #[test]
    fn plan_truncates_last_frame_and_stops_at_eof() {
        let planner = FramePlanner::new(2_000).unwrap();
        let spans: Vec<FrameSpan> = planner.plan_from(0, 2_500).collect();
        // 首帧 1,000 后剩 1,500 行，不足一个 2,000 行帧，末帧按剩余行数截断。
        assert_eq!(spans.len(), 2);
        assert_eq!(spans[0].row_count, 1_000);
        assert_eq!(spans[1].row_count, 1_500);
        assert_eq!(spans.iter().map(|s| s.row_count).sum::<usize>(), 2_500);
        assert_eq!(
            planner.plan_from(2_500, 2_500).collect::<Vec<_>>(),
            Vec::new()
        );
        // 起点越过总行数时同样得到空计划。
        assert!(planner.plan_from(99, 10).next().is_none());
    }

    #[test]
    fn plan_from_unaligned_offset_uses_first_frame_size_once() {
        let planner = FramePlanner::new(2_000).unwrap();
        let spans: Vec<FrameSpan> = planner.plan_from(12_345, 20_000).collect();
        assert_eq!(
            spans[0],
            FrameSpan {
                frame_index: 0,
                row_offset: 12_345,
                row_count: 1_000
            }
        );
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

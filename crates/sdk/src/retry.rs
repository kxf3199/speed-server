//! 重试口径（ADR-0001 v1.4 §3.6 / §9）。
//!
//! - 流式连接不重开：流内可重试错误 → 关闭连接，从最后完整帧下一行切 `/frames`，只切一次；
//! - `/frames` 每帧最多 1 次重试（共 2 次尝试）；
//! - 整表会话共享 3 次重试预算，耗尽后进入 JSON 降级状态；
//! - 流→分页切换、abort、首帧超时不计预算；
//! - 非可重试：4xx、SCHEMA_VERSION_UNSUPPORTED、SCHEMA_HASH_MISMATCH、PROTOCOL_*。

use std::collections::BTreeMap;

use crate::error::SdkError;

/// 默认单帧重试次数（共 2 次尝试）。
pub const DEFAULT_PER_FRAME_RETRIES: u32 = 1;
/// 默认整表共享重试预算。
pub const DEFAULT_TOTAL_RETRIES: u32 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetryPolicy {
    pub per_frame: u32,
    pub total: u32,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            per_frame: DEFAULT_PER_FRAME_RETRIES,
            total: DEFAULT_TOTAL_RETRIES,
        }
    }
}

impl RetryPolicy {
    pub const fn new(per_frame: u32, total: u32) -> Self {
        Self { per_frame, total }
    }
}

/// 会话重试状态快照：按 frameKey 的尝试次数 + 整表已用预算。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RetryState {
    pub frame_attempts: BTreeMap<String, u32>,
    pub global_retries: u32,
    pub total: u32,
}

impl RetryState {
    pub fn exhausted(&self) -> bool {
        self.global_retries >= self.total
    }

    pub fn frame_attempts_for(&self, frame_key: &str) -> u32 {
        self.frame_attempts.get(frame_key).copied().unwrap_or(0)
    }
}

/// 重试账本：帧额度 + 整表预算。
#[derive(Debug, Clone)]
pub struct RetryLedger {
    policy: RetryPolicy,
    attempts: BTreeMap<String, u32>,
    global_retries: u32,
}

impl RetryLedger {
    pub fn new(policy: RetryPolicy) -> Self {
        Self {
            policy,
            attempts: BTreeMap::new(),
            global_retries: 0,
        }
    }

    pub fn policy(&self) -> RetryPolicy {
        self.policy
    }

    pub fn global_retries(&self) -> u32 {
        self.global_retries
    }

    pub fn remaining(&self) -> u32 {
        self.policy.total.saturating_sub(self.global_retries)
    }

    pub fn exhausted(&self) -> bool {
        self.global_retries >= self.policy.total
    }

    pub fn can_retry(&self, frame_key: &str) -> bool {
        !self.exhausted()
            && self.attempts.get(frame_key).copied().unwrap_or(0) < self.policy.per_frame
    }

    /// 记一次重试；额度或预算不足时返回 false 且不计数。
    pub fn record_retry(&mut self, frame_key: &str) -> bool {
        if !self.can_retry(frame_key) {
            return false;
        }
        *self.attempts.entry(frame_key.to_string()).or_insert(0) += 1;
        self.global_retries += 1;
        true
    }

    pub fn state(&self) -> RetryState {
        RetryState {
            frame_attempts: self.attempts.clone(),
            global_retries: self.global_retries,
            total: self.policy.total,
        }
    }
}

/// 可重试判定：目录可重试且非 4xx；协议/版本/哈希类硬失败不属于可重试。
pub fn is_retryable(error: &SdkError) -> bool {
    error.should_retry()
}

/// 由帧上下文构造 frameKey：`<schema_hash>:<row_offset>:<row_count>`。
pub fn frame_key(schema_hash: Option<u64>, row_offset: u64, row_count: u64) -> String {
    format!(
        "{:016x}:{}:{}",
        schema_hash.unwrap_or(0),
        row_offset,
        row_count
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::ErrorCode;

    #[test]
    fn per_frame_and_global_budget_are_enforced() {
        let mut ledger = RetryLedger::new(RetryPolicy::new(1, 3));
        assert!(ledger.record_retry("a:0:6"));
        assert!(!ledger.can_retry("a:0:6"));
        assert!(!ledger.record_retry("a:0:6"));
        assert!(ledger.record_retry("a:6:6"));
        assert!(ledger.record_retry("a:12:6"));
        assert!(!ledger.record_retry("a:18:6"));
        assert_eq!(ledger.global_retries(), 3);
        assert!(ledger.exhausted());
        let state = ledger.state();
        assert_eq!(state.frame_attempts_for("a:0:6"), 1);
        assert_eq!(state.global_retries, 3);
    }

    #[test]
    fn classifies_non_retryable_errors() {
        let mut http = SdkError::new(ErrorCode::NetHttpStatus, "HTTP 404");
        http.context.http_status = Some(404);
        assert!(!is_retryable(&http));

        let mut server = SdkError::new(ErrorCode::NetHttpStatus, "HTTP 503");
        server.context.http_status = Some(503);
        assert!(is_retryable(&server));

        assert!(!is_retryable(&SdkError::new(
            ErrorCode::SchemaVersionUnsupported,
            "v2"
        )));
        assert!(!is_retryable(&SdkError::new(
            ErrorCode::SchemaHashMismatch,
            "hash"
        )));
        assert!(!is_retryable(&SdkError::new(
            ErrorCode::FrameBadMagic,
            "magic"
        )));
        assert!(is_retryable(&SdkError::new(
            ErrorCode::FrameChecksumMismatch,
            "crc"
        )));
        assert!(is_retryable(&SdkError::new(
            ErrorCode::NetStreamClosed,
            "closed"
        )));
    }
}

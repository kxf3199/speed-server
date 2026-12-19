//! best-effort 心跳计时（ADR-0001 v1.3.1 §2.3 / §4.4）。

use std::time::{Duration, Instant};

/// 距上一次 DATA 写成功超过 `idle` 时触发心跳。
#[derive(Debug, Clone)]
pub struct HeartbeatTimer {
    idle: Duration,
    last_data_write: Instant,
}

impl HeartbeatTimer {
    pub fn new(idle: Duration) -> Self {
        Self {
            idle,
            last_data_write: Instant::now(),
        }
    }

    pub fn idle(&self) -> Duration {
        self.idle
    }

    pub fn should_emit(&self, now: Instant) -> bool {
        now.duration_since(self.last_data_write) >= self.idle
    }

    pub fn deadline(&self) -> Instant {
        self.last_data_write + self.idle
    }

    pub fn on_data_write(&mut self, now: Instant) {
        self.last_data_write = now;
    }

    /// 心跳发送成功后重新计时；失败不升级为致命错误。
    pub fn on_heartbeat(&mut self, now: Instant) {
        self.last_data_write = now;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emits_after_idle_window() {
        let start = Instant::now();
        let mut timer = HeartbeatTimer::new(Duration::from_secs(10));
        timer.on_data_write(start);
        assert!(!timer.should_emit(start + Duration::from_secs(9)));
        assert!(timer.should_emit(start + Duration::from_secs(10)));

        timer.on_heartbeat(start + Duration::from_secs(10));
        assert!(!timer.should_emit(start + Duration::from_secs(11)));
        assert!(timer.should_emit(start + Duration::from_secs(20)));
    }
}

//! 服务端配置：全部来自环境变量，启动即校验。

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use speedteam_dataset::{FramePlanner, PlannerError, FIRST_FRAME_ROWS};

pub const ENV_BIND: &str = "SPEEDTEAM_BIND";
pub const ENV_DATA_ROOT: &str = "SPEEDTEAM_DATA_ROOT";
pub const ENV_TABLE_STREAM_ENABLED: &str = "SPEEDTEAM_TABLE_STREAM_ENABLED";
pub const ENV_FRAME_ROWS: &str = "SPEEDTEAM_FRAME_ROWS";
pub const ENV_FIRST_FRAME_ROWS: &str = "SPEEDTEAM_FIRST_FRAME_ROWS";
pub const ENV_HEARTBEAT_INTERVAL: &str = "SPEEDTEAM_HEARTBEAT_INTERVAL";
pub const ENV_STREAM_WRITE_TIMEOUT: &str = "SPEEDTEAM_STREAM_WRITE_TIMEOUT";
pub const ENV_SAMPLE_ROWS: &str = "SPEEDTEAM_SAMPLE_ROWS";
const ENV_BLOCKING_THREADS: &str = "SPEEDTEAM_BLOCKING_THREADS";
const ENV_MAX_CONCURRENT_STREAMS: &str = "SPEEDTEAM_MAX_CONCURRENT_STREAMS";
const ENV_ZSTD_BOOTSTRAP_LEVEL: &str = "SPEEDTEAM_ZSTD_BOOTSTRAP_LEVEL";
const ENV_ZSTD_STEADY_LEVEL: &str = "SPEEDTEAM_ZSTD_STEADY_LEVEL";
// ADR-0001 v1.6：阻塞池 2、并发流上限 8。
const DEFAULT_BLOCKING_THREADS: usize = 2;
const DEFAULT_MAX_CONCURRENT_STREAMS: usize = 8;
/// 带宽受限模式（steady=L19）下的固定配套：阻塞池 4、并发 4。
const BANDWIDTH_BLOCKING_THREADS: usize = 4;
const BANDWIDTH_MAX_CONCURRENT_STREAMS: usize = 4;

const DEFAULT_BIND: &str = "0.0.0.0:8088";
const DEFAULT_DATA_ROOT: &str = "/srv/speedteam/fixtures";
const DEFAULT_HEARTBEAT_SECS: u64 = 10;
const DEFAULT_WRITE_TIMEOUT_SECS: u64 = 300;
const DEFAULT_SAMPLE_ROWS: usize = 2_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerConfig {
    pub bind: SocketAddr,
    pub data_root: PathBuf,
    /// 对应预留开关 `table_stream.enabled`。
    pub table_stream_enabled: bool,
    /// 会话级固定帧行数覆盖；`None` 表示未设置，由规划器估算。
    pub frame_rows: Option<usize>,
    /// `/stream` 首帧行数，定稿口径为固定 1,000。
    pub first_frame_rows: usize,
    pub heartbeat_interval: Duration,
    pub stream_write_timeout: Duration,
    /// codec 判定样本行数。
    pub sample_rows: usize,
    /// 阻塞线程池大小（L19 编码在此执行）。
    pub blocking_threads: usize,
    /// `/stream` 并发流上限，超出排队；排队超时 503。
    pub max_concurrent_streams: usize,
    /// `/stream` 前 3 帧 Zstd 级别。
    pub zstd_bootstrap_level: i32,
    /// `/stream` 第 4 帧起 Zstd 级别；回退 L6 时与 bootstrap 相同。
    pub zstd_steady_level: i32,
}

impl ServerConfig {
    pub fn from_env() -> Result<Self, ConfigError> {
        Self::from_lookup(|key| std::env::var(key).ok())
    }

    /// 便于测试的注入口；只接受显式给定的值，未给定的取默认。
    pub fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> Result<Self, ConfigError> {
        let bind_raw = lookup(ENV_BIND).unwrap_or_else(|| DEFAULT_BIND.to_string());
        let bind = bind_raw
            .parse::<SocketAddr>()
            .map_err(|_| ConfigError::InvalidValue {
                key: ENV_BIND,
                value: bind_raw.clone(),
                expected: "ip:port",
            })?;

        let data_root =
            PathBuf::from(lookup(ENV_DATA_ROOT).unwrap_or_else(|| DEFAULT_DATA_ROOT.to_string()));

        let table_stream_enabled = match lookup(ENV_TABLE_STREAM_ENABLED) {
            None => true,
            Some(raw) => parse_bool(&raw).ok_or(ConfigError::InvalidValue {
                key: ENV_TABLE_STREAM_ENABLED,
                value: raw,
                expected: "true|false",
            })?,
        };

        let frame_rows = match lookup(ENV_FRAME_ROWS) {
            None => None,
            Some(raw) => Some(
                raw.parse::<usize>()
                    .map_err(|_| ConfigError::InvalidValue {
                        key: ENV_FRAME_ROWS,
                        value: raw.clone(),
                        expected: "500..=4000",
                    })?,
            ),
        };
        FramePlanner::new(frame_rows)?;

        let first_frame_rows = match lookup(ENV_FIRST_FRAME_ROWS) {
            None => FIRST_FRAME_ROWS,
            Some(raw) => {
                let rows = raw
                    .parse::<usize>()
                    .map_err(|_| ConfigError::InvalidValue {
                        key: ENV_FIRST_FRAME_ROWS,
                        value: raw.clone(),
                        expected: "1000",
                    })?;
                if rows != FIRST_FRAME_ROWS {
                    return Err(ConfigError::FirstFrameRowsLocked(rows));
                }
                rows
            }
        };

        let heartbeat_interval = parse_secs(
            lookup(ENV_HEARTBEAT_INTERVAL),
            ENV_HEARTBEAT_INTERVAL,
            DEFAULT_HEARTBEAT_SECS,
        )?;
        let stream_write_timeout = parse_secs(
            lookup(ENV_STREAM_WRITE_TIMEOUT),
            ENV_STREAM_WRITE_TIMEOUT,
            DEFAULT_WRITE_TIMEOUT_SECS,
        )?;
        let sample_rows = match lookup(ENV_SAMPLE_ROWS) {
            None => DEFAULT_SAMPLE_ROWS,
            Some(raw) => {
                let rows = raw
                    .parse::<usize>()
                    .map_err(|_| ConfigError::InvalidValue {
                        key: ENV_SAMPLE_ROWS,
                        value: raw.clone(),
                        expected: "> 0",
                    })?;
                if rows == 0 {
                    return Err(ConfigError::InvalidValue {
                        key: ENV_SAMPLE_ROWS,
                        value: raw,
                        expected: "> 0",
                    });
                }
                rows
            }
        };

        // ADR v1.6 §8.2：阻塞池大小、并发流上限、Zstd 分级（回退 L6 时两级都设 6）。
        let blocking_raw = lookup(ENV_BLOCKING_THREADS);
        let concurrency_raw = lookup(ENV_MAX_CONCURRENT_STREAMS);
        let blocking_threads = parse_range(
            blocking_raw.clone(),
            ENV_BLOCKING_THREADS,
            DEFAULT_BLOCKING_THREADS,
            1..=64,
        )?;
        let max_concurrent_streams = parse_range(
            concurrency_raw.clone(),
            ENV_MAX_CONCURRENT_STREAMS,
            DEFAULT_MAX_CONCURRENT_STREAMS,
            1..=64,
        )?;
        let zstd_bootstrap_level = parse_range(
            lookup(ENV_ZSTD_BOOTSTRAP_LEVEL),
            ENV_ZSTD_BOOTSTRAP_LEVEL,
            speedteam_protocol::ZSTD_LEVEL as usize,
            1..=22,
        )? as i32;
        // 回退决定：v3 分级实测 53.32%（P95 同值）未达 50%，默认稳态级别回到 L6。
        // 需要恢复分级时设 SPEEDTEAM_ZSTD_STEADY_LEVEL=19。
        let zstd_steady_level = parse_range(
            lookup(ENV_ZSTD_STEADY_LEVEL),
            ENV_ZSTD_STEADY_LEVEL,
            speedteam_protocol::ZSTD_LEVEL as usize,
            1..=22,
        )? as i32;

        // 带宽受限模式必须成对生效：steady=19 时阻塞池 4、并发 4，避免静默的不匹配组合。
        let (blocking_threads, max_concurrent_streams) = resolve_bandwidth_mode(
            zstd_steady_level,
            blocking_threads,
            max_concurrent_streams,
            blocking_raw.is_some(),
            concurrency_raw.is_some(),
        );

        Ok(Self {
            bind,
            data_root,
            table_stream_enabled,
            frame_rows,
            first_frame_rows,
            heartbeat_interval,
            stream_write_timeout,
            sample_rows,
            blocking_threads,
            max_concurrent_streams,
            zstd_bootstrap_level,
            zstd_steady_level,
        })
    }

    pub fn for_tests(data_root: &Path) -> Self {
        Self {
            bind: "127.0.0.1:0".parse().expect("valid test bind address"),
            data_root: data_root.to_path_buf(),
            table_stream_enabled: true,
            frame_rows: None,
            first_frame_rows: FIRST_FRAME_ROWS,
            heartbeat_interval: Duration::from_secs(10),
            stream_write_timeout: Duration::from_secs(300),
            sample_rows: DEFAULT_SAMPLE_ROWS,
            blocking_threads: DEFAULT_BLOCKING_THREADS,
            max_concurrent_streams: DEFAULT_MAX_CONCURRENT_STREAMS,
            zstd_bootstrap_level: speedteam_protocol::ZSTD_LEVEL,
            zstd_steady_level: speedteam_protocol::ZSTD_LEVEL,
        }
    }
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ConfigError {
    #[error("invalid value for {key}: `{value}` (expected {expected})")]
    InvalidValue {
        key: &'static str,
        value: String,
        expected: &'static str,
    },
    #[error("first frame rows fixed at 1000, got {0}")]
    FirstFrameRowsLocked(usize),
    #[error(transparent)]
    Planner(#[from] PlannerError),
}

fn parse_bool(raw: &str) -> Option<bool> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" | "on" => Some(true),
        "false" | "0" | "no" | "off" => Some(false),
        _ => None,
    }
}

/// 接受纯秒数或 `10s` / `300s` 形式。
/// 解析并校验整数区间。
/// 带宽受限模式（`STEADY_LEVEL=19`）自动配套：阻塞池 4 线程、并发流 4。
///
/// 显式设置了不同值时打印告警并覆盖，避免「开了 L19 但并发 8、阻塞池 2」的静默组合。
fn resolve_bandwidth_mode(
    steady_level: i32,
    blocking_threads: usize,
    max_concurrent_streams: usize,
    blocking_explicit: bool,
    concurrency_explicit: bool,
) -> (usize, usize) {
    if steady_level != speedteam_protocol::ZSTD_LEVEL_BULK {
        return (blocking_threads, max_concurrent_streams);
    }
    if (blocking_explicit && blocking_threads != BANDWIDTH_BLOCKING_THREADS)
        || (concurrency_explicit && max_concurrent_streams != BANDWIDTH_MAX_CONCURRENT_STREAMS)
    {
        tracing::warn!(
            blocking_threads,
            max_concurrent_streams,
            "steady_level=19 需要阻塞池 4 / 并发 4，已忽略显式配置"
        );
    }
    (BANDWIDTH_BLOCKING_THREADS, BANDWIDTH_MAX_CONCURRENT_STREAMS)
}

fn parse_range(
    raw: Option<String>,
    key: &'static str,
    default: usize,
    range: std::ops::RangeInclusive<usize>,
) -> Result<usize, ConfigError> {
    let Some(raw) = raw else {
        return Ok(default);
    };
    let value = raw
        .parse::<usize>()
        .map_err(|_| ConfigError::InvalidValue {
            key,
            value: raw.clone(),
            expected: "整数区间内",
        })?;
    if !range.contains(&value) {
        return Err(ConfigError::InvalidValue {
            key,
            value: raw,
            expected: "整数区间内",
        });
    }
    Ok(value)
}

fn parse_secs(
    raw: Option<String>,
    key: &'static str,
    default_secs: u64,
) -> Result<Duration, ConfigError> {
    let Some(raw) = raw else {
        return Ok(Duration::from_secs(default_secs));
    };
    let trimmed = raw.trim().trim_end_matches('s');
    let secs = trimmed
        .parse::<u64>()
        .map_err(|_| ConfigError::InvalidValue {
            key,
            value: raw.clone(),
            expected: "seconds, e.g. 10s",
        })?;
    if secs == 0 {
        return Err(ConfigError::InvalidValue {
            key,
            value: raw,
            expected: "> 0 seconds",
        });
    }
    Ok(Duration::from_secs(secs))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bandwidth_mode_forces_four_and_four() {
        // steady=19 时无论显式配置如何，都收敛到 4/4。
        assert_eq!(resolve_bandwidth_mode(19, 2, 8, false, false), (4, 4));
        assert_eq!(resolve_bandwidth_mode(19, 8, 8, true, true), (4, 4));
        // 非 19 时保持原值。
        assert_eq!(resolve_bandwidth_mode(6, 2, 8, false, false), (2, 8));
        assert_eq!(resolve_bandwidth_mode(6, 3, 5, true, true), (3, 5));
    }

    fn lookup(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let owned: Vec<(String, String)> = pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        move |key| owned.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone())
    }

    #[test]
    fn defaults_match_adr() {
        let config = ServerConfig::from_lookup(|_| None).unwrap();
        assert_eq!(config.bind.port(), 8088);
        assert_eq!(config.data_root, PathBuf::from("/srv/speedteam/fixtures"));
        assert!(config.table_stream_enabled);
        assert_eq!(config.frame_rows, None);
        assert_eq!(config.first_frame_rows, 1_000);
        assert_eq!(config.heartbeat_interval, Duration::from_secs(10));
        assert_eq!(config.stream_write_timeout, Duration::from_secs(300));
    }

    #[test]
    fn parses_all_env_overrides() {
        let config = ServerConfig::from_lookup(lookup(&[
            (ENV_BIND, "127.0.0.1:9000"),
            (ENV_DATA_ROOT, "/tmp/fixtures"),
            (ENV_TABLE_STREAM_ENABLED, "false"),
            (ENV_FRAME_ROWS, "500"),
            (ENV_HEARTBEAT_INTERVAL, "5s"),
            (ENV_STREAM_WRITE_TIMEOUT, "120"),
            (ENV_SAMPLE_ROWS, "1000"),
        ]))
        .unwrap();
        assert_eq!(config.bind, "127.0.0.1:9000".parse().unwrap());
        assert_eq!(config.data_root, PathBuf::from("/tmp/fixtures"));
        assert!(!config.table_stream_enabled);
        assert_eq!(config.frame_rows, Some(500));
        assert_eq!(config.heartbeat_interval, Duration::from_secs(5));
        assert_eq!(config.stream_write_timeout, Duration::from_secs(120));
        assert_eq!(config.sample_rows, 1_000);
    }

    #[test]
    fn rejects_frame_rows_out_of_range() {
        let err = ServerConfig::from_lookup(lookup(&[(ENV_FRAME_ROWS, "100")])).unwrap_err();
        assert!(matches!(err, ConfigError::Planner(_)));
    }

    #[test]
    fn rejects_changed_first_frame_rows() {
        let err = ServerConfig::from_lookup(lookup(&[(ENV_FIRST_FRAME_ROWS, "2000")])).unwrap_err();
        assert_eq!(err, ConfigError::FirstFrameRowsLocked(2_000));
    }

    #[test]
    fn rejects_invalid_values() {
        for (key, value) in [
            (ENV_BIND, "not-an-addr"),
            (ENV_TABLE_STREAM_ENABLED, "maybe"),
            (ENV_FRAME_ROWS, "abc"),
            (ENV_HEARTBEAT_INTERVAL, "0s"),
            (ENV_SAMPLE_ROWS, "0"),
        ] {
            let err = ServerConfig::from_lookup(lookup(&[(key, value)])).unwrap_err();
            assert!(matches!(err, ConfigError::InvalidValue { .. }));
        }
    }
}

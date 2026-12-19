//! 微基准骨架。
//!
//! 首期只测「不依赖 v1.1 编码实现」的帧层能力：帧头编解码、12B 前缀、
//! CRC32 与整帧拼装。codec 吞吐与压缩后体积留到 `encode_frame_body` 落地后补。

use std::time::Instant;

use serde::Serialize;

/// 单条基准结果；字段口径固定，便于历史对比。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BenchResult {
    pub name: &'static str,
    pub iterations: u64,
    pub elapsed_ns: u128,
    pub ns_per_op: f64,
    pub ops_per_sec: f64,
}

/// 一次报告。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BenchReport {
    pub protocol_version: u16,
    pub results: Vec<BenchResult>,
}

impl BenchReport {
    pub fn new(results: Vec<BenchResult>) -> Self {
        Self {
            protocol_version: speedteam_protocol::PROTOCOL_VERSION,
            results,
        }
    }

    pub fn to_json_pretty(&self) -> String {
        serde_json::to_string_pretty(self).expect("bench report is serializable")
    }
}

/// 运行若干次并统计，`elapsed_ns` 为整轮耗时，`ns_per_op` 为单次耗时。
pub fn measure(name: &'static str, iterations: u64, mut op: impl FnMut()) -> BenchResult {
    assert!(iterations > 0, "iterations must be positive");
    let started = Instant::now();
    for _ in 0..iterations {
        op();
    }
    let elapsed_ns = started.elapsed().as_nanos();
    let ns_per_op = elapsed_ns as f64 / iterations as f64;
    BenchResult {
        name,
        iterations,
        elapsed_ns,
        ns_per_op,
        ops_per_sec: if ns_per_op > 0.0 {
            1e9 / ns_per_op
        } else {
            f64::INFINITY
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use speedteam_protocol::{crc32, FrameHeader, FrameType, PayloadPrefix};
    use std::hint::black_box;

    #[test]
    fn measure_collects_consistent_numbers() {
        let mut counter = 0u32;
        let result = measure("sanity", 100, || {
            counter += 1;
            black_box(counter);
        });
        assert_eq!(result.iterations, 100);
        assert!(result.elapsed_ns > 0);
        assert!(result.ns_per_op > 0.0);
        assert!(result.ops_per_sec > 0.0);
    }

    #[test]
    fn report_is_serializable() {
        let report = BenchReport::new(vec![measure("noop", 10, || {
            black_box(1u8);
        })]);
        let json = report.to_json_pretty();
        assert!(json.contains("\"protocol_version\": 1"));
        assert!(json.contains("\"name\": \"noop\""));
    }

    #[test]
    fn frame_roundtrip_is_measurable() {
        let header = FrameHeader::new(FrameType::Data, 0, 0, 1_000, 12, crc32(b"payload"));
        let bytes = header.encode().unwrap();
        let result = measure("frame_header_decode", 1_000, || {
            black_box(FrameHeader::decode(&bytes).unwrap());
        });
        assert!(result.ns_per_op > 0.0);

        let prefix = PayloadPrefix::new([1, 2, 3, 4, 5, 6, 7, 8], 1_024);
        let prefix_bytes = prefix.encode();
        let decoded = measure("payload_prefix_decode", 1_000, || {
            black_box(PayloadPrefix::decode(&prefix_bytes).unwrap());
        });
        assert!(decoded.ns_per_op > 0.0);
    }
}

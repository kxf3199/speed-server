//! 输出帧层基准 JSON 报告。
//!
//! 用法：`cargo run --release -p speedteam-bench --bin bench-report [-- --iterations 100000]`

use std::hint::black_box;

use speedteam_bench::{measure, BenchReport};
use speedteam_protocol::{crc32, FrameHeader, FrameType, PayloadPrefix};

fn main() {
    let iterations = parse_iterations();

    let payload = vec![0x5Au8; 256 * 1024];
    let header = FrameHeader::new(
        FrameType::Data,
        0,
        0,
        2_000,
        payload.len() as u32,
        crc32(&payload),
    );
    let header_bytes = header.encode().expect("header encodes");
    let prefix = PayloadPrefix::new([0xAB; 8], payload.len() as u32);
    let prefix_bytes = prefix.encode();

    let mut results = Vec::new();
    results.push(measure("frame_header_encode", iterations, || {
        black_box(header.encode().expect("header encodes"));
    }));
    results.push(measure("frame_header_decode", iterations, || {
        black_box(FrameHeader::decode(&header_bytes).expect("header decodes"));
    }));
    results.push(measure("payload_prefix_encode", iterations, || {
        black_box(prefix.encode());
    }));
    results.push(measure("payload_prefix_decode", iterations, || {
        black_box(PayloadPrefix::decode(&prefix_bytes).expect("prefix decodes"));
    }));
    results.push(measure("crc32_256kib", iterations.min(2_000), || {
        black_box(crc32(&payload));
    }));
    results.push(measure(
        "frame_assemble_256kib",
        iterations.min(2_000),
        || {
            let mut frame = Vec::with_capacity(header_bytes.len() + payload.len());
            frame.extend_from_slice(&header_bytes);
            frame.extend_from_slice(&payload);
            black_box(frame.len());
        },
    ));

    let report = BenchReport::new(results);
    println!("{}", report.to_json_pretty());
}

fn parse_iterations() -> u64 {
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--iterations" {
            let raw = args.next().expect("--iterations requires a value");
            let value: u64 = raw
                .parse()
                .expect("--iterations must be a positive integer");
            assert!(value > 0, "--iterations must be positive");
            return value;
        }
    }
    50_000
}

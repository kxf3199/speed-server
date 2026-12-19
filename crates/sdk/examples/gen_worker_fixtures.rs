//! 生成 decode-worker 的测试 fixture（profile v3）。
//!
//! 运行：`cargo run -p speed-stream --example gen_worker_fixtures`
//! 产物写入 `web/packages/decode-worker/test/fixtures/`，需提交入库。
//!
//! 数据形状固定为 worker 测试断言的最小集：
//! - 3 列：`id`（单调 Int64 → delta/r3）、`name`（唯一文本 → plain/r4）、`region`（5 个值 → dictionary/r2）；
//! - 5,000 行，两帧（1,000 + 4,000），END 为 complete；
//! - SCHEMA 帧带 stats（样本 2,000 行）。

use std::path::PathBuf;
use std::sync::Arc;

use arrow::array::{ArrayRef, Int64Array, StringArray};
use arrow::datatypes::{DataType, Field, Schema};
use arrow::record_batch::RecordBatch;
use speedteam_protocol::{
    build_codec_schema, encode_data_frame, encode_end_frame, encode_schema_frame,
    encode_schema_message, encode_stats_json, plan_profile, EndBody, EndReason, ProfileConfig,
    SchemaStats,
};

const ROWS: usize = 5_000;
const FIRST_FRAME_ROWS: usize = 1_000;
const SAMPLE_ROWS: usize = 2_000;

fn batch(start: usize, len: usize) -> RecordBatch {
    let schema = Arc::new(Schema::new(vec![
        Field::new("id", DataType::Int64, false),
        Field::new("name", DataType::Utf8, false),
        Field::new("region", DataType::Utf8, false),
    ]));
    let ids: Vec<i64> = (start..start + len).map(|row| row as i64).collect();
    let names: Vec<String> = (start..start + len)
        .map(|row| format!("name-{row:07}"))
        .collect();
    let regions: Vec<String> = (start..start + len)
        .map(|row| format!("region-{}", row % 5))
        .collect();
    RecordBatch::try_new(
        schema,
        vec![
            Arc::new(Int64Array::from(ids)) as ArrayRef,
            Arc::new(StringArray::from(names)) as ArrayRef,
            Arc::new(StringArray::from(regions)) as ArrayRef,
        ],
    )
    .expect("batch")
}

fn main() {
    let sample = batch(0, SAMPLE_ROWS);
    let profile = plan_profile(
        &sample,
        &ProfileConfig {
            sample_rows: SAMPLE_ROWS as u32,
            ..ProfileConfig::default()
        },
    );
    let logical = sample.schema();
    let physical = build_codec_schema(&logical, 1, &profile).expect("physical schema");
    let message = encode_schema_message(&physical).expect("schema message");
    let hash = speedteam_protocol::schema_hash(&message);
    let stats = SchemaStats::from_profile(&profile);

    let schema_frame = encode_schema_frame(&message, Some(&stats), hash.0).expect("schema frame");
    let first = batch(0, FIRST_FRAME_ROWS);
    let second = batch(FIRST_FRAME_ROWS, ROWS - FIRST_FRAME_ROWS);
    let first_frame = encode_data_frame(&first, &profile, hash.0, 0, 0).expect("first data frame");
    let second_frame = encode_data_frame(&second, &profile, hash.0, 1, FIRST_FRAME_ROWS as u64)
        .expect("second data frame");
    let end = encode_end_frame(&EndBody::new(ROWS as u64, 2, EndReason::Complete), hash.0)
        .expect("end frame");

    let mut stream = schema_frame.clone();
    stream.extend_from_slice(&first_frame);
    stream.extend_from_slice(&second_frame);
    stream.extend_from_slice(&end);

    let out = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../web/packages/decode-worker/test/fixtures");
    std::fs::create_dir_all(&out).expect("create fixtures dir");
    std::fs::write(out.join("schema_msg.bin"), &message).expect("schema msg");
    std::fs::write(
        out.join("stats.json"),
        encode_stats_json(&stats).expect("stats json"),
    )
    .expect("stats");
    std::fs::write(
        out.join("data0.bin"),
        speedteam_protocol::encode_data_payload(&first, &profile).expect("data payload"),
    )
    .expect("data0");
    std::fs::write(out.join("stream.bin"), &stream).expect("stream");
    println!(
        "fixtures written: schema_hash={} profile=v{}",
        hash.to_hex(),
        speedteam_protocol::CODEC_PROFILE_VERSION
    );
}

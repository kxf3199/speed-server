//! 生成跨语言 golden 快照（Rust 编码 → TS 解析）。
//!
//! 运行：
//! `cargo run -p speed-stream --example gen_fixtures`
//!
//! 产物写入 `web/packages/stream-client/test/fixtures/`，需提交入库。

use std::path::PathBuf;
use std::sync::Arc;

use arrow::array::{ArrayRef, Float64Array, Int32Array, StringArray};
use arrow::datatypes::{DataType, Field, Schema};
use arrow::record_batch::RecordBatch;
use speedteam_protocol::{
    build_codec_schema, encode_data_frame, encode_schema_frame, plan_profile, ProfileConfig,
};
use speed_stream::SchemaHandle;

fn fixture_batch() -> (RecordBatch, SchemaHandle, speedteam_protocol::CodecProfile) {
    let logical = Arc::new(Schema::new(vec![
        Field::new("id", DataType::Int32, false),
        Field::new("region", DataType::Utf8, true),
        Field::new("amount", DataType::Float64, true),
    ]));
    let batch = RecordBatch::try_new(
        logical.clone(),
        vec![
            Arc::new(Int32Array::from_iter_values(0..6)) as ArrayRef,
            Arc::new(StringArray::from_iter_values([
                "cn-east", "cn-east", "us-west", "us-west", "cn-east", "us-west",
            ])) as ArrayRef,
            Arc::new(Float64Array::from_iter_values([
                1.5, 2.5, 3.5, 4.5, 5.5, 6.5,
            ])) as ArrayRef,
        ],
    )
    .expect("fixture batch");
    let profile = plan_profile(&batch, &ProfileConfig::default());
    let physical = build_codec_schema(&logical, 1, &profile).expect("physical schema");
    (
        batch,
        SchemaHandle::from_schema(physical).expect("schema handle"),
        profile,
    )
}

fn main() {
    let (batch, schema, profile) = fixture_batch();
    let schema_frame = encode_schema_frame(schema.schema_message(), None, schema.schema_hash().0)
        .expect("schema frame");
    let data_frame = encode_data_frame(&batch, &profile, schema.schema_hash().0, 0, 0)
        .expect("data frame");
    let end_frame = speedteam_protocol::encode_end_frame(
        &speedteam_protocol::EndBody::new(6, 1, speedteam_protocol::EndReason::Complete),
        schema.schema_hash().0,
    )
    .expect("end frame");

    let out_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../web/packages/stream-client/test/fixtures");
    std::fs::create_dir_all(&out_dir).expect("create fixtures dir");
    std::fs::write(out_dir.join("golden_schema_frame.bin"), &schema_frame).expect("write schema");
    std::fs::write(out_dir.join("golden_data_frame.bin"), &data_frame).expect("write data");
    std::fs::write(out_dir.join("golden_end_frame.bin"), &end_frame).expect("write end");

    let mut stream_response = schema_frame.clone();
    stream_response.extend_from_slice(&data_frame);
    stream_response.extend_from_slice(&end_frame);
    std::fs::write(out_dir.join("golden_stream_response.bin"), &stream_response)
        .expect("write stream response");
    std::fs::write(out_dir.join("golden_end_only_response.bin"), &end_frame)
        .expect("write end only");

    let meta = serde_json::json!({
        "schemaHashHex": schema.schema_hash().to_hex(),
        "schemaVersion": schema.schema_version(),
        "codecProfileVersion": schema.codec_profile_version(),
        "rowCount": batch.num_rows(),
        "columns": schema.columns().iter().map(|column| serde_json::json!({
            "name": column.name,
            "codec": column.codec.as_str(),
            "nullable": column.nullable,
        })).collect::<Vec<_>>(),
        "rows": vec![
            serde_json::json!({"id": 0, "region": "cn-east", "amount": 1.5}),
            serde_json::json!({"id": 1, "region": "cn-east", "amount": 2.5}),
            serde_json::json!({"id": 2, "region": "us-west", "amount": 3.5}),
            serde_json::json!({"id": 3, "region": "us-west", "amount": 4.5}),
            serde_json::json!({"id": 4, "region": "cn-east", "amount": 5.5}),
            serde_json::json!({"id": 5, "region": "us-west", "amount": 6.5}),
        ],
    });
    std::fs::write(
        out_dir.join("golden.json"),
        serde_json::to_vec_pretty(&meta).expect("json"),
    )
    .expect("write json");

    println!("fixtures written to {}", out_dir.display());
    println!(
        "schema_hash={} schema_bytes={} data_bytes={}",
        schema.schema_hash().to_hex(),
        schema_frame.len(),
        data_frame.len()
    );
}

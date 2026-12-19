//! golden 快照：帧头字节、schema hash、跨语言 fixture（`examples/gen_fixtures.rs` 生成）。

use std::sync::Arc;

use arrow::array::{ArrayRef, Float64Array, Int32Array, StringArray};
use arrow::datatypes::{DataType, Field, Schema};
use arrow::record_batch::RecordBatch;
use speedteam_protocol::{
    build_codec_schema, decode_payload, decode_schema_body, encode_schema_message, plan_profile,
    FrameDecoder, FrameType, ProfileConfig,
};
use speed_stream::{FrameHeader, PayloadPrefix, SchemaHandle, FRAME_HEADER_LEN, PAYLOAD_PREFIX_LEN};

fn fixture_dir() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../web/packages/stream-client/test/fixtures")
}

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
    .unwrap();
    let profile = plan_profile(&batch, &ProfileConfig::default());
    let physical = build_codec_schema(&logical, 1, &profile).unwrap();
    (
        batch,
        SchemaHandle::from_schema(physical).unwrap(),
        profile,
    )
}

#[test]
fn golden_header_bytes_are_frozen() {
    let header = FrameHeader::data(0, 2_000, 1_000, 0x102, 0x4142_4344);
    let mut bytes = [0u8; FRAME_HEADER_LEN];
    header.encode(&mut bytes).unwrap();
    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    assert_eq!(
        hex,
        "5354524d010002000000000000000000d007000000000000e80300000201000044434241"
    );
}

#[test]
fn golden_payload_prefix_is_eight_plus_four_bytes() {
    let prefix = PayloadPrefix::new(speed_stream::SchemaHash(0x81e9_4ef2_f08c_383e), 0x0000_04d2);
    let bytes = prefix.encode();
    assert_eq!(
        bytes,
        [
            0x3e, 0x38, 0x8c, 0xf0, 0xf2, 0x4e, 0xe9, 0x81, 0xd2, 0x04, 0x00, 0x00
        ]
    );
}

#[test]
fn golden_schema_hash_and_frames_match_fixtures() {
    let (batch, schema, profile) = fixture_batch();
    let schema_frame = speedteam_protocol::encode_schema_frame(
        schema.schema_message(),
        None,
        schema.schema_hash().0,
    )
    .unwrap();
    let data_frame = speedteam_protocol::encode_data_frame(
        &batch,
        &profile,
        schema.schema_hash().0,
        0,
        0,
    )
    .unwrap();

    let dir = fixture_dir();
    let expected_schema = std::fs::read(dir.join("golden_schema_frame.bin"))
        .expect("run `cargo run -p speed-stream --example gen_fixtures` first");
    let expected_data = std::fs::read(dir.join("golden_data_frame.bin")).expect("golden data");
    let meta: serde_json::Value =
        serde_json::from_slice(&std::fs::read(dir.join("golden.json")).expect("golden.json"))
            .unwrap();

    assert_eq!(schema_frame, expected_schema, "SCHEMA frame bytes drifted");
    assert_eq!(data_frame, expected_data, "DATA frame bytes drifted");
    assert_eq!(
        schema.schema_hash().to_hex(),
        meta["schemaHashHex"].as_str().unwrap()
    );

    // schema message 段 hash 不随 stats 变化：写入空 stats 后仍一致。
    let message = encode_schema_message(schema.schema()).unwrap();
    assert_eq!(
        speedteam_protocol::schema_hash(&message),
        schema.schema_hash()
    );

    // 解帧 → 解前缀 → 解压 → 解码列。
    let mut decoder = FrameDecoder::new();
    decoder.push(&expected_schema);
    decoder.push(&expected_data);
    let schema_raw = decoder.next_frame().unwrap().unwrap();
    assert_eq!(schema_raw.header.frame_type, FrameType::Schema.as_u16());
    assert_eq!(&schema_raw.header.encode().unwrap()[0..4], b"STRM");

    let data_raw = decoder.next_frame().unwrap().unwrap();
    assert_eq!(data_raw.header.frame_type, FrameType::Data.as_u16());
    assert_eq!(data_raw.header.row_count, 6);
    assert_eq!(data_raw.header.frame_index, 0, "frame_index starts at 0");
    // payload_len 含 12 B 前缀；CRC32 覆盖前缀 + 压缩体。
    assert_eq!(data_raw.header.payload_len as usize, data_raw.payload.len());
    assert!(data_raw.payload.len() > PAYLOAD_PREFIX_LEN);
    assert_eq!(
        speedteam_protocol::crc32(&data_raw.payload),
        data_raw.header.crc32
    );
    assert!(data_raw.verify_crc().is_ok());

    let (prefix, body) = decode_payload(&data_raw.payload).unwrap();
    assert_eq!(prefix.schema_hash, schema.schema_hash().0);
    assert_eq!(prefix.uncompressed_len as usize, body.len());

    let (_, schema_body) = decode_payload(&schema_raw.payload).unwrap();
    let parsed = decode_schema_body(&schema_body).unwrap();
    assert_eq!(parsed.schema_message, schema.schema_message());
    assert!(parsed.stats.is_none(), "golden uses stats_len = 0");
}

#[test]
fn golden_stats_len_zero_still_parses() {
    let (_, schema, _) = fixture_batch();
    let schema_frame = speedteam_protocol::encode_schema_frame(
        schema.schema_message(),
        None,
        schema.schema_hash().0,
    )
    .unwrap();
    let body = &schema_frame[FRAME_HEADER_LEN..];
    let (_, plain) = decode_payload(body).unwrap();
    let parsed = decode_schema_body(&plain).unwrap();
    assert_eq!(parsed.schema_message, schema.schema_message());
    assert!(parsed.stats.is_none());
}

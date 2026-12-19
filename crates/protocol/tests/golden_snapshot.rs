//! Golden 快照：schema message 的 hash、stats JSON、SCHEMA 载荷布局。
//!
//! 快照与 arrow-rs 版本绑定（ADR 要求 >= 60.0.0）。升级 arrow 时必须重新评审并更新快照。

use std::sync::Arc;

use arrow::datatypes::{DataType, Field, Metadata, Schema, SchemaRef, TimeUnit};
use speedteam_protocol::codec::{CodecDecision, ColumnStats};
use speedteam_protocol::{
    build_codec_schema, encode_schema_body, encode_schema_message, schema_hash, CodecId,
    ColumnStatRow, RuleId, SchemaStats, CODEC_METADATA_KEY, CODEC_PROFILE_VERSION_METADATA_KEY,
    SCHEMA_VERSION_METADATA_KEY,
};

/// 固定 schema：plain / dictionary / delta 各一列。
fn golden_schema() -> SchemaRef {
    Arc::new(Schema::new_with_metadata(
        vec![
            Field::new("id", DataType::Int64, false)
                .with_metadata(Metadata::new().with(CODEC_METADATA_KEY, "plain")),
            Field::new("name", DataType::Utf8, true)
                .with_metadata(Metadata::new().with(CODEC_METADATA_KEY, "dictionary")),
            Field::new("ts", DataType::Timestamp(TimeUnit::Millisecond, None), true)
                .with_metadata(Metadata::new().with(CODEC_METADATA_KEY, "delta")),
        ],
        Metadata::new()
            .with(SCHEMA_VERSION_METADATA_KEY, "1")
            .with(CODEC_PROFILE_VERSION_METADATA_KEY, "2"),
    ))
}

fn golden_profile(schema: &SchemaRef) -> speedteam_protocol::CodecProfile {
    speedteam_protocol::CodecProfile::new(
        schema
            .fields()
            .iter()
            .enumerate()
            .map(|(index, _)| CodecDecision {
                codec: match index {
                    0 => CodecId::Plain,
                    1 => CodecId::Dictionary,
                    _ => CodecId::Delta,
                },
                rule: RuleId::R4,
                stats: ColumnStats::ZERO,
            })
            .collect(),
    )
}

#[test]
fn schema_message_hash_snapshot() {
    let message = encode_schema_message(&golden_schema()).unwrap();
    // 快照值：schema message 字节的 SHA-256 前 8 字节（u64 LE），arrow-rs 60.2.0 固定。
    assert_eq!(schema_hash(&message).to_hex(), "02df8508743002e8");
}

#[test]
fn schema_message_bytes_are_stable() {
    let first = encode_schema_message(&golden_schema()).unwrap();
    let second = encode_schema_message(&golden_schema()).unwrap();
    assert_eq!(first, second);
    assert_eq!(&first[0..4], &[0xFF, 0xFF, 0xFF, 0xFF]);
}

#[test]
fn stats_json_snapshot() {
    let stats = SchemaStats::new(vec![
        ColumnStatRow {
            column_index: 0,
            ndv_ratio: 1.0,
            monotonic_ratio: 1.0,
            run_ratio: 0.0,
            rule: RuleId::R3,
            sample_rows: 2000,
        },
        ColumnStatRow {
            column_index: 1,
            ndv_ratio: 0.0625,
            monotonic_ratio: 0.0,
            run_ratio: 0.1,
            rule: RuleId::R2,
            sample_rows: 2000,
        },
    ]);
    assert_eq!(
        String::from_utf8(speedteam_protocol::encode_stats_json(&stats).unwrap()).unwrap(),
        r#"{"stats_version":1,"columns":[{"column_index":0,"ndv_ratio":1.0,"monotonic_ratio":1.0,"run_ratio":0.0,"rule":"r3","sample_rows":2000},{"column_index":1,"ndv_ratio":0.0625,"monotonic_ratio":0.0,"run_ratio":0.1,"rule":"r2","sample_rows":2000}]}"#
    );
}

#[test]
fn schema_body_layout_snapshot() {
    let base = golden_schema();
    let profile = golden_profile(&base);
    let mut logic_fields = Vec::new();
    for field in base.fields() {
        logic_fields.push(
            Field::new(field.name(), field.data_type().clone(), field.is_nullable())
                .with_metadata(field.metadata().clone()),
        );
    }
    let logical: SchemaRef = Arc::new(Schema::new_with_metadata(
        logic_fields,
        base.metadata().clone(),
    ));
    let physical = build_codec_schema(&logical, 1, &profile).unwrap();
    let message = encode_schema_message(&physical).unwrap();

    let stats = SchemaStats::new(vec![ColumnStatRow {
        column_index: 0,
        ndv_ratio: 1.0,
        monotonic_ratio: 1.0,
        run_ratio: 0.0,
        rule: RuleId::R3,
        sample_rows: 2000,
    }]);
    let stats_bytes = speedteam_protocol::encode_stats_json(&stats).unwrap();
    let body = encode_schema_body(&message, Some(&stats)).unwrap();

    let declared_schema_len = u32::from_le_bytes(body[0..4].try_into().unwrap()) as usize;
    assert_eq!(declared_schema_len, message.len());
    assert_eq!(&body[4..4 + declared_schema_len], message.as_slice());
    let stats_len = u32::from_le_bytes(
        body[4 + declared_schema_len..8 + declared_schema_len]
            .try_into()
            .unwrap(),
    ) as usize;
    assert_eq!(stats_len, stats_bytes.len());
    assert_eq!(
        &body[8 + declared_schema_len..],
        stats_bytes.as_slice(),
        "stats 段必须紧跟 schema message，且不参与 hash"
    );
    assert_eq!(
        declared_schema_len + stats_len + 8,
        body.len(),
        "载荷布局必须严格为 [4B len][message][4B stats_len][stats]"
    );
}

//! 端到端示例：写 schema + data + end → 按线格式增量解帧 → 解码回 RecordBatch。
//!
//! 运行：`cargo run -p speed-stream --example e2e_roundtrip`

use std::sync::Arc;

use arrow::array::{ArrayRef, Int32Array, StringArray};
use arrow::datatypes::{DataType, Field, Schema};
use arrow::record_batch::RecordBatch;
use speed_stream::{SchemaHandle, StreamConfig, StreamWriter};
use speedteam_protocol::{
    build_codec_schema, decode_data_payload, decode_payload, plan_profile, EndReason, FrameDecoder,
    FrameType, ProfileConfig,
};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let logical = Arc::new(Schema::new(vec![
        Field::new("id", DataType::Int32, false),
        Field::new("region", DataType::Utf8, true),
    ]));
    let batch = RecordBatch::try_new(
        logical.clone(),
        vec![
            Arc::new(Int32Array::from_iter_values(0..1_200)) as ArrayRef,
            Arc::new(StringArray::from_iter_values((0..1_200).map(|i| {
                if i % 2 == 0 {
                    "cn-east"
                } else {
                    "us-west"
                }
            }))) as ArrayRef,
        ],
    )?;
    let profile = plan_profile(&batch, &ProfileConfig::default());
    let physical = build_codec_schema(&logical, 1, &profile)?;
    let schema = SchemaHandle::from_schema(physical)?;

    let mut writer =
        StreamWriter::new(Vec::new(), schema, StreamConfig::default(), profile).await?;
    writer.write_schema().await?;
    let first = writer.write_batch(&batch.slice(0, 1_000)).await?;
    let second = writer.write_batch(&batch.slice(1_000, 200)).await?;
    writer.finish().await?;
    let bytes = writer.into_inner();

    let mut decoder = FrameDecoder::new();
    decoder.push(&bytes);
    let mut schema_message: Vec<u8> = Vec::new();
    let mut data_batches: Vec<RecordBatch> = Vec::new();
    let mut end = None;

    while let Some(raw) = decoder.next_frame()? {
        raw.verify_crc()?;
        match FrameType::from_u16(raw.header.frame_type) {
            Some(FrameType::Schema) => {
                let (_, body) = decode_payload(&raw.payload)?;
                let schema_body = speedteam_protocol::decode_schema_body(&body)?;
                schema_message = schema_body.schema_message;
            }
            Some(FrameType::Data) => {
                let (_, body) = decode_payload(&raw.payload)?;
                let decoded_schema = speedteam_protocol::decode_schema_message(&schema_message)?;
                data_batches.push(decode_data_payload(
                    &body,
                    &schema_message,
                    &decoded_schema,
                )?);
            }
            Some(FrameType::End) => {
                let (_, body) = decode_payload(&raw.payload)?;
                end = Some(serde_json::from_slice::<speedteam_protocol::EndBody>(
                    &body,
                )?);
            }
            _ => {}
        }
    }

    let rows: usize = data_batches.iter().map(RecordBatch::num_rows).sum();
    let end = end.ok_or("missing END frame")?;
    assert_eq!(rows, 1_200);
    assert_eq!(end.rows_total, 1_200);
    assert_eq!(end.reason, EndReason::Complete);
    assert_eq!(first.row_offset, 0);
    assert_eq!(second.row_offset, 1_000);

    println!(
        "e2e ok: wire_bytes={} frames={} rows={} schema_hash={:016x} end_reason={:?}",
        bytes.len(),
        end.frames_sent,
        rows,
        writer_hash(&schema_message),
        end.reason
    );
    Ok(())
}

fn writer_hash(schema_message: &[u8]) -> u64 {
    speedteam_protocol::schema_hash(schema_message).0
}

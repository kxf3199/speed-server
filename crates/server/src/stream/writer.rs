//! 帧写出器：统一维护 `frame_index`、`frames_sent` 与 END/ERROR 编码。

use arrow::record_batch::RecordBatch;
use axum::body::Bytes;
use speedteam_protocol::{
    encode_data_frame, encode_end_frame, encode_error_frame, encode_heartbeat_frame, CodecProfile,
    EndBody, EndReason, ErrorBody, ProtocolError,
};

/// 单个连接内的帧序号与计数。
#[derive(Debug)]
pub struct FrameWriter {
    schema_hash: u64,
    frame_index: u64,
    frames_sent: u64,
    rows_sent: u64,
}

impl FrameWriter {
    pub fn new(schema_hash: u64) -> Self {
        Self {
            schema_hash,
            frame_index: 0,
            frames_sent: 0,
            rows_sent: 0,
        }
    }

    pub fn schema_hash(&self) -> u64 {
        self.schema_hash
    }

    pub fn frame_index(&self) -> u64 {
        self.frame_index
    }

    pub fn frames_sent(&self) -> u64 {
        self.frames_sent
    }

    pub fn rows_sent(&self) -> u64 {
        self.rows_sent
    }

    /// DATA 帧：`frame_index` 从 0 连续递增，`row_offset` 为绝对行号。
    pub fn data(
        &mut self,
        batch: &RecordBatch,
        profile: &CodecProfile,
        row_offset: u64,
    ) -> Result<Bytes, ProtocolError> {
        let bytes = encode_data_frame(
            batch,
            profile,
            self.schema_hash,
            self.frame_index,
            row_offset,
        )?;
        self.frame_index += 1;
        self.frames_sent += 1;
        self.rows_sent += batch.num_rows() as u64;
        Ok(Bytes::from(bytes))
    }

    pub fn heartbeat(&self) -> Bytes {
        Bytes::from(encode_heartbeat_frame())
    }

    pub fn error(&self, body: &ErrorBody) -> Result<Bytes, ProtocolError> {
        Ok(Bytes::from(encode_error_frame(body, self.schema_hash)?))
    }

    pub fn end(&self, rows_total: u64, reason: EndReason) -> Result<Bytes, ProtocolError> {
        let body = EndBody::new(rows_total, self.frames_sent, reason);
        Ok(Bytes::from(encode_end_frame(&body, self.schema_hash)?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use arrow::array::{ArrayRef, Int32Array};
    use arrow::datatypes::{DataType, Field, Schema};
    use speedteam_protocol::{plan_profile, ProfileConfig};
    use std::sync::Arc;

    fn batch(rows: i32) -> (RecordBatch, CodecProfile) {
        let schema = Arc::new(Schema::new(vec![Field::new("n", DataType::Int32, true)]));
        let array: ArrayRef = Arc::new(Int32Array::from_iter_values(0..rows));
        let batch = RecordBatch::try_new(schema, vec![array]).unwrap();
        let profile = plan_profile(&batch, &ProfileConfig::default());
        (batch, profile)
    }

    #[test]
    fn data_frames_increment_index_and_counts() {
        let (batch, profile) = batch(10);
        let mut writer = FrameWriter::new(7);
        let first = writer.data(&batch, &profile, 0).unwrap();
        let second = writer.data(&batch, &profile, 10).unwrap();
        assert_eq!(writer.frame_index(), 2);
        assert_eq!(writer.frames_sent(), 2);
        assert_eq!(writer.rows_sent(), 20);
        assert_eq!(&first[0..4], b"STRM");
        assert_eq!(&first[6..8], &[2, 0]);
        assert_eq!(&second[6..8], &[2, 0]);
    }

    #[test]
    fn end_carries_frames_sent_and_reason() {
        let writer = FrameWriter::new(0);
        let end = writer.end(5_000, EndReason::Complete).unwrap();
        assert_eq!(&end[6..8], &[5, 0]);
    }
}

//! 流写入端（契约 §2.5，staging）。
//!
//! 写出 `SCHEMA` → 若干 `DATA` → `END`，可选 `HEARTBEAT`。
//! 帧编码完全复用 `speedteam-protocol`，本类型只维护 `frame_index` / 计数与写出顺序。
//!
//! 背压：按 ADR §2.3 依赖 `AsyncWrite` 的写阻塞（TCP/HTTP 流控），
//! SDK 内部不再缓存整帧队列；`StreamConfig::queue_depth` 仅为上层生产者预留。

use std::sync::Arc;
use std::time::{Duration, Instant};

use arrow::record_batch::RecordBatch;
use speedteam_protocol::{
    encode_data_frame_at_level, encode_end_frame, encode_heartbeat_frame, encode_schema_frame,
    zstd_level_for_frame, EndBody, EndReason, ProtocolError, CODEC_PROFILE_VERSION, ZSTD_LEVEL,
    ZSTD_LEVEL_BULK,
};
use tokio::io::{AsyncWrite, AsyncWriteExt};

use crate::codec::{CodecProfile, FrameConfig};
use crate::error::{ErrorCode, ErrorContext, SdkError};
use crate::observer::{FrameMeta, FrameObserver};
use crate::schema::SchemaHandle;

/// 写入端配置。
#[derive(Debug, Clone)]
pub struct StreamConfig {
    pub frame: FrameConfig,
    pub profile: CodecProfile,
    /// profile v3：6（bootstrap）或 19（steady）；其它值直接拒绝。
    pub zstd_level: i32,
    /// 上层生产者队列默认深度；SDK 内部不缓存帧。
    pub queue_depth: usize,
    pub heartbeat_interval: Duration,
}

impl Default for StreamConfig {
    fn default() -> Self {
        Self {
            frame: FrameConfig::default(),
            profile: CodecProfile::v2(),
            zstd_level: ZSTD_LEVEL,
            queue_depth: 4,
            heartbeat_interval: Duration::from_secs(10),
        }
    }
}

/// 流写入器。
pub struct StreamWriter<W: AsyncWrite + Unpin> {
    inner: W,
    schema: SchemaHandle,
    profile: speedteam_protocol::CodecProfile,
    config: StreamConfig,
    frame_index: u64,
    frames_sent: u64,
    rows_sent: u64,
    last_data_at: Instant,
    schema_sent: bool,
    finished: bool,
    observer: Option<Arc<dyn FrameObserver>>,
}

impl<W: AsyncWrite + Unpin> StreamWriter<W> {
    /// `profile` 必须是调用方基于样本 batch 规划的同一个 profile。
    pub async fn new(
        inner: W,
        schema: SchemaHandle,
        config: StreamConfig,
        profile: speedteam_protocol::CodecProfile,
    ) -> Result<Self, SdkError> {
        if config.profile.version != CODEC_PROFILE_VERSION {
            return Err(SdkError::new(
                ErrorCode::SchemaVersionUnsupported,
                format!(
                    "codec_profile_version {} is not supported",
                    config.profile.version
                ),
            ));
        }
        // profile v3：L6/L19 分级，写端只接受这两个档位。
        if config.zstd_level != ZSTD_LEVEL && config.zstd_level != ZSTD_LEVEL_BULK {
            return Err(SdkError::new(
                ErrorCode::SchemaVersionUnsupported,
                format!("zstd_level must be {ZSTD_LEVEL} or {ZSTD_LEVEL_BULK} by codec_profile v3"),
            ));
        }
        if profile.version != CODEC_PROFILE_VERSION {
            return Err(SdkError::new(
                ErrorCode::SchemaVersionUnsupported,
                "profile version mismatch",
            ));
        }
        if profile.decisions.len() != schema.columns().len() {
            return Err(SdkError::new(
                ErrorCode::SchemaInvalidColumn,
                format!(
                    "profile has {} decisions for {} columns",
                    profile.decisions.len(),
                    schema.columns().len()
                ),
            ));
        }
        Ok(Self {
            inner,
            schema,
            profile,
            config,
            frame_index: 0,
            frames_sent: 0,
            rows_sent: 0,
            last_data_at: Instant::now(),
            schema_sent: false,
            finished: false,
            observer: None,
        })
    }

    pub fn set_observer(&mut self, observer: Arc<dyn FrameObserver>) {
        self.observer = Some(observer);
    }

    pub fn schema(&self) -> &SchemaHandle {
        &self.schema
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

    /// 取出底层 writer（示例与单测用；HTTP 场景直接按引用写即可）。
    pub fn into_inner(self) -> W {
        self.inner
    }

    /// 流首单独写一次 SCHEMA 帧（stats 缺省，`stats_len = 0`）。
    pub async fn write_schema(&mut self) -> Result<(), SdkError> {
        self.ensure_open()?;
        if self.schema_sent {
            return Err(SdkError::new(
                ErrorCode::FrameOrderViolation,
                "SCHEMA frame already written",
            ));
        }
        let frame = encode_schema_frame(
            self.schema.schema_message(),
            None,
            self.schema.schema_hash().0,
        )
        .map_err(map_protocol)?;
        self.write_all(&frame).await?;
        self.schema_sent = true;
        Ok(())
    }

    /// 写入一帧 DATA；`frame_index` 从 0 连续递增，`row_offset` 由调用方指定。
    pub async fn write_batch(&mut self, batch: &RecordBatch) -> Result<FrameMeta, SdkError> {
        self.ensure_open()?;
        if !self.schema_sent {
            return Err(SdkError::new(
                ErrorCode::FrameOrderViolation,
                "write_schema() must be called before write_batch()",
            ));
        }
        if self.finished {
            return Err(SdkError::new(
                ErrorCode::FrameOrderViolation,
                "stream already finished",
            ));
        }
        let row_count = u32::try_from(batch.num_rows())
            .map_err(|_| SdkError::new(ErrorCode::FrameRowCountInvalid, "row_count exceeds u32"))?;
        // 末帧可不满 min_rows；上界必须遵守。
        if row_count == 0 || row_count > self.config.frame.max_rows {
            return Err(SdkError::new(
                ErrorCode::FrameRowCountInvalid,
                format!(
                    "row_count {row_count} outside [1, {}]",
                    self.config.frame.max_rows
                ),
            ));
        }

        let started = Instant::now();
        // profile v3 分级：前 3 帧 L6，其后 L19（写端自行决定，与 /stream 一致）。
        let frame = encode_data_frame_at_level(
            batch,
            &self.profile,
            self.schema.schema_hash().0,
            self.frame_index,
            self.rows_sent,
            zstd_level_for_frame(self.frame_index),
        )
        .map_err(map_protocol)?;
        let encode_ms = started.elapsed().as_secs_f64() * 1_000.0;
        let compressed_bytes = (frame.len() - crate::FRAME_HEADER_LEN) as u32;
        let uncompressed_bytes =
            u32::from_le_bytes([frame[36 + 8], frame[36 + 9], frame[36 + 10], frame[36 + 11]]);

        let meta = FrameMeta {
            frame_index: self.frame_index,
            row_count,
            row_offset: self.rows_sent,
            compressed_bytes,
            uncompressed_bytes,
            encode_ms,
            queue_wait_ms: 0.0,
        };

        self.write_all(&frame).await?;
        self.frame_index += 1;
        self.frames_sent += 1;
        self.rows_sent += u64::from(row_count);
        self.last_data_at = Instant::now();
        if let Some(observer) = &self.observer {
            observer.on_frame(&meta);
        }
        Ok(meta)
    }

    /// 空闲超时后发送心跳（best-effort，无载荷）。
    pub async fn heartbeat(&mut self) -> Result<(), SdkError> {
        self.ensure_open()?;
        let frame = encode_heartbeat_frame();
        self.write_all(&frame).await?;
        if let Some(observer) = &self.observer {
            observer.on_heartbeat(Instant::now());
        }
        Ok(())
    }

    /// 距上次 DATA 超过心跳周期时发心跳，否则跳过。
    pub async fn heartbeat_if_idle(&mut self) -> Result<bool, SdkError> {
        if self.last_data_at.elapsed() >= self.config.heartbeat_interval {
            self.heartbeat().await?;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    /// 结束流：写 END(complete) 并 flush。
    pub async fn finish(&mut self) -> Result<(), SdkError> {
        self.finish_with(EndReason::Complete).await
    }

    pub async fn finish_with(&mut self, reason: EndReason) -> Result<(), SdkError> {
        self.ensure_open()?;
        let body = EndBody::new(self.rows_sent, self.frames_sent, reason);
        let frame = encode_end_frame(&body, self.schema.schema_hash().0).map_err(map_protocol)?;
        self.write_all(&frame).await?;
        self.finished = true;
        Ok(())
    }

    fn ensure_open(&self) -> Result<(), SdkError> {
        if self.finished {
            return Err(SdkError::new(
                ErrorCode::FrameOrderViolation,
                "stream already finished",
            ));
        }
        Ok(())
    }

    async fn write_all(&mut self, bytes: &[u8]) -> Result<(), SdkError> {
        self.inner
            .write_all(bytes)
            .await
            .map_err(|error| SdkError::new(ErrorCode::NetStreamClosed, error.to_string()))?;
        self.inner
            .flush()
            .await
            .map_err(|error| SdkError::new(ErrorCode::NetStreamClosed, error.to_string()))
    }
}

fn map_protocol(error: ProtocolError) -> SdkError {
    SdkError::from_protocol(error, ErrorContext::default())
}

#[cfg(test)]
mod tests {
    use arrow::array::{ArrayRef, Int32Array, StringArray};
    use arrow::datatypes::{DataType, Field, Schema};
    use speedteam_protocol::{
        build_codec_schema, decode_payload, plan_profile, FrameDecoder, FrameType, ProfileConfig,
    };
    use std::sync::Arc;

    use super::*;

    fn fixture() -> (SchemaHandle, speedteam_protocol::CodecProfile, RecordBatch) {
        let logical = Arc::new(Schema::new(vec![
            Field::new("id", DataType::Int32, false),
            Field::new("region", DataType::Utf8, true),
        ]));
        let batch = RecordBatch::try_new(
            logical.clone(),
            vec![
                Arc::new(Int32Array::from_iter_values(0..6)) as ArrayRef,
                Arc::new(StringArray::from_iter_values([
                    "cn-east", "cn-east", "us-west", "us-west", "cn-east", "us-west",
                ])) as ArrayRef,
            ],
        )
        .unwrap();
        let profile = plan_profile(&batch, &ProfileConfig::default());
        let physical = build_codec_schema(&logical, 1, &profile).unwrap();
        (SchemaHandle::from_schema(physical).unwrap(), profile, batch)
    }

    #[tokio::test]
    async fn writes_schema_data_and_end_frames() {
        let (schema, profile, batch) = fixture();
        let mut writer = StreamWriter::new(Vec::new(), schema, StreamConfig::default(), profile)
            .await
            .unwrap();
        writer.write_schema().await.unwrap();
        let meta = writer.write_batch(&batch).await.unwrap();
        assert_eq!(meta.frame_index, 0);
        assert_eq!(meta.row_count, 6);
        writer.finish().await.unwrap();

        let bytes = writer.inner;
        let mut decoder = FrameDecoder::new();
        decoder.push(&bytes);
        let schema_frame = decoder.next_frame().unwrap().unwrap();
        assert_eq!(schema_frame.header.frame_type, FrameType::Schema.as_u16());
        assert_eq!(schema_frame.header.frame_index, 0);
        schema_frame.verify_crc().unwrap();

        let data_frame = decoder.next_frame().unwrap().unwrap();
        assert_eq!(data_frame.header.frame_type, FrameType::Data.as_u16());
        assert_eq!(data_frame.header.frame_index, 0);
        assert_eq!(data_frame.header.row_offset, 0);
        assert_eq!(data_frame.header.row_count, 6);
        let (prefix, body) = decode_payload(&data_frame.payload).unwrap();
        assert_eq!(prefix.schema_hash, writer.schema.schema_hash().0);
        assert_eq!(prefix.uncompressed_len as usize, body.len());

        let end_frame = decoder.next_frame().unwrap().unwrap();
        assert_eq!(end_frame.header.frame_type, FrameType::End.as_u16());
        assert!(decoder.next_frame().unwrap().is_none());
    }

    #[tokio::test]
    async fn second_batch_continues_index_and_offset() {
        let (schema, profile, batch) = fixture();
        let mut writer = StreamWriter::new(Vec::new(), schema, StreamConfig::default(), profile)
            .await
            .unwrap();
        writer.write_schema().await.unwrap();
        writer.write_batch(&batch).await.unwrap();
        let meta = writer.write_batch(&batch).await.unwrap();
        assert_eq!(meta.frame_index, 1);
        assert_eq!(meta.row_offset, 6);
        assert_eq!(writer.rows_sent(), 12);
    }

    #[tokio::test]
    async fn rejects_batch_before_schema_and_empty_batch() {
        let (schema, profile, batch) = fixture();
        let mut writer = StreamWriter::new(Vec::new(), schema, StreamConfig::default(), profile)
            .await
            .unwrap();
        assert_eq!(
            writer.write_batch(&batch).await.unwrap_err().code,
            ErrorCode::FrameOrderViolation
        );
        writer.write_schema().await.unwrap();
        let empty = batch.slice(0, 0);
        assert_eq!(
            writer.write_batch(&empty).await.unwrap_err().code,
            ErrorCode::FrameRowCountInvalid
        );
    }

    #[tokio::test]
    async fn rejects_non_fixed_zstd_level() {
        let (schema, profile, _) = fixture();
        let mut config = StreamConfig::default();
        config.zstd_level = 9;
        let result = StreamWriter::new(Vec::new(), schema, config, profile).await;
        let Err(error) = result else {
            panic!("expected zstd_level to be rejected");
        };
        assert_eq!(error.code, ErrorCode::SchemaVersionUnsupported);
    }
}

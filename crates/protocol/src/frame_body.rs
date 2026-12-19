//! 帧体编解码：SCHEMA / DATA / ERROR / END / HEARTBEAT（ADR-0001 v1.3.1 §3.1–§3.4）。
//!
//! 除 HEARTBEAT 外统一 `[12 B 前缀][zstd 正文]`，crc32 覆盖前缀 + 压缩正文。
//! DATA 明文为 `[DictionaryBatch...][RecordBatch]`，自包含、不含 Schema message。

use arrow::array::RecordBatch;
use arrow::datatypes::SchemaRef;

use crate::codec::CodecProfile;
use crate::error::{EndBody, ErrorBody};
use crate::frame::{FrameHeader, FrameType, ProtocolError, RawFrame, MAX_PAYLOAD_UNCOMPRESSED};
use crate::payload::{decode_payload, encode_payload_at_level, PayloadPrefix, ZSTD_LEVEL};
use crate::schema::{decode_schema_body, encode_schema_body, encode_schema_message, SchemaBody};
use crate::stats::SchemaStats;

/// 解码后的帧体。
#[derive(Debug)]
pub enum DecodedFrameBody {
    Schema(SchemaBody),
    Data(RecordBatch),
    Heartbeat,
    Error(ErrorBody),
    End(EndBody),
}

/// 组装「帧头 + 前缀 + 压缩正文」。
fn seal(
    schema_hash: u64,
    body: &[u8],
    level: i32,
    header: impl FnOnce(u32, u32) -> FrameHeader,
) -> Result<Vec<u8>, ProtocolError> {
    if body.len() > MAX_PAYLOAD_UNCOMPRESSED as usize {
        return Err(ProtocolError::UncompressedTooLarge(
            u32::try_from(body.len()).unwrap_or(u32::MAX),
        ));
    }
    let prefix = PayloadPrefix::new(schema_hash, body.len() as u32);
    let encoded = encode_payload_at_level(prefix, body, level)?;
    let header = header(encoded.len() as u32, encoded.crc32);
    let mut frame = header.encode()?.to_vec();
    frame.extend_from_slice(&encoded.payload);
    Ok(frame)
}

/// SCHEMA 帧：`[4B len][schema message][4B stats_len][stats]`。
pub fn encode_schema_frame(
    schema_message: &[u8],
    stats: Option<&SchemaStats>,
    schema_hash: u64,
) -> Result<Vec<u8>, ProtocolError> {
    let body = encode_schema_body(schema_message, stats)?;
    seal(schema_hash, &body, ZSTD_LEVEL, FrameHeader::schema)
}

/// DATA 帧：自包含字典 + RecordBatch。
pub fn encode_data_frame(
    batch: &RecordBatch,
    profile: &CodecProfile,
    schema_hash: u64,
    frame_index: u64,
    row_offset: u64,
) -> Result<Vec<u8>, ProtocolError> {
    encode_data_frame_at_level(
        batch,
        profile,
        schema_hash,
        frame_index,
        row_offset,
        ZSTD_LEVEL,
    )
}

/// 指定 Zstd 级别的 DATA 帧（`/stream` 第 4 帧起走 bulk 级别）。
pub fn encode_data_frame_at_level(
    batch: &RecordBatch,
    profile: &CodecProfile,
    schema_hash: u64,
    frame_index: u64,
    row_offset: u64,
    level: i32,
) -> Result<Vec<u8>, ProtocolError> {
    let row_count = u32::try_from(batch.num_rows())
        .map_err(|_| ProtocolError::InvalidDataRowCount(u32::MAX))?;
    if row_count == 0 {
        return Err(ProtocolError::InvalidDataRowCount(0));
    }
    let body = crate::codec::encode_data_payload(batch, profile)?;
    seal(schema_hash, &body, level, |payload_len, crc32| {
        FrameHeader::data(frame_index, row_offset, row_count, payload_len, crc32)
    })
}

/// ERROR 帧：`ErrorBody` JSON。
pub fn encode_error_frame(body: &ErrorBody, schema_hash: u64) -> Result<Vec<u8>, ProtocolError> {
    let bytes = serde_json::to_vec(body)?;
    seal(schema_hash, &bytes, ZSTD_LEVEL, FrameHeader::error)
}

/// END 帧：`EndBody` JSON。
pub fn encode_end_frame(body: &EndBody, schema_hash: u64) -> Result<Vec<u8>, ProtocolError> {
    let bytes = serde_json::to_vec(body)?;
    seal(schema_hash, &bytes, ZSTD_LEVEL, FrameHeader::end)
}

/// HEARTBEAT：36 B 纯帧头，其余字段全 0。
pub fn encode_heartbeat_frame() -> Vec<u8> {
    FrameHeader::heartbeat()
        .encode()
        .expect("heartbeat header is always valid")
        .to_vec()
}

/// 统一入口：按帧类型编码，内部复用各专用函数。
pub fn encode_frame_body(
    input: FrameBodyInput<'_>,
    schema_hash: u64,
) -> Result<Vec<u8>, ProtocolError> {
    match input {
        FrameBodyInput::Schema {
            schema_message,
            stats,
        } => encode_schema_frame(schema_message, stats, schema_hash),
        FrameBodyInput::Data {
            batch,
            profile,
            frame_index,
            row_offset,
        } => encode_data_frame(batch, profile, schema_hash, frame_index, row_offset),
        FrameBodyInput::Error(body) => encode_error_frame(body, schema_hash),
        FrameBodyInput::End(body) => encode_end_frame(body, schema_hash),
        FrameBodyInput::Heartbeat => Ok(encode_heartbeat_frame()),
    }
}

/// `encode_frame_body` 的输入。
#[derive(Debug, Clone, Copy)]
pub enum FrameBodyInput<'a> {
    Schema {
        schema_message: &'a [u8],
        stats: Option<&'a SchemaStats>,
    },
    Data {
        batch: &'a RecordBatch,
        profile: &'a CodecProfile,
        frame_index: u64,
        row_offset: u64,
    },
    Error(&'a ErrorBody),
    End(&'a EndBody),
    Heartbeat,
}

/// 解码已知类型的帧体；未知类型应由调用方按 `FrameClass::Unknown` 跳过。
pub fn decode_frame_body(
    frame: &RawFrame,
    schema: &SchemaRef,
) -> Result<DecodedFrameBody, ProtocolError> {
    decode_frame_body_with_schema_message(frame, schema, None)
}

/// 同上，可传入缓存的 schema message，避免重复编码。
pub fn decode_frame_body_with_schema_message(
    frame: &RawFrame,
    schema: &SchemaRef,
    schema_message: Option<&[u8]>,
) -> Result<DecodedFrameBody, ProtocolError> {
    let frame_type = frame
        .header
        .known_type()
        .ok_or(ProtocolError::InvalidFrameType(frame.header.frame_type))?;

    if frame_type == FrameType::Heartbeat {
        if !frame.payload.is_empty() {
            return Err(ProtocolError::UnexpectedPayload(frame.header.payload_len));
        }
        if frame.header.crc32 != 0 {
            return Err(ProtocolError::UnusedFieldNonZero("crc32"));
        }
        return Ok(DecodedFrameBody::Heartbeat);
    }

    frame.verify_crc()?;
    let (_prefix, body) = decode_payload(&frame.payload)?;

    match frame_type {
        FrameType::Schema => Ok(DecodedFrameBody::Schema(decode_schema_body(&body)?)),
        FrameType::Data => {
            let owned;
            let message = match schema_message {
                Some(message) => message,
                None => {
                    owned = encode_schema_message(schema)?;
                    owned.as_slice()
                }
            };
            let batch = crate::codec::decode_data_payload(&body, message, schema)?;
            Ok(DecodedFrameBody::Data(batch))
        }
        FrameType::Error => Ok(DecodedFrameBody::Error(serde_json::from_slice(&body)?)),
        FrameType::End => Ok(DecodedFrameBody::End(serde_json::from_slice(&body)?)),
        FrameType::Heartbeat => unreachable!("heartbeat handled above"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::{plan_profile, ProfileConfig};
    use crate::error::EndReason;
    use crate::frame::{FrameDecoder, MAX_PAYLOAD_COMPRESSED};
    use crate::schema::schema_hash;
    use arrow::array::{ArrayRef, Int32Array, StringArray};
    use arrow::datatypes::{DataType, Field, Schema};
    use std::sync::Arc;

    fn logical_batch() -> (RecordBatch, SchemaRef) {
        let schema = Arc::new(Schema::new(vec![
            Field::new("category", DataType::Utf8, true),
            Field::new("counter", DataType::Int32, true),
        ]));
        let category: ArrayRef = Arc::new(StringArray::from(vec![
            Some("alpha"),
            Some("beta"),
            Some("alpha"),
        ]));
        let counter: ArrayRef = Arc::new(Int32Array::from(vec![Some(10), Some(11), Some(12)]));
        let batch = RecordBatch::try_new(schema.clone(), vec![category, counter]).unwrap();
        (batch, schema)
    }

    fn decode_single(bytes: &[u8]) -> RawFrame {
        let mut decoder = FrameDecoder::new();
        decoder.push(bytes);
        decoder.next_frame().unwrap().expect("one frame")
    }

    #[test]
    fn heartbeat_is_exactly_36_zeroed_bytes() {
        let bytes = encode_heartbeat_frame();
        assert_eq!(bytes.len(), 36);
        assert_eq!(&bytes[0..4], b"STRM");
        assert_eq!(&bytes[6..8], &[3, 0]);
        assert!(bytes[8..].iter().all(|byte| *byte == 0));

        let frame = decode_single(&bytes);
        assert!(matches!(
            decode_frame_body(&frame, &logical_batch().1).unwrap(),
            DecodedFrameBody::Heartbeat
        ));
    }

    #[test]
    fn schema_frame_roundtrip_keeps_hash_and_stats() {
        let (_, logical) = logical_batch();
        let profile = plan_profile(&logical_batch().0, &ProfileConfig::default());
        let physical = crate::schema::build_codec_schema(&logical, 1, &profile).unwrap();
        let message = encode_schema_message(&physical).unwrap();
        let hash = schema_hash(&message);
        let stats = SchemaStats::from_profile(&profile);

        let bytes = encode_schema_frame(&message, Some(&stats), hash.0).unwrap();
        let frame = decode_single(&bytes);
        assert_eq!(frame.header.known_type(), Some(FrameType::Schema));
        assert_eq!(&frame.payload[0..8], &hash.0.to_le_bytes());
        assert_eq!(
            u32::from_le_bytes(frame.payload[8..12].try_into().unwrap()) as usize,
            encode_schema_body(&message, Some(&stats)).unwrap().len()
        );

        match decode_frame_body(&frame, &logical).unwrap() {
            DecodedFrameBody::Schema(body) => {
                assert_eq!(body.schema_message, message);
                assert_eq!(body.stats, Some(stats));
            }
            other => panic!("unexpected body: {other:?}"),
        }
    }

    #[test]
    fn error_and_end_frames_roundtrip() {
        let (_, schema) = logical_batch();
        let hash = 0x1122_3344_5566_7788u64;

        let error = ErrorBody::new(
            crate::ErrorCode::DatasetReadError,
            "parquet read failed",
            "sales",
        )
        .with_detail("row group 3");
        let frame = decode_single(&encode_error_frame(&error, hash).unwrap());
        assert_eq!(frame.header.known_type(), Some(FrameType::Error));
        assert!(matches!(
            decode_frame_body(&frame, &schema).unwrap(),
            DecodedFrameBody::Error(body) if body == error
        ));

        let end = EndBody::new(5_000, 3, EndReason::Complete);
        let frame = decode_single(&encode_end_frame(&end, hash).unwrap());
        assert_eq!(frame.header.known_type(), Some(FrameType::End));
        assert!(matches!(
            decode_frame_body(&frame, &schema).unwrap(),
            DecodedFrameBody::End(body) if body == end
        ));
    }

    #[test]
    fn data_frame_is_self_contained_and_roundtrips() {
        let (batch, logical) = logical_batch();
        let profile = plan_profile(&batch, &ProfileConfig::default());
        let physical = crate::schema::build_codec_schema(&logical, 1, &profile).unwrap();
        let message = encode_schema_message(&physical).unwrap();
        let hash = schema_hash(&message);

        let bytes = encode_data_frame(&batch, &profile, hash.0, 2, 4_000).unwrap();
        let frame = decode_single(&bytes);
        assert_eq!(frame.header.known_type(), Some(FrameType::Data));
        assert_eq!(frame.header.frame_index, 2);
        assert_eq!(frame.header.row_offset, 4_000);
        assert_eq!(frame.header.row_count, 3);
        assert!(frame.verify_crc().is_ok());

        // DATA 载荷不含 schema message：直接与缓存的 schema message 拼接即可解析。
        match decode_frame_body_with_schema_message(&frame, &physical, Some(&message)).unwrap() {
            DecodedFrameBody::Data(decoded) => {
                assert_eq!(decoded.num_rows(), 3);
                assert_eq!(decoded.num_columns(), 2);
            }
            other => panic!("unexpected body: {other:?}"),
        }
    }

    #[test]
    fn tampered_crc_is_rejected() {
        let (_, schema) = logical_batch();
        let bytes = encode_error_frame(
            &ErrorBody::new(crate::ErrorCode::InternalError, "boom", "sales"),
            0,
        )
        .unwrap();
        let mut frame = decode_single(&bytes);
        frame.payload[12] ^= 0xFF;
        assert!(matches!(
            decode_frame_body(&frame, &schema),
            Err(ProtocolError::CrcMismatch { .. })
        ));
    }

    #[test]
    fn oversized_bodies_are_rejected_before_compression() {
        let body = vec![0u8; MAX_PAYLOAD_UNCOMPRESSED as usize + 1];
        assert!(matches!(
            seal(0, &body, ZSTD_LEVEL, FrameHeader::schema),
            Err(ProtocolError::UncompressedTooLarge(_))
        ));
    }

    #[test]
    fn compressed_payload_over_limit_is_rejected() {
        // 不可压缩正文，压缩后超过 8 MiB（含 12 B 前缀）。
        let mut state = 0x1234_5678u32;
        let mut body = vec![0u8; MAX_PAYLOAD_UNCOMPRESSED as usize];
        for byte in &mut body {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            *byte = state as u8;
        }
        match seal(0, &body, ZSTD_LEVEL, FrameHeader::schema) {
            Err(ProtocolError::PayloadTooLarge(len)) => {
                assert!(len > MAX_PAYLOAD_COMPRESSED);
            }
            other => panic!("expected payload too large, got {other:?}"),
        }
    }

    #[test]
    fn unified_encode_frame_body_matches_specialized_entries() {
        let (batch, logical) = logical_batch();
        let profile = plan_profile(&batch, &ProfileConfig::default());
        let physical = crate::schema::build_codec_schema(&logical, 1, &profile).unwrap();
        let message = encode_schema_message(&physical).unwrap();
        let hash = schema_hash(&message);
        let stats = SchemaStats::from_profile(&profile);

        assert_eq!(
            encode_frame_body(FrameBodyInput::Heartbeat, 0).unwrap(),
            encode_heartbeat_frame()
        );
        assert_eq!(
            encode_frame_body(
                FrameBodyInput::Schema {
                    schema_message: &message,
                    stats: Some(&stats),
                },
                hash.0,
            )
            .unwrap(),
            encode_schema_frame(&message, Some(&stats), hash.0).unwrap()
        );
        assert_eq!(
            encode_frame_body(
                FrameBodyInput::Data {
                    batch: &batch,
                    profile: &profile,
                    frame_index: 0,
                    row_offset: 0,
                },
                hash.0,
            )
            .unwrap(),
            encode_data_frame(&batch, &profile, hash.0, 0, 0).unwrap()
        );

        let error = ErrorBody::new(crate::ErrorCode::InternalError, "boom", "sales");
        assert_eq!(
            encode_frame_body(FrameBodyInput::Error(&error), hash.0).unwrap(),
            encode_error_frame(&error, hash.0).unwrap()
        );
        let end = EndBody::new(10, 1, EndReason::Complete);
        assert_eq!(
            encode_frame_body(FrameBodyInput::End(&end), hash.0).unwrap(),
            encode_end_frame(&end, hash.0).unwrap()
        );
    }

    #[test]
    fn empty_data_frame_is_rejected() {
        let (batch, logical) = logical_batch();
        let profile = plan_profile(&batch, &ProfileConfig::default());
        let empty = batch.slice(0, 0);
        let err = encode_data_frame(&empty, &profile, 0, 0, 0).unwrap_err();
        assert_eq!(err, ProtocolError::InvalidDataRowCount(0));
        assert_eq!(logical.fields().len(), 2);
    }
}

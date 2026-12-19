//! 信封常量一致性（ADR-0001 v1.3.1 §4.2 / §6.2）。
//!
//! TS 侧对应 `web/packages/protocol-ts/test/generated.constants.test.ts`。

use speedteam_protocol::{
    CodecId, EndReason, ErrorChannel, ErrorCode, FrameType, CODEC_PROFILE_VERSION, PROTOCOL_VERSION,
};

#[test]
fn protocol_version_is_1() {
    assert_eq!(PROTOCOL_VERSION, 1);
    assert_eq!(CODEC_PROFILE_VERSION, 2);
}

#[test]
fn frame_types_match_contract() {
    assert_eq!(FrameType::Schema.as_u16(), 1);
    assert_eq!(FrameType::Data.as_u16(), 2);
    assert_eq!(FrameType::Heartbeat.as_u16(), 3);
    assert_eq!(FrameType::Error.as_u16(), 4);
    assert_eq!(FrameType::End.as_u16(), 5);
    for raw in 1..=5u16 {
        assert_eq!(FrameType::from_u16(raw).map(FrameType::as_u16), Some(raw));
    }
    assert_eq!(FrameType::from_u16(0), None);
    assert_eq!(FrameType::from_u16(6), None);
}

#[test]
fn codec_ids_match_contract() {
    assert_eq!(CodecId::Plain.as_u8(), 1);
    assert_eq!(CodecId::Dictionary.as_u8(), 2);
    assert_eq!(CodecId::Delta.as_u8(), 3);
    assert_eq!(CodecId::Rle.as_u8(), 4);
    for codec in [CodecId::Plain, CodecId::Dictionary, CodecId::Delta] {
        assert_eq!(CodecId::from_u8(codec.as_u8()), Some(codec));
        assert_eq!(CodecId::try_from_wire(codec.as_u8()).unwrap(), codec);
    }
    assert_eq!(CodecId::from_u8(4), None);
    assert!(CodecId::try_from_wire(4).is_err());
    assert!(CodecId::try_from_wire(9).is_err());
}

#[test]
fn error_codes_and_channels_are_frozen() {
    let client_local = [
        ErrorCode::ProtocolVersionUnsupported,
        ErrorCode::CodecProfileUnsupported,
        ErrorCode::SchemaVersionUnsupported,
        ErrorCode::SchemaHashMismatch,
        ErrorCode::FrameTooLarge,
        ErrorCode::ChecksumMismatch,
        ErrorCode::FrameOrderViolation,
        ErrorCode::DecompressError,
        ErrorCode::ProtocolError,
    ];
    for code in client_local {
        assert_eq!(code.channel(), ErrorChannel::ClientLocal);
    }

    let stream_codes = [
        ErrorCode::DatasetReadError,
        ErrorCode::ServerShutdown,
        ErrorCode::InternalError,
    ];
    for code in stream_codes {
        assert_eq!(code.channel(), ErrorChannel::StreamFrame);
        assert!(code.is_stream_emittable());
    }

    assert_eq!(ErrorCode::InvalidQuery.http_status(), Some(400));
    assert_eq!(ErrorCode::DatasetNotFound.http_status(), Some(404));
    assert_eq!(ErrorCode::SchemaVersionUnsupported.http_status(), Some(409));
    assert_eq!(ErrorCode::DatasetUnavailable.http_status(), Some(503));
    assert_eq!(ErrorCode::InternalError.http_status(), Some(500));

    assert_eq!(
        ErrorCode::SchemaHashMismatch.as_str(),
        "SCHEMA_HASH_MISMATCH"
    );
    assert_eq!(ErrorCode::ChecksumMismatch.as_str(), "CHECKSUM_MISMATCH");
    assert_eq!(
        ErrorCode::DatasetUnavailable.as_str(),
        "DATASET_UNAVAILABLE"
    );
    assert_eq!(ErrorCode::ALL.len(), 15);
}

#[test]
fn end_reasons_are_frozen() {
    assert_eq!(EndReason::Complete.as_str(), "complete");
    assert_eq!(EndReason::RowLimit.as_str(), "row_limit");
    assert_eq!(EndReason::ServerShutdown.as_str(), "server_shutdown");
    assert_eq!(EndReason::Error.as_str(), "error");
}

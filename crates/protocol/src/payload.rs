//! 统一载荷前缀与帧层 Zstd（ADR-0001 v1.3.1 §3.2）。
//!
//! 所有带载荷的帧（SCHEMA / DATA / ERROR / END）：
//! `[8B schema_hash][4B uncompressed_len][zstd(body, level 3)]`，
//! `crc32` 覆盖「12 B 前缀 + 压缩载荷」。
//! HEARTBEAT 无前缀、无载荷。

use crate::frame::{crc32, ProtocolError, MAX_PAYLOAD_COMPRESSED, MAX_PAYLOAD_UNCOMPRESSED};

/// 载荷前置区长度。
pub const PAYLOAD_PREFIX_LEN: usize = 12;
/// 帧层 Zstd 级别：`/frames` 固定用此级别，`/stream` 前 `ZSTD_BULK_AFTER_FRAMES` 帧也用它。
pub const ZSTD_LEVEL: i32 = 6;
/// `/stream` 首屏之后（第 4 帧起）使用的 bulk 级别。
pub const ZSTD_LEVEL_BULK: i32 = 19;
/// `/stream` 前 N 帧走低级别，保证首屏；第 N 帧（0 起）起切 bulk。
pub const ZSTD_BULK_AFTER_FRAMES: u64 = 3;

/// 按会话内帧序号选级别（profile v3 分级）。
pub const fn zstd_level_for_frame(frame_index: u64) -> i32 {
    if frame_index < ZSTD_BULK_AFTER_FRAMES {
        ZSTD_LEVEL
    } else {
        ZSTD_LEVEL_BULK
    }
}

/// `[8B schema_hash][4B uncompressed_len]`，小端。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PayloadPrefix {
    /// 当前会话 SCHEMA 的 hash；尚未确定时写 0（客户端跳过比对）。
    pub schema_hash: u64,
    /// 解压后明文长度，上限 8 MiB。
    pub uncompressed_len: u32,
}

impl PayloadPrefix {
    pub const fn new(schema_hash: u64, uncompressed_len: u32) -> Self {
        Self {
            schema_hash,
            uncompressed_len,
        }
    }

    pub fn encode(&self) -> [u8; PAYLOAD_PREFIX_LEN] {
        let mut out = [0u8; PAYLOAD_PREFIX_LEN];
        out[0..8].copy_from_slice(&self.schema_hash.to_le_bytes());
        out[8..12].copy_from_slice(&self.uncompressed_len.to_le_bytes());
        out
    }

    pub fn decode(buf: &[u8]) -> Result<Self, ProtocolError> {
        if buf.len() < PAYLOAD_PREFIX_LEN {
            return Err(ProtocolError::BufferTooShort {
                need: PAYLOAD_PREFIX_LEN,
                got: buf.len(),
            });
        }
        let schema_hash = u64::from_le_bytes(buf[0..8].try_into().expect("slice is 8 bytes"));
        let uncompressed_len = u32::from_le_bytes(buf[8..12].try_into().expect("slice is 4 bytes"));
        if uncompressed_len > MAX_PAYLOAD_UNCOMPRESSED {
            return Err(ProtocolError::UncompressedTooLarge(uncompressed_len));
        }
        Ok(Self {
            schema_hash,
            uncompressed_len,
        })
    }

    /// 16 位小写十六进制，供 `X-Speedteam-Schema-Hash` 与 `frameKey` 使用。
    pub fn schema_hash_hex(&self) -> String {
        schema_hash_hex(self.schema_hash)
    }
}

/// `u64` hash → 16 位小写十六进制。
pub fn schema_hash_hex(hash: u64) -> String {
    format!("{hash:016x}")
}

/// 编码后的完整载荷（前缀 + 压缩体）与对应 crc32。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncodedPayload {
    pub payload: Vec<u8>,
    pub crc32: u32,
}

impl EncodedPayload {
    pub fn len(&self) -> usize {
        self.payload.len()
    }

    pub fn is_empty(&self) -> bool {
        self.payload.is_empty()
    }
}

/// 压缩正文并拼上前缀；同时计算覆盖前缀与压缩体的 crc32。
pub fn encode_payload(prefix: PayloadPrefix, body: &[u8]) -> Result<EncodedPayload, ProtocolError> {
    encode_payload_at_level(prefix, body, ZSTD_LEVEL)
}

/// 指定 Zstd 级别的载荷编码（profile v3 分级用）。
pub fn encode_payload_at_level(
    prefix: PayloadPrefix,
    body: &[u8],
    level: i32,
) -> Result<EncodedPayload, ProtocolError> {
    if body.len() as u64 > MAX_PAYLOAD_UNCOMPRESSED as u64 {
        return Err(ProtocolError::UncompressedTooLarge(
            u32::try_from(body.len()).unwrap_or(u32::MAX),
        ));
    }
    if prefix.uncompressed_len as usize != body.len() {
        return Err(ProtocolError::Body(format!(
            "prefix uncompressed_len {} != body len {}",
            prefix.uncompressed_len,
            body.len()
        )));
    }

    let compressed = zstd::bulk::compress(body, level)
        .map_err(|error| ProtocolError::Zstd(error.to_string()))?;

    let mut payload = Vec::with_capacity(PAYLOAD_PREFIX_LEN + compressed.len());
    payload.extend_from_slice(&prefix.encode());
    payload.extend_from_slice(&compressed);

    if payload.len() > MAX_PAYLOAD_COMPRESSED as usize {
        return Err(ProtocolError::PayloadTooLarge(
            u32::try_from(payload.len()).unwrap_or(u32::MAX),
        ));
    }

    let crc32 = crc32(&payload);
    Ok(EncodedPayload { payload, crc32 })
}

/// 解析前缀并解压正文，校验解压长度严格等于 `uncompressed_len`。
pub fn decode_payload(payload: &[u8]) -> Result<(PayloadPrefix, Vec<u8>), ProtocolError> {
    if payload.len() > MAX_PAYLOAD_COMPRESSED as usize {
        return Err(ProtocolError::PayloadTooLarge(
            u32::try_from(payload.len()).unwrap_or(u32::MAX),
        ));
    }
    let prefix = PayloadPrefix::decode(payload)?;
    let compressed = &payload[PAYLOAD_PREFIX_LEN..];
    let body = decompress_body(compressed, prefix.uncompressed_len)?;
    Ok((prefix, body))
}

/// 按已知明文长度解压；长度不符即报错（不依赖 zstd 帧头行为）。
pub fn decompress_body(compressed: &[u8], uncompressed_len: u32) -> Result<Vec<u8>, ProtocolError> {
    if uncompressed_len > MAX_PAYLOAD_UNCOMPRESSED {
        return Err(ProtocolError::UncompressedTooLarge(uncompressed_len));
    }
    let body = zstd::bulk::decompress(compressed, uncompressed_len as usize)
        .map_err(|error| ProtocolError::Zstd(error.to_string()))?;
    if body.len() != uncompressed_len as usize {
        return Err(ProtocolError::DecompressLengthMismatch {
            expected: uncompressed_len as usize,
            actual: body.len(),
        });
    }
    Ok(body)
}

/// 校验 crc32（覆盖前缀 + 压缩载荷）。
pub fn verify_crc(payload: &[u8], expected: u32) -> Result<(), ProtocolError> {
    let actual = crc32(payload);
    if actual != expected {
        return Err(ProtocolError::CrcMismatch { expected, actual });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefix_layout_is_little_endian() {
        let prefix = PayloadPrefix::new(0x0102_0304_0506_0708, 65_536);
        let bytes = prefix.encode();
        assert_eq!(bytes.len(), PAYLOAD_PREFIX_LEN);
        assert_eq!(
            &bytes[0..8],
            &[0x08, 0x07, 0x06, 0x05, 0x04, 0x03, 0x02, 0x01]
        );
        assert_eq!(&bytes[8..12], &[0x00, 0x00, 0x01, 0x00]);
        assert_eq!(PayloadPrefix::decode(&bytes).unwrap(), prefix);
        assert_eq!(prefix.schema_hash_hex(), "0102030405060708");
    }

    #[test]
    fn prefix_rejects_overlong_uncompressed_len() {
        let bytes = PayloadPrefix::new(0, MAX_PAYLOAD_UNCOMPRESSED + 1).encode();
        assert_eq!(
            PayloadPrefix::decode(&bytes).unwrap_err(),
            ProtocolError::UncompressedTooLarge(MAX_PAYLOAD_UNCOMPRESSED + 1)
        );
        assert!(PayloadPrefix::decode(&[0u8; 11]).is_err());
    }

    #[test]
    fn payload_roundtrip_and_crc() {
        let body = b"speedteam-payload".repeat(100);
        let prefix = PayloadPrefix::new(0xDEAD_BEEF_0102_0304, body.len() as u32);
        let encoded = encode_payload(prefix, &body).unwrap();

        assert_eq!(
            encoded.payload.len(),
            PAYLOAD_PREFIX_LEN + encoded.payload[12..].len()
        );
        assert!(encoded.payload.len() < body.len(), "zstd 应压缩重复内容");
        assert_eq!(encoded.crc32, crc32(&encoded.payload));
        verify_crc(&encoded.payload, encoded.crc32).unwrap();

        let (decoded_prefix, decoded_body) = decode_payload(&encoded.payload).unwrap();
        assert_eq!(decoded_prefix, prefix);
        assert_eq!(decoded_body, body);
    }

    #[test]
    fn payload_rejects_too_large_bodies() {
        let body = vec![0u8; MAX_PAYLOAD_UNCOMPRESSED as usize + 1];
        let prefix = PayloadPrefix::new(
            0,
            u32::try_from(body.len()).unwrap_or(MAX_PAYLOAD_UNCOMPRESSED + 1),
        );
        assert!(matches!(
            encode_payload(prefix, &body),
            Err(ProtocolError::UncompressedTooLarge(_))
        ));
    }

    #[test]
    fn payload_rejects_compressed_payload_over_limit() {
        // 前缀声明与实际正文长度不符时直接拒绝，避免伪装成合法大帧。
        let prefix = PayloadPrefix::new(0, 10);
        assert!(matches!(
            encode_payload(prefix, b"short"),
            Err(ProtocolError::Body(_))
        ));
    }

    #[test]
    fn decode_rejects_corrupted_compressed_body() {
        let body = b"hello".repeat(100);
        let prefix = PayloadPrefix::new(1, body.len() as u32);
        let mut encoded = encode_payload(prefix, &body).unwrap();
        let last = encoded.payload.len() - 1;
        encoded.payload[last] ^= 0xFF;
        assert!(decode_payload(&encoded.payload).is_err());
    }

    #[test]
    fn decode_rejects_length_mismatch() {
        let body = b"abcdef".repeat(50);
        let prefix = PayloadPrefix::new(1, body.len() as u32);
        let mut encoded = encode_payload(prefix, &body).unwrap();
        // 篡改前缀里的明文长度（保持在上限内），解压长度校验必须失败。
        encoded.payload[8..12].copy_from_slice(&(body.len() as u32 + 1).to_le_bytes());
        assert_eq!(
            decode_payload(&encoded.payload).unwrap_err(),
            ProtocolError::DecompressLengthMismatch {
                expected: body.len() + 1,
                actual: body.len()
            }
        );
    }

    #[test]
    fn verify_crc_detects_tampering() {
        let encoded = encode_payload(PayloadPrefix::new(0, 3), b"abc").unwrap();
        let wrong = encoded.crc32 ^ 0xFFFF_FFFF;
        assert!(matches!(
            verify_crc(&encoded.payload, wrong),
            Err(ProtocolError::CrcMismatch { .. })
        ));
    }
}

#[cfg(test)]
mod tier_tests {
    use super::*;

    #[test]
    fn zstd_tiers_after_three_frames() {
        assert_eq!(zstd_level_for_frame(0), ZSTD_LEVEL);
        assert_eq!(zstd_level_for_frame(2), ZSTD_LEVEL);
        assert_eq!(zstd_level_for_frame(3), ZSTD_LEVEL_BULK);
        assert_eq!(zstd_level_for_frame(99), ZSTD_LEVEL_BULK);
        assert_eq!((ZSTD_LEVEL, ZSTD_LEVEL_BULK), (6, 19));
    }
}

//! 帧头与帧边界解析。
//!
//! 帧头固定 36 字节、多字节字段一律小端；`MAGIC` 按字节比较，不做整数转换，
//! 避免大小端/platform 差异导致错位识别失效。
//!
//! 载荷前缀固定 12 字节 `[8B schema_hash][4B uncompressed_len]`，仅 SCHEMA / DATA /
//! ERROR / END 使用；HEARTBEAT 既无前缀也无载荷。

use std::fmt;

/// 帧魔数，固定 ASCII `STRM`。
pub const MAGIC: [u8; 4] = *b"STRM";
/// 协议信封版本，首期固定 1；不兼容变更 +1，与 `schema_version` 独立。
pub const PROTOCOL_VERSION: u16 = 1;
/// 帧头长度。
pub const FRAME_HEADER_LEN: usize = 36;
/// 载荷前置区长度：`[8B schema_hash][4B uncompressed_len]`。
pub const PAYLOAD_PREFIX_LEN: usize = 12;
/// 单帧载荷（压缩后）硬上限 8 MiB。
pub const MAX_PAYLOAD_LEN: u32 = 8 * 1024 * 1024;
/// 单帧解压后长度上限 8 MiB。
pub const MAX_UNCOMPRESSED_LEN: u32 = 8 * 1024 * 1024;

/// 协议层错误（编解码与帧边界）。
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ProtocolError {
    #[error("buffer too short: need {need} bytes, got {got}")]
    BufferTooShort { need: usize, got: usize },
    #[error("bad magic bytes: {0:?}")]
    BadMagic([u8; 4]),
    #[error("unsupported protocol version: {0}")]
    UnsupportedVersion(u16),
    #[error("unknown frame type: {0}")]
    UnknownFrameType(u16),
    #[error("payload too large: {0} > {MAX_PAYLOAD_LEN}")]
    PayloadTooLarge(u32),
    #[error("uncompressed length too large: {0} > {MAX_UNCOMPRESSED_LEN}")]
    UncompressedTooLarge(u32),
    #[error("HEARTBEAT must not carry a payload, got payload_len={0}")]
    UnexpectedPayload(u32),
    #[error("crc32 mismatch: header=0x{expected:08x}, computed=0x{actual:08x}")]
    CrcMismatch { expected: u32, actual: u32 },
    #[error("column `{column}` has invalid codec metadata: {value}")]
    InvalidCodecMetadata { column: String, value: String },
    #[error("column `{column}` is missing `{key}` in custom_metadata")]
    MissingCodecMetadata { column: String, key: String },
}

/// 帧类型：`1=SCHEMA 2=DATA 3=HEARTBEAT 4=ERROR 5=END`。
///
/// 线上是 `u16` 枚举值，因此 TS 侧不生成字符串联合，改由 `protocol-ts` 手写数值常量
/// （ts-rs 目前只会为 Rust 枚举生成字符串联合，直接生成会与线上语义冲突）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u16)]
pub enum FrameType {
    Schema = 1,
    Data = 2,
    Heartbeat = 3,
    Error = 4,
    End = 5,
}

impl FrameType {
    pub const fn as_u16(self) -> u16 {
        self as u16
    }

    pub const fn from_u16(raw: u16) -> Option<Self> {
        match raw {
            1 => Some(Self::Schema),
            2 => Some(Self::Data),
            3 => Some(Self::Heartbeat),
            4 => Some(Self::Error),
            5 => Some(Self::End),
            _ => None,
        }
    }

    /// 除 HEARTBEAT 外，其余帧均带 12 字节载荷前置区。
    pub const fn has_payload_prefix(self) -> bool {
        !matches!(self, Self::Heartbeat)
    }
}

impl fmt::Display for FrameType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self {
            Self::Schema => "SCHEMA",
            Self::Data => "DATA",
            Self::Heartbeat => "HEARTBEAT",
            Self::Error => "ERROR",
            Self::End => "END",
        };
        f.write_str(name)
    }
}

/// 36 字节帧头（不含 `magic`，`magic` 在编解码时按字节校验/写入）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameHeader {
    pub version: u16,
    pub frame_type: FrameType,
    pub frame_index: u64,
    pub row_offset: u64,
    pub row_count: u32,
    pub payload_len: u32,
    pub crc32: u32,
}

impl FrameHeader {
    pub const LEN: usize = FRAME_HEADER_LEN;

    pub const fn new(
        frame_type: FrameType,
        frame_index: u64,
        row_offset: u64,
        row_count: u32,
        payload_len: u32,
        crc32: u32,
    ) -> Self {
        Self {
            version: PROTOCOL_VERSION,
            frame_type,
            frame_index,
            row_offset,
            row_count,
            payload_len,
            crc32,
        }
    }

    /// 校验版本、类型与载荷上限；`magic` 由 [`FrameHeader::decode`] 按字节校验。
    pub fn validate(&self) -> Result<(), ProtocolError> {
        if self.version != PROTOCOL_VERSION {
            return Err(ProtocolError::UnsupportedVersion(self.version));
        }
        if self.payload_len > MAX_PAYLOAD_LEN {
            return Err(ProtocolError::PayloadTooLarge(self.payload_len));
        }
        if self.frame_type == FrameType::Heartbeat && self.payload_len != 0 {
            return Err(ProtocolError::UnexpectedPayload(self.payload_len));
        }
        Ok(())
    }

    /// 编码到固定长度缓冲；编码前先校验，避免写出无法被对端接受的帧。
    pub fn encode_into(&self, out: &mut [u8; FRAME_HEADER_LEN]) -> Result<(), ProtocolError> {
        self.validate()?;
        out[0..4].copy_from_slice(&MAGIC);
        out[4..6].copy_from_slice(&self.version.to_le_bytes());
        out[6..8].copy_from_slice(&self.frame_type.as_u16().to_le_bytes());
        out[8..16].copy_from_slice(&self.frame_index.to_le_bytes());
        out[16..24].copy_from_slice(&self.row_offset.to_le_bytes());
        out[24..28].copy_from_slice(&self.row_count.to_le_bytes());
        out[28..32].copy_from_slice(&self.payload_len.to_le_bytes());
        out[32..36].copy_from_slice(&self.crc32.to_le_bytes());
        Ok(())
    }

    pub fn encode(&self) -> Result<[u8; FRAME_HEADER_LEN], ProtocolError> {
        let mut out = [0u8; FRAME_HEADER_LEN];
        self.encode_into(&mut out)?;
        Ok(out)
    }

    /// 从缓冲区前 36 字节解码；`MAGIC` 逐字节比较。
    pub fn decode(buf: &[u8]) -> Result<Self, ProtocolError> {
        if buf.len() < FRAME_HEADER_LEN {
            return Err(ProtocolError::BufferTooShort {
                need: FRAME_HEADER_LEN,
                got: buf.len(),
            });
        }

        let mut magic = [0u8; 4];
        magic.copy_from_slice(&buf[0..4]);
        if magic != MAGIC {
            return Err(ProtocolError::BadMagic(magic));
        }

        let frame_type_raw = u16::from_le_bytes([buf[6], buf[7]]);
        let frame_type = FrameType::from_u16(frame_type_raw)
            .ok_or(ProtocolError::UnknownFrameType(frame_type_raw))?;

        let header = Self {
            version: u16::from_le_bytes([buf[4], buf[5]]),
            frame_type,
            frame_index: u64::from_le_bytes(buf[8..16].try_into().expect("slice is 8 bytes")),
            row_offset: u64::from_le_bytes(buf[16..24].try_into().expect("slice is 8 bytes")),
            row_count: u32::from_le_bytes(buf[24..28].try_into().expect("slice is 4 bytes")),
            payload_len: u32::from_le_bytes(buf[28..32].try_into().expect("slice is 4 bytes")),
            crc32: u32::from_le_bytes(buf[32..36].try_into().expect("slice is 4 bytes")),
        };
        header.validate()?;
        Ok(header)
    }

    /// 帧总长度（帧头 + 载荷）。
    pub const fn total_len(&self) -> usize {
        FRAME_HEADER_LEN + self.payload_len as usize
    }
}

/// 12 字节载荷前置区：`[8B schema_hash][4B uncompressed_len]`（小端）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PayloadPrefix {
    pub schema_hash: [u8; 8],
    pub uncompressed_len: u32,
}

impl PayloadPrefix {
    pub const fn new(schema_hash: [u8; 8], uncompressed_len: u32) -> Self {
        Self {
            schema_hash,
            uncompressed_len,
        }
    }

    pub fn encode(&self) -> [u8; PAYLOAD_PREFIX_LEN] {
        let mut out = [0u8; PAYLOAD_PREFIX_LEN];
        out[0..8].copy_from_slice(&self.schema_hash);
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
        let mut schema_hash = [0u8; 8];
        schema_hash.copy_from_slice(&buf[0..8]);
        let uncompressed_len = u32::from_le_bytes(buf[8..12].try_into().expect("slice is 4 bytes"));
        if uncompressed_len > MAX_UNCOMPRESSED_LEN {
            return Err(ProtocolError::UncompressedTooLarge(uncompressed_len));
        }
        Ok(Self {
            schema_hash,
            uncompressed_len,
        })
    }

    /// 16 位小写十六进制，供 `X-Speedteam-Schema-Hash` 等响应头使用。
    pub fn schema_hash_hex(&self) -> String {
        schema_hash_hex(&self.schema_hash)
    }
}

/// `[u8; 8]` → 16 位小写十六进制。
pub fn schema_hash_hex(hash: &[u8; 8]) -> String {
    hash.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// CRC-32/IEEE，覆盖载荷字节（压缩后原样字节），不覆盖帧头。
pub fn crc32(bytes: &[u8]) -> u32 {
    crc32fast::hash(bytes)
}

/// 一帧的原始字节视图（帧头已解析，载荷未解压/未解码）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawFrame {
    pub header: FrameHeader,
    pub payload: Vec<u8>,
}

impl RawFrame {
    pub fn verify_crc(&self) -> Result<(), ProtocolError> {
        let actual = crc32(&self.payload);
        if actual != self.header.crc32 {
            return Err(ProtocolError::CrcMismatch {
                expected: self.header.crc32,
                actual,
            });
        }
        Ok(())
    }
}

/// 增量解帧器：支持一次读到多帧（粘包）、半帧，以及 1 字节切片。
#[derive(Debug, Default)]
pub struct FrameDecoder {
    buf: Vec<u8>,
}

impl FrameDecoder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, bytes: &[u8]) {
        self.buf.extend_from_slice(bytes);
    }

    /// 取出一个完整帧；不足一帧返回 `Ok(None)`，帧头非法直接报错（调用方应断流）。
    pub fn next_frame(&mut self) -> Result<Option<RawFrame>, ProtocolError> {
        if self.buf.len() < FRAME_HEADER_LEN {
            return Ok(None);
        }
        let header = FrameHeader::decode(&self.buf[..FRAME_HEADER_LEN])?;
        let total = header.total_len();
        if self.buf.len() < total {
            return Ok(None);
        }
        let payload = self.buf[FRAME_HEADER_LEN..total].to_vec();
        self.buf.drain(..total);
        Ok(Some(RawFrame { header, payload }))
    }

    /// 当前缓冲中尚未消费的字节数。
    pub fn buffered_len(&self) -> usize {
        self.buf.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data_header(
        frame_index: u64,
        row_offset: u64,
        row_count: u32,
        payload: &[u8],
    ) -> FrameHeader {
        FrameHeader::new(
            FrameType::Data,
            frame_index,
            row_offset,
            row_count,
            payload.len() as u32,
            crc32(payload),
        )
    }

    fn build_frame(header: FrameHeader, payload: &[u8]) -> Vec<u8> {
        let mut out = header.encode().expect("header encodes").to_vec();
        out.extend_from_slice(payload);
        out
    }

    #[test]
    fn header_layout_is_little_endian() {
        let header = FrameHeader {
            version: 1,
            frame_type: FrameType::Data,
            frame_index: 0x0102_0304_0506_0708,
            row_offset: 0x1112_1314_1516_1718,
            row_count: 0x2122_2324,
            payload_len: 0x0000_0102,
            crc32: 0x4142_4344,
        };
        let bytes = header.encode().unwrap();

        assert_eq!(&bytes[0..4], b"STRM");
        assert_eq!(&bytes[4..6], &[0x01, 0x00]);
        assert_eq!(&bytes[6..8], &[0x02, 0x00]);
        assert_eq!(
            &bytes[8..16],
            &[0x08, 0x07, 0x06, 0x05, 0x04, 0x03, 0x02, 0x01]
        );
        assert_eq!(
            &bytes[16..24],
            &[0x18, 0x17, 0x16, 0x15, 0x14, 0x13, 0x12, 0x11]
        );
        assert_eq!(&bytes[24..28], &[0x24, 0x23, 0x22, 0x21]);
        assert_eq!(&bytes[28..32], &[0x02, 0x01, 0x00, 0x00]);
        assert_eq!(&bytes[32..36], &[0x44, 0x43, 0x42, 0x41]);
        assert_eq!(bytes.len(), 36);
    }

    #[test]
    fn header_roundtrip() {
        let payload = b"hello-speedteam";
        let header = data_header(7, 1_000, 2_000, payload);
        let bytes = header.encode().unwrap();
        let decoded = FrameHeader::decode(&bytes).unwrap();
        assert_eq!(decoded, header);
        assert_eq!(decoded.total_len(), FRAME_HEADER_LEN + payload.len());
        assert!(decoded.frame_type.has_payload_prefix());
        assert!(!FrameType::Heartbeat.has_payload_prefix());
    }

    #[test]
    fn magic_is_compared_bytewise() {
        let header = data_header(0, 0, 1, b"x");
        let mut bytes = header.encode().unwrap();
        // 用整数写入的大端 MAGIC（0x5354524D）在小端机器上会变成 "M R T S"，必须被拒绝。
        bytes[..4].copy_from_slice(&[0x4D, 0x52, 0x54, 0x53]);
        assert_eq!(
            FrameHeader::decode(&bytes).unwrap_err(),
            ProtocolError::BadMagic([0x4D, 0x52, 0x54, 0x53])
        );
    }

    #[test]
    fn rejects_unsupported_version() {
        let mut header = data_header(0, 0, 1, b"x");
        header.version = 2;
        assert_eq!(
            header.encode().unwrap_err(),
            ProtocolError::UnsupportedVersion(2)
        );

        let mut bytes = data_header(0, 0, 1, b"x").encode().unwrap();
        bytes[4..6].copy_from_slice(&2u16.to_le_bytes());
        assert_eq!(
            FrameHeader::decode(&bytes).unwrap_err(),
            ProtocolError::UnsupportedVersion(2)
        );
    }

    #[test]
    fn rejects_unknown_frame_type() {
        let mut bytes = data_header(0, 0, 1, b"x").encode().unwrap();
        bytes[6..8].copy_from_slice(&9u16.to_le_bytes());
        assert_eq!(
            FrameHeader::decode(&bytes).unwrap_err(),
            ProtocolError::UnknownFrameType(9)
        );
    }

    #[test]
    fn rejects_oversized_payload() {
        let mut header = data_header(0, 0, 1, b"x");
        header.payload_len = MAX_PAYLOAD_LEN + 1;
        assert_eq!(
            header.encode().unwrap_err(),
            ProtocolError::PayloadTooLarge(MAX_PAYLOAD_LEN + 1)
        );
    }

    #[test]
    fn heartbeat_must_be_empty() {
        let header = FrameHeader::new(FrameType::Heartbeat, 0, 0, 0, 1, 0);
        assert_eq!(
            header.validate().unwrap_err(),
            ProtocolError::UnexpectedPayload(1)
        );
        let empty = FrameHeader::new(FrameType::Heartbeat, 0, 1_000, 0, 0, 0);
        assert!(empty.validate().is_ok());
        assert_eq!(empty.total_len(), FRAME_HEADER_LEN);
    }

    #[test]
    fn decode_rejects_short_header() {
        let bytes = [0u8; 35];
        assert_eq!(
            FrameHeader::decode(&bytes).unwrap_err(),
            ProtocolError::BufferTooShort { need: 36, got: 35 }
        );
    }

    #[test]
    fn payload_prefix_roundtrip() {
        let prefix = PayloadPrefix::new([0xDE, 0xAD, 0xBE, 0xEF, 0x01, 0x02, 0x03, 0x04], 65_536);
        let bytes = prefix.encode();
        assert_eq!(bytes.len(), PAYLOAD_PREFIX_LEN);
        assert_eq!(
            &bytes[0..8],
            &[0xDE, 0xAD, 0xBE, 0xEF, 0x01, 0x02, 0x03, 0x04]
        );
        assert_eq!(&bytes[8..12], &[0x00, 0x00, 0x01, 0x00]);
        assert_eq!(PayloadPrefix::decode(&bytes).unwrap(), prefix);
        assert_eq!(prefix.schema_hash_hex(), "deadbeef01020304");
    }

    #[test]
    fn payload_prefix_rejects_oversized_uncompressed_len() {
        let prefix = PayloadPrefix::new([0u8; 8], MAX_UNCOMPRESSED_LEN + 1);
        let mut bytes = prefix.encode();
        assert_eq!(
            PayloadPrefix::decode(&bytes).unwrap_err(),
            ProtocolError::UncompressedTooLarge(MAX_UNCOMPRESSED_LEN + 1)
        );
        bytes[11] = 0x00;
        assert!(PayloadPrefix::decode(&bytes).is_err());
    }

    #[test]
    fn crc32_matches_ieee_vector() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn decoder_handles_sticky_frames() {
        let p1 = b"first".as_slice();
        let p2 = b"second-payload".as_slice();
        let mut bytes = build_frame(data_header(0, 0, 1, p1), p1);
        bytes.extend_from_slice(&build_frame(data_header(1, 1, 2, p2), p2));

        let mut decoder = FrameDecoder::new();
        decoder.push(&bytes);

        let first = decoder.next_frame().unwrap().expect("first frame");
        assert_eq!(first.header.frame_index, 0);
        assert_eq!(first.payload, p1);
        assert!(first.verify_crc().is_ok());

        let second = decoder.next_frame().unwrap().expect("second frame");
        assert_eq!(second.header.row_offset, 1);
        assert_eq!(second.payload, p2);
        assert!(second.verify_crc().is_ok());

        assert!(decoder.next_frame().unwrap().is_none());
        assert_eq!(decoder.buffered_len(), 0);
    }

    #[test]
    fn decoder_handles_half_packet_at_every_offset() {
        let payload = b"0123456789abcdef".as_slice();
        let bytes = build_frame(data_header(3, 42, 7, payload), payload);

        for split in 0..=bytes.len() {
            let mut decoder = FrameDecoder::new();
            decoder.push(&bytes[..split]);
            if split < FRAME_HEADER_LEN + payload.len() {
                assert!(
                    decoder.next_frame().unwrap().is_none(),
                    "split={split} must not yield a frame"
                );
            }
            decoder.push(&bytes[split..]);
            let frame = decoder
                .next_frame()
                .unwrap()
                .expect("frame after second push");
            assert_eq!(frame.header.frame_index, 3);
            assert_eq!(frame.payload, payload);
            assert_eq!(decoder.buffered_len(), 0);
        }
    }

    #[test]
    fn decoder_handles_one_byte_slices() {
        let payload: Vec<u8> = (0..=255u8).cycle().take(300).collect();
        let expected: Vec<Vec<u8>> = (0..3u64)
            .map(|i| {
                let chunk = &payload[(i as usize) * 100..(i as usize) * 100 + 100];
                chunk.to_vec()
            })
            .collect();
        let mut bytes = Vec::new();
        for (index, chunk) in expected.iter().enumerate() {
            bytes.extend_from_slice(&build_frame(
                data_header(index as u64, index as u64 * 1_000, 1_000, chunk),
                chunk,
            ));
        }

        let mut decoder = FrameDecoder::new();
        let mut frames = Vec::new();
        for byte in &bytes {
            decoder.push(std::slice::from_ref(byte));
            while let Some(frame) = decoder.next_frame().unwrap() {
                frames.push(frame);
            }
        }

        assert_eq!(frames.len(), 3);
        for (index, frame) in frames.iter().enumerate() {
            assert_eq!(frame.header.frame_index, index as u64);
            assert_eq!(frame.payload, expected[index]);
        }
        assert_eq!(decoder.buffered_len(), 0);
    }

    #[test]
    fn decoder_rejects_corrupted_magic() {
        let payload = b"abc";
        let mut bytes = build_frame(data_header(0, 0, 1, payload), payload);
        bytes[0] = b'X';
        let mut decoder = FrameDecoder::new();
        decoder.push(&bytes);
        assert!(matches!(
            decoder.next_frame(),
            Err(ProtocolError::BadMagic(_))
        ));
    }

    #[test]
    fn decoder_rejects_oversized_declared_payload() {
        let valid = data_header(0, 0, 1, b"abc").encode().unwrap();
        let mut bytes = valid.to_vec();
        // 直接写字节，绕过 encode 阶段的校验，验证解码侧同样拦截。
        bytes[28..32].copy_from_slice(&(MAX_PAYLOAD_LEN + 1).to_le_bytes());
        let mut decoder = FrameDecoder::new();
        decoder.push(&bytes);
        assert_eq!(
            decoder.next_frame().unwrap_err(),
            ProtocolError::PayloadTooLarge(MAX_PAYLOAD_LEN + 1)
        );
    }

    #[test]
    fn crc_mismatch_is_detected() {
        let payload = b"payload";
        let mut frame = RawFrame {
            header: data_header(0, 0, 1, payload),
            payload: payload.to_vec(),
        };
        frame.payload[0] ^= 0xFF;
        assert!(matches!(
            frame.verify_crc(),
            Err(ProtocolError::CrcMismatch {
                expected: _,
                actual: _
            })
        ));
    }
}

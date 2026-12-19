//! 帧头与帧边界解析（ADR-0001 v1.3.1 §3.1 / §3.3）。
//!
//! - 帧头固定 36 字节，多字节字段一律小端；
//! - `MAGIC` 按字节逐位比较，禁止按 u32 读取；
//! - `frame_type` 保留原始 `u16`：`0` 非法，`1..=5` 已知，`>= 6` 保留（校验 crc 后跳过）；
//! - 未使用字段写入方必须写 0，读取方忽略其值。

use std::fmt;

/// 帧魔数，固定 ASCII `STRM`。
pub const MAGIC: [u8; 4] = *b"STRM";
/// 协议信封版本，首期固定 1。
pub const PROTOCOL_VERSION: u16 = 1;
/// 帧头长度。
pub const FRAME_HEADER_LEN: usize = 36;
/// 单帧载荷（压缩后，含 12 B 前缀）硬上限 8 MiB。
pub const MAX_PAYLOAD_COMPRESSED: u32 = 8 * 1024 * 1024;
/// 单帧解压后明文长度上限 8 MiB。
pub const MAX_PAYLOAD_UNCOMPRESSED: u32 = 8 * 1024 * 1024;

/// 协议层错误（编解码与帧边界）。
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ProtocolError {
    #[error("buffer too short: need {need} bytes, got {got}")]
    BufferTooShort { need: usize, got: usize },
    #[error("bad magic bytes: {0:?}")]
    BadMagic([u8; 4]),
    #[error("protocol version unsupported: {0}")]
    UnsupportedVersion(u16),
    #[error("invalid frame type: {0} (0 is illegal, >= 6 is reserved but skippable)")]
    InvalidFrameType(u16),
    #[error("payload too large: {0} > {MAX_PAYLOAD_COMPRESSED}")]
    PayloadTooLarge(u32),
    #[error("uncompressed length too large: {0} > {MAX_PAYLOAD_UNCOMPRESSED}")]
    UncompressedTooLarge(u32),
    #[error("HEARTBEAT must not carry a payload, got payload_len={0}")]
    UnexpectedPayload(u32),
    #[error("DATA frame requires row_count >= 1, got {0}")]
    InvalidDataRowCount(u32),
    #[error("field `{0}` must be 0 for this frame type")]
    UnusedFieldNonZero(&'static str),
    #[error("crc32 mismatch: header=0x{expected:08x}, computed=0x{actual:08x}")]
    CrcMismatch { expected: u32, actual: u32 },
    #[error("zstd error: {0}")]
    Zstd(String),
    #[error("decompressed length mismatch: expected {expected}, got {actual}")]
    DecompressLengthMismatch { expected: usize, actual: usize },
    #[error("malformed schema body: {0}")]
    SchemaBodyMalformed(&'static str),
    #[error("stats version unsupported: {0}")]
    StatsVersionUnsupported(u16),
    #[error("column `{column}` is missing `{key}` in custom_metadata")]
    MissingCodecMetadata { column: String, key: String },
    #[error("column `{column}` has unsupported codec `{value}`")]
    UnsupportedCodec { column: String, value: String },
    #[error("codec profile version unsupported: {0}")]
    UnsupportedCodecProfile(u16),
    #[error("schema_version missing or invalid in schema metadata")]
    InvalidSchemaVersion,
    #[error("column `{column}` ({data_type}) cannot use codec {codec:?}")]
    CodecNotApplicable {
        column: String,
        data_type: String,
        codec: &'static str,
    },
    #[error("delta range violation in column `{column}`: {detail}")]
    DeltaRangeViolation { column: String, detail: String },
    #[error("unsupported logical type: {0}")]
    UnsupportedLogicalType(String),
    #[error("arrow error: {0}")]
    Arrow(String),
    #[error("json error: {0}")]
    Json(String),
    #[error("utf8 error: {0}")]
    Utf8(#[from] std::str::Utf8Error),
    #[error("frame body decode error: {0}")]
    Body(String),
}

/// 已知帧类型：`1=SCHEMA 2=DATA 3=HEARTBEAT 4=ERROR 5=END`。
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

    /// 除 HEARTBEAT 外，其余帧均带 12 B 载荷前置区。
    pub const fn has_payload_prefix(self) -> bool {
        !matches!(self, Self::Heartbeat)
    }
}

impl fmt::Display for FrameType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Schema => "SCHEMA",
            Self::Data => "DATA",
            Self::Heartbeat => "HEARTBEAT",
            Self::Error => "ERROR",
            Self::End => "END",
        })
    }
}

/// 帧分类：已知类型或保留类型（`>= 6`，校验 crc 后跳过）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameClass {
    Known(FrameType),
    Unknown(u16),
}

/// 36 字节帧头（不含 `MAGIC`；编码时写入，解码时逐字节校验）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameHeader {
    pub version: u16,
    /// 保留原始 `u16`，未知类型不丢信息。
    pub frame_type: u16,
    /// 仅 DATA 有效，其余帧写 0。
    pub frame_index: u64,
    /// 仅 DATA 有效，其余帧写 0。
    pub row_offset: u64,
    /// 仅 DATA 有效且 >= 1，其余帧写 0。
    pub row_count: u32,
    /// 压缩后载荷字节数（含 12 B 前缀）。
    pub payload_len: u32,
    /// CRC-32/IEEE，覆盖 `payload_len` 个字节。
    pub crc32: u32,
}

impl FrameHeader {
    pub const LEN: usize = FRAME_HEADER_LEN;

    pub const fn new(frame_type: FrameType, payload_len: u32, crc32: u32) -> Self {
        Self {
            version: PROTOCOL_VERSION,
            frame_type: frame_type.as_u16(),
            frame_index: 0,
            row_offset: 0,
            row_count: 0,
            payload_len,
            crc32,
        }
    }

    pub const fn schema(payload_len: u32, crc32: u32) -> Self {
        Self::new(FrameType::Schema, payload_len, crc32)
    }

    pub const fn data(
        frame_index: u64,
        row_offset: u64,
        row_count: u32,
        payload_len: u32,
        crc32: u32,
    ) -> Self {
        Self {
            version: PROTOCOL_VERSION,
            frame_type: FrameType::Data.as_u16(),
            frame_index,
            row_offset,
            row_count,
            payload_len,
            crc32,
        }
    }

    pub const fn heartbeat() -> Self {
        Self::new(FrameType::Heartbeat, 0, 0)
    }

    pub const fn error(payload_len: u32, crc32: u32) -> Self {
        Self::new(FrameType::Error, payload_len, crc32)
    }

    pub const fn end(payload_len: u32, crc32: u32) -> Self {
        Self::new(FrameType::End, payload_len, crc32)
    }

    pub const fn classify(&self) -> FrameClass {
        match FrameType::from_u16(self.frame_type) {
            Some(frame_type) => FrameClass::Known(frame_type),
            None => FrameClass::Unknown(self.frame_type),
        }
    }

    pub const fn known_type(&self) -> Option<FrameType> {
        FrameType::from_u16(self.frame_type)
    }

    pub const fn total_len(&self) -> usize {
        FRAME_HEADER_LEN + self.payload_len as usize
    }

    /// 写入侧校验：版本、类型、载荷上限与「未使用字段必须为 0」。
    pub fn validate(&self) -> Result<(), ProtocolError> {
        if self.version != PROTOCOL_VERSION {
            return Err(ProtocolError::UnsupportedVersion(self.version));
        }
        if self.frame_type == 0 {
            return Err(ProtocolError::InvalidFrameType(0));
        }
        if self.payload_len > MAX_PAYLOAD_COMPRESSED {
            return Err(ProtocolError::PayloadTooLarge(self.payload_len));
        }

        match self.known_type() {
            Some(FrameType::Data) => {
                if self.row_count == 0 {
                    return Err(ProtocolError::InvalidDataRowCount(0));
                }
            }
            Some(FrameType::Heartbeat) => {
                if self.payload_len != 0 {
                    return Err(ProtocolError::UnexpectedPayload(self.payload_len));
                }
                if self.crc32 != 0 {
                    return Err(ProtocolError::UnusedFieldNonZero("crc32"));
                }
                self.validate_unused_fields()?;
            }
            Some(_) => self.validate_unused_fields()?,
            None => return Err(ProtocolError::InvalidFrameType(self.frame_type)),
        }
        Ok(())
    }

    fn validate_unused_fields(&self) -> Result<(), ProtocolError> {
        if self.frame_index != 0 {
            return Err(ProtocolError::UnusedFieldNonZero("frame_index"));
        }
        if self.row_offset != 0 {
            return Err(ProtocolError::UnusedFieldNonZero("row_offset"));
        }
        if self.row_count != 0 {
            return Err(ProtocolError::UnusedFieldNonZero("row_count"));
        }
        Ok(())
    }

    /// 编码到固定长度缓冲；编码前先做写入侧校验。
    pub fn encode_into(&self, out: &mut [u8; FRAME_HEADER_LEN]) -> Result<(), ProtocolError> {
        self.validate()?;
        out[0..4].copy_from_slice(&MAGIC);
        out[4..6].copy_from_slice(&self.version.to_le_bytes());
        out[6..8].copy_from_slice(&self.frame_type.to_le_bytes());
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

    /// 从缓冲区前 36 字节解码（读取侧宽松：忽略未使用字段值）。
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

        let version = u16::from_le_bytes([buf[4], buf[5]]);
        if version != PROTOCOL_VERSION {
            return Err(ProtocolError::UnsupportedVersion(version));
        }

        let frame_type = u16::from_le_bytes([buf[6], buf[7]]);
        if frame_type == 0 {
            return Err(ProtocolError::InvalidFrameType(0));
        }

        let header = Self {
            version,
            frame_type,
            frame_index: u64::from_le_bytes(buf[8..16].try_into().expect("slice is 8 bytes")),
            row_offset: u64::from_le_bytes(buf[16..24].try_into().expect("slice is 8 bytes")),
            row_count: u32::from_le_bytes(buf[24..28].try_into().expect("slice is 4 bytes")),
            payload_len: u32::from_le_bytes(buf[28..32].try_into().expect("slice is 4 bytes")),
            crc32: u32::from_le_bytes(buf[32..36].try_into().expect("slice is 4 bytes")),
        };

        if header.payload_len > MAX_PAYLOAD_COMPRESSED {
            return Err(ProtocolError::PayloadTooLarge(header.payload_len));
        }
        Ok(header)
    }
}

/// CRC-32/IEEE，覆盖载荷字节（12 B 前缀 + 压缩载荷），不覆盖帧头。
pub fn crc32(bytes: &[u8]) -> u32 {
    crc32fast::hash(bytes)
}

// 外部错误转成字符串，保持 `ProtocolError: PartialEq`（测试可精确断言）。
impl From<arrow::error::ArrowError> for ProtocolError {
    fn from(error: arrow::error::ArrowError) -> Self {
        Self::Arrow(error.to_string())
    }
}

impl From<serde_json::Error> for ProtocolError {
    fn from(error: serde_json::Error) -> Self {
        Self::Json(error.to_string())
    }
}

/// 一帧的原始字节视图（帧头已解析，载荷未解压）。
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

    pub const fn classify(&self) -> FrameClass {
        self.header.classify()
    }
}

/// 增量解帧器：支持粘包、半包与 1 字节切片。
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

    /// 取出一个完整帧（未知类型也返回，由调用方按 `FrameClass` 决定是否跳过）。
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
        FrameHeader::data(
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
            frame_type: FrameType::Data.as_u16(),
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
        assert_eq!(bytes.len(), FRAME_HEADER_LEN);
    }

    #[test]
    fn header_roundtrip() {
        let payload = b"hello-speedteam";
        let header = data_header(7, 1_000, 2_000, payload);
        let decoded = FrameHeader::decode(&header.encode().unwrap()).unwrap();
        assert_eq!(decoded, header);
        assert_eq!(decoded.total_len(), FRAME_HEADER_LEN + payload.len());
        assert_eq!(decoded.classify(), FrameClass::Known(FrameType::Data));
        assert!(FrameType::Data.has_payload_prefix());
        assert!(!FrameType::Heartbeat.has_payload_prefix());
    }

    #[test]
    fn magic_is_compared_bytewise() {
        let mut bytes = data_header(0, 0, 1, b"x").encode().unwrap();
        // 若按 u32 大端读取会把 MAGIC 写成 "MRTS"，必须被拒绝。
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
    fn type_zero_is_illegal_but_reserved_types_are_skippable() {
        let mut bytes = data_header(0, 0, 1, b"x").encode().unwrap();
        bytes[6..8].copy_from_slice(&0u16.to_le_bytes());
        assert_eq!(
            FrameHeader::decode(&bytes).unwrap_err(),
            ProtocolError::InvalidFrameType(0)
        );

        bytes[6..8].copy_from_slice(&9u16.to_le_bytes());
        let header = FrameHeader::decode(&bytes).unwrap();
        assert_eq!(header.classify(), FrameClass::Unknown(9));
        assert_eq!(header.known_type(), None);

        // 写入侧不允许编码未知类型。
        let mut unknown = data_header(0, 0, 1, b"x");
        unknown.frame_type = 9;
        assert_eq!(
            unknown.encode().unwrap_err(),
            ProtocolError::InvalidFrameType(9)
        );
    }

    #[test]
    fn rejects_oversized_payload() {
        let mut header = data_header(0, 0, 1, b"x");
        header.payload_len = MAX_PAYLOAD_COMPRESSED + 1;
        assert_eq!(
            header.encode().unwrap_err(),
            ProtocolError::PayloadTooLarge(MAX_PAYLOAD_COMPRESSED + 1)
        );
    }

    #[test]
    fn heartbeat_is_fully_zeroed() {
        let header = FrameHeader::heartbeat();
        assert_eq!(header.encode().unwrap().len(), FRAME_HEADER_LEN);
        assert_eq!(header.total_len(), FRAME_HEADER_LEN);
        assert_eq!(header.frame_index, 0);
        assert_eq!(header.row_offset, 0);
        assert_eq!(header.row_count, 0);
        assert_eq!(header.payload_len, 0);
        assert_eq!(header.crc32, 0);
        assert!(header.validate().is_ok());

        let mut dirty = FrameHeader::heartbeat();
        dirty.frame_index = 3;
        assert_eq!(
            dirty.validate().unwrap_err(),
            ProtocolError::UnusedFieldNonZero("frame_index")
        );
        let mut with_payload = FrameHeader::heartbeat();
        with_payload.payload_len = 12;
        assert_eq!(
            with_payload.validate().unwrap_err(),
            ProtocolError::UnexpectedPayload(12)
        );
        let mut with_crc = FrameHeader::heartbeat();
        with_crc.crc32 = 1;
        assert_eq!(
            with_crc.validate().unwrap_err(),
            ProtocolError::UnusedFieldNonZero("crc32")
        );
    }

    #[test]
    fn control_frames_must_zero_unused_fields() {
        let mut schema = FrameHeader::schema(12, 7);
        assert!(schema.validate().is_ok());
        schema.row_offset = 5;
        assert_eq!(
            schema.validate().unwrap_err(),
            ProtocolError::UnusedFieldNonZero("row_offset")
        );

        let mut end = FrameHeader::end(12, 7);
        end.frame_index = 1;
        assert_eq!(
            end.validate().unwrap_err(),
            ProtocolError::UnusedFieldNonZero("frame_index")
        );
        end.frame_index = 0;
        end.row_count = 1;
        assert_eq!(
            end.validate().unwrap_err(),
            ProtocolError::UnusedFieldNonZero("row_count")
        );
    }

    #[test]
    fn data_frame_requires_rows() {
        let mut header = FrameHeader::data(0, 0, 1_000, 12, 0);
        assert!(header.validate().is_ok());
        header.row_count = 0;
        assert_eq!(
            header.validate().unwrap_err(),
            ProtocolError::InvalidDataRowCount(0)
        );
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
    fn crc32_matches_ieee_vector() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn decoder_handles_sticky_and_unknown_frames() {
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
        assert_eq!(first.classify(), FrameClass::Known(FrameType::Data));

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
        let expected: Vec<Vec<u8>> = (0..3usize)
            .map(|i| payload[i * 100..i * 100 + 100].to_vec())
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
        let mut bytes = data_header(0, 0, 1, b"abc").encode().unwrap().to_vec();
        bytes[28..32].copy_from_slice(&(MAX_PAYLOAD_COMPRESSED + 1).to_le_bytes());
        let mut decoder = FrameDecoder::new();
        decoder.push(&bytes);
        assert_eq!(
            decoder.next_frame().unwrap_err(),
            ProtocolError::PayloadTooLarge(MAX_PAYLOAD_COMPRESSED + 1)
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
            Err(ProtocolError::CrcMismatch { .. })
        ));
    }
}

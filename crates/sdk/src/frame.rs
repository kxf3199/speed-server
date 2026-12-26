//! 36 B 帧头与 12 B 载荷前缀（ADR-0001 v1.3.1 §3.1/§3.2）。
//!
//! 冻结口径：magic 为 ASCII `STRM` 且逐字节比较；多字节整数一律小端；
//! `payload_len` 为压缩后载荷字节数（含 12 B 前缀）；`crc32` 覆盖这 `payload_len` 字节。
//!
//! 帧类型取值以 ADR 为准：`1=SCHEMA 2=DATA 3=HEARTBEAT 4=ERROR 5=END`。
//! 规格草案 §2.2 中的另一套枚举值是文档错误，见 `sdk/CONFLICTS.md` §1.2。

use speedteam_protocol::{
    crc32, FrameClass, PayloadPrefix as WirePrefix, ProtocolError, SchemaHash,
};

use crate::error::{ErrorCode, ErrorContext, SdkError};

/// 帧魔数，固定 ASCII `STRM`。
pub const MAGIC_BYTES: [u8; 4] = *b"STRM";
/// 帧格式版本，首期固定 1。
pub const PROTOCOL_VERSION: u16 = 1;
/// 帧头长度。
pub const FRAME_HEADER_LEN: usize = 36;
/// 载荷前缀长度。
pub const PAYLOAD_PREFIX_LEN: usize = 12;

/// 帧类型（wire 值来自 ADR §3.1）。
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

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Schema => "SCHEMA",
            Self::Data => "DATA",
            Self::Heartbeat => "HEARTBEAT",
            Self::Error => "ERROR",
            Self::End => "END",
        }
    }
}

/// 9 字段帧头。`magic` 恒为 `STRM`，仅用于对齐规格签名；编码前强制校验。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameHeader {
    pub magic: [u8; 4],
    pub version: u16,
    pub frame_type: FrameType,
    pub frame_index: u64,
    pub row_offset: u64,
    pub row_count: u32,
    pub payload_len: u32,
    pub crc32: u32,
}

impl FrameHeader {
    pub const fn new(frame_type: FrameType, payload_len: u32, crc32: u32) -> Self {
        Self {
            magic: MAGIC_BYTES,
            version: PROTOCOL_VERSION,
            frame_type,
            frame_index: 0,
            row_offset: 0,
            row_count: 0,
            payload_len,
            crc32,
        }
    }

    pub const fn data(
        frame_index: u64,
        row_offset: u64,
        row_count: u32,
        payload_len: u32,
        crc32: u32,
    ) -> Self {
        Self {
            magic: MAGIC_BYTES,
            version: PROTOCOL_VERSION,
            frame_type: FrameType::Data,
            frame_index,
            row_offset,
            row_count,
            payload_len,
            crc32,
        }
    }

    /// 编码到 36 B 定长缓冲。
    pub fn encode(&self, out: &mut [u8; FRAME_HEADER_LEN]) -> Result<(), SdkError> {
        if self.magic != MAGIC_BYTES {
            return Err(SdkError::new(
                ErrorCode::FrameBadMagic,
                format!("frame magic {:?} != STRM", self.magic),
            ));
        }
        let wire = speedteam_protocol::FrameHeader {
            version: self.version,
            frame_type: self.frame_type.as_u16(),
            frame_index: self.frame_index,
            row_offset: self.row_offset,
            row_count: self.row_count,
            payload_len: self.payload_len,
            crc32: self.crc32,
        };
        wire.encode_into(out)
            .map_err(|error| SdkError::from_protocol(error, ErrorContext::default()))
    }

    /// 从缓冲区前 36 字节解码（校验 magic / version / type=0 / 载荷上限）。
    pub fn decode(bytes: &[u8]) -> Result<Self, SdkError> {
        let wire = speedteam_protocol::FrameHeader::decode(bytes)
            .map_err(|error| SdkError::from_protocol(error, ErrorContext::default()))?;
        let frame_type = FrameType::from_u16(wire.frame_type).ok_or_else(|| {
            SdkError::new(
                ErrorCode::FrameUnknownType,
                format!(
                    "reserved frame type {} (>= 6 is skippable)",
                    wire.frame_type
                ),
            )
        })?;
        Ok(Self {
            magic: MAGIC_BYTES,
            version: wire.version,
            frame_type,
            frame_index: wire.frame_index,
            row_offset: wire.row_offset,
            row_count: wire.row_count,
            payload_len: wire.payload_len,
            crc32: wire.crc32,
        })
    }

    /// 校验载荷 crc32（覆盖 12 B 前缀 + 压缩体）。
    pub fn verify_payload(&self, payload: &[u8]) -> Result<(), SdkError> {
        if payload.len() != self.payload_len as usize {
            return Err(SdkError::new(
                ErrorCode::FrameIncomplete,
                format!(
                    "payload length {} != header payload_len {}",
                    payload.len(),
                    self.payload_len
                ),
            )
            .with_context(ErrorContext::default().with_frame(self.frame_index, self.row_offset)));
        }
        let actual = crc32(payload);
        if actual != self.crc32 {
            return Err(SdkError::new(
                ErrorCode::FrameChecksumMismatch,
                format!("crc32 {actual:#010x} != header {:#010x}", self.crc32),
            )
            .with_context(ErrorContext::default().with_frame(self.frame_index, self.row_offset)));
        }
        Ok(())
    }

    pub const fn total_len(&self) -> usize {
        FRAME_HEADER_LEN + self.payload_len as usize
    }

    /// 保留类型（`>= 6`）无 `FrameType`，需要原始值判断时用这个。
    pub fn raw_frame_type(bytes: &[u8]) -> Result<u16, SdkError> {
        if bytes.len() < 8 {
            return Err(SdkError::new(
                ErrorCode::FrameIncomplete,
                "not enough bytes for frame type",
            ));
        }
        Ok(u16::from_le_bytes([bytes[6], bytes[7]]))
    }

    /// 未知类型帧（`>= 6`）解析：校验 crc 后按 ADR 跳过。
    pub fn classify_wire(bytes: &[u8]) -> Result<WireFrameClass, SdkError> {
        let wire = speedteam_protocol::FrameHeader::decode(bytes)
            .map_err(|error| SdkError::from_protocol(error, ErrorContext::default()))?;
        Ok(match wire.classify() {
            FrameClass::Unknown(raw) => WireFrameClass::Reserved(raw),
            FrameClass::Known(_) => WireFrameClass::Known(Self::decode(bytes)?),
        })
    }
}

/// 帧头分类结果：已知类型或保留类型（`>= 6`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WireFrameClass {
    Known(FrameHeader),
    Reserved(u16),
}

/// 12 B 载荷前缀：`[8B schema_hash u64 LE][4B uncompressed_len u32 LE]`。
///
/// 规格草案把后 4 B 写作 `meta`，ADR §3.2 定义为 `uncompressed_len`，两者同义；
/// `meta()` 仅作别名，不新增字段。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PayloadPrefix {
    pub schema_hash: SchemaHash,
    pub uncompressed_len: u32,
}

impl PayloadPrefix {
    pub const fn new(schema_hash: SchemaHash, uncompressed_len: u32) -> Self {
        Self {
            schema_hash,
            uncompressed_len,
        }
    }

    /// 规格草案 `meta` 字段别名。
    pub const fn meta(self) -> u32 {
        self.uncompressed_len
    }

    pub fn encode(&self) -> [u8; PAYLOAD_PREFIX_LEN] {
        WirePrefix::new(self.schema_hash.0, self.uncompressed_len).encode()
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, SdkError> {
        let wire = WirePrefix::decode(bytes)
            .map_err(|error| SdkError::from_protocol(error, ErrorContext::default()))?;
        Ok(Self {
            schema_hash: SchemaHash(wire.schema_hash),
            uncompressed_len: wire.uncompressed_len,
        })
    }
}

impl From<ProtocolError> for SdkError {
    fn from(error: ProtocolError) -> Self {
        Self::from_protocol(error, ErrorContext::default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_encodes_little_endian_and_strm_magic() {
        let header = FrameHeader::data(
            0x0102_0304_0506_0708,
            0x1112_1314_1516_1718,
            1_000,
            0x102,
            0x4142_4344,
        );
        let mut out = [0u8; FRAME_HEADER_LEN];
        header.encode(&mut out).unwrap();
        assert_eq!(&out[0..4], b"STRM");
        assert_eq!(&out[4..6], &[1, 0]);
        assert_eq!(&out[6..8], &[2, 0], "DATA = 2 per ADR");
        assert_eq!(&out[8..16], &[8, 7, 6, 5, 4, 3, 2, 1]);
        assert_eq!(&out[28..32], &[2, 1, 0, 0]);
        assert_eq!(FrameHeader::decode(&out).unwrap(), header);
    }

    #[test]
    fn magic_is_compared_bytewise() {
        let mut out = [0u8; FRAME_HEADER_LEN];
        FrameHeader::new(FrameType::End, 0, 0)
            .encode(&mut out)
            .unwrap();
        out[..4].copy_from_slice(&[0x4D, 0x52, 0x54, 0x53]);
        assert_eq!(
            FrameHeader::decode(&out).unwrap_err().code,
            ErrorCode::FrameBadMagic
        );

        let mut bad = FrameHeader::new(FrameType::End, 0, 0);
        bad.magic = *b"SPST";
        assert_eq!(
            bad.encode(&mut out).unwrap_err().code,
            ErrorCode::FrameBadMagic
        );
    }

    #[test]
    fn payload_prefix_is_eight_plus_four() {
        let prefix = PayloadPrefix::new(SchemaHash(0x81e9_4ef2_f08c_383e), 1234);
        let bytes = prefix.encode();
        assert_eq!(bytes.len(), 12);
        assert_eq!(&bytes[0..8], &0x81e9_4ef2_f08c_383eu64.to_le_bytes());
        assert_eq!(&bytes[8..12], &1234u32.to_le_bytes());
        assert_eq!(PayloadPrefix::decode(&bytes).unwrap(), prefix);
        assert_eq!(prefix.meta(), 1234);
    }

    #[test]
    fn verify_payload_detects_truncation_and_crc() {
        let payload = vec![1u8, 2, 3, 4];
        let header = FrameHeader::new(FrameType::Error, 4, crc32(&payload));
        assert!(header.verify_payload(&payload).is_ok());

        let mut corrupted = payload.clone();
        corrupted[0] = 9;
        assert_eq!(
            header.verify_payload(&corrupted).unwrap_err().code,
            ErrorCode::FrameChecksumMismatch
        );
        assert_eq!(
            header.verify_payload(&payload[..3]).unwrap_err().code,
            ErrorCode::FrameIncomplete
        );
    }
}

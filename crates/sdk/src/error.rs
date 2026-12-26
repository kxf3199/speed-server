//! 统一错误：对外 `SCS-*` 错误码，内部映射 ADR-0001 §3.6 的 wire 错误码。
//!
//! wire 上的 `ErrorBody.code` 仍是 ADR 的 `SCREAMING_SNAKE_CASE` 枚举（冻结），
//! `SCS-*` 只作为 SDK 对外目录，不写入任何帧。

use speedteam_protocol::{ErrorCode as WireErrorCode, ProtocolError};

/// 错误分层，对应 `SCS-<LAYER>-NNN` 前缀。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorLayer {
    Schema,
    Frame,
    Decode,
    Network,
    Fallback,
    /// 服务端·流内 ERROR 帧（唯一对外表现）。
    Server,
}

impl ErrorLayer {
    pub const fn prefix(self) -> &'static str {
        match self {
            Self::Schema => "SCS-SCHEMA",
            Self::Frame => "SCS-FRAME",
            Self::Decode => "SCS-DECODE",
            Self::Network => "SCS-NET",
            Self::Fallback => "SCS-FALLBACK",
            Self::Server => "SCS-SRV",
        }
    }
}

/// SDK 对外错误码（契约 v1.0 §3.2，共 30 个；`SCS-FRAME-008` 已移除，见 `sdk/MIGRATION.md`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ErrorCode {
    SchemaHashMismatch,
    SchemaParseFailed,
    SchemaVersionUnsupported,
    /// codec profile / CodecId 不受支持（`SCS-SCHEMA-004`，契约 v1.0 固定语义）。
    CodecProfileUnsupported,
    /// 列描述非法（`SCS-SCHEMA-005`，v0.6 由 004 顺延，号码不复用）。
    SchemaInvalidColumn,
    FrameBadMagic,
    FrameVersionUnsupported,
    FrameUnknownType,
    FrameIncomplete,
    FrameChecksumMismatch,
    FrameOrderViolation,
    FrameRowCountInvalid,
    DecodeZstdFailed,
    DecodeArrowFailed,
    DecodeDictionaryMissing,
    DecodeWorkerUnavailable,
    DecodeMemoryBudget,
    NetConnectFailed,
    NetHttpStatus,
    NetContentType,
    NetFirstFrameTimeout,
    NetStreamClosed,
    NetAborted,
    FallbackCapability,
    FallbackPagedFailed,
    FallbackJsonFailed,
    FallbackDisabled,
    /// `DATASET_READ_ERROR`（服务端·流内 ERROR 帧）。
    ServerDatasetRead,
    /// `SERVER_SHUTDOWN`（服务端·流内 ERROR 帧）。
    ServerShutdown,
    /// `INTERNAL_ERROR`（服务端·流内 ERROR 帧）。
    ServerInternal,
}

impl ErrorCode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SchemaHashMismatch => "SCS-SCHEMA-001",
            Self::SchemaParseFailed => "SCS-SCHEMA-002",
            Self::SchemaVersionUnsupported => "SCS-SCHEMA-003",
            Self::CodecProfileUnsupported => "SCS-SCHEMA-004",
            Self::SchemaInvalidColumn => "SCS-SCHEMA-005",
            Self::FrameBadMagic => "SCS-FRAME-001",
            Self::FrameVersionUnsupported => "SCS-FRAME-002",
            Self::FrameUnknownType => "SCS-FRAME-003",
            Self::FrameIncomplete => "SCS-FRAME-004",
            Self::FrameChecksumMismatch => "SCS-FRAME-005",
            Self::FrameOrderViolation => "SCS-FRAME-006",
            Self::FrameRowCountInvalid => "SCS-FRAME-007",
            Self::DecodeZstdFailed => "SCS-DECODE-001",
            Self::DecodeArrowFailed => "SCS-DECODE-002",
            Self::DecodeDictionaryMissing => "SCS-DECODE-003",
            Self::DecodeWorkerUnavailable => "SCS-DECODE-004",
            Self::DecodeMemoryBudget => "SCS-DECODE-005",
            Self::NetConnectFailed => "SCS-NET-001",
            Self::NetHttpStatus => "SCS-NET-002",
            Self::NetContentType => "SCS-NET-003",
            Self::NetFirstFrameTimeout => "SCS-NET-004",
            Self::NetStreamClosed => "SCS-NET-005",
            Self::NetAborted => "SCS-NET-006",
            Self::FallbackCapability => "SCS-FALLBACK-001",
            Self::FallbackPagedFailed => "SCS-FALLBACK-002",
            Self::FallbackJsonFailed => "SCS-FALLBACK-003",
            Self::FallbackDisabled => "SCS-FALLBACK-004",
            Self::ServerDatasetRead => "SCS-SRV-001",
            Self::ServerShutdown => "SCS-SRV-002",
            Self::ServerInternal => "SCS-SRV-003",
        }
    }

    pub const fn layer(self) -> ErrorLayer {
        match self {
            Self::SchemaHashMismatch
            | Self::SchemaParseFailed
            | Self::SchemaVersionUnsupported
            | Self::CodecProfileUnsupported
            | Self::SchemaInvalidColumn => ErrorLayer::Schema,
            Self::FrameBadMagic
            | Self::FrameVersionUnsupported
            | Self::FrameUnknownType
            | Self::FrameIncomplete
            | Self::FrameChecksumMismatch
            | Self::FrameOrderViolation
            | Self::FrameRowCountInvalid => ErrorLayer::Frame,
            Self::DecodeZstdFailed
            | Self::DecodeArrowFailed
            | Self::DecodeDictionaryMissing
            | Self::DecodeWorkerUnavailable
            | Self::DecodeMemoryBudget => ErrorLayer::Decode,
            Self::NetConnectFailed
            | Self::NetHttpStatus
            | Self::NetContentType
            | Self::NetFirstFrameTimeout
            | Self::NetStreamClosed
            | Self::NetAborted => ErrorLayer::Network,
            Self::FallbackCapability
            | Self::FallbackPagedFailed
            | Self::FallbackJsonFailed
            | Self::FallbackDisabled => ErrorLayer::Fallback,
            Self::ServerDatasetRead | Self::ServerShutdown | Self::ServerInternal => {
                ErrorLayer::Server
            }
        }
    }

    /// 契约 §3.3 + ADR v1.4：连接失败、5xx、响应截断、CRC、解压失败、连接中断。
    pub const fn retryable(self) -> bool {
        matches!(
            self,
            Self::NetConnectFailed
                | Self::NetHttpStatus
                | Self::NetStreamClosed
                | Self::FrameIncomplete
                | Self::FrameChecksumMismatch
                | Self::DecodeZstdFailed
        )
    }

    pub const fn user_message(self) -> &'static str {
        match self {
            Self::SchemaHashMismatch => "数据已更新，正在重新同步",
            Self::SchemaParseFailed => "数据格式无法读取，请刷新页面",
            Self::SchemaVersionUnsupported => "当前页面版本过旧，请升级后重试",
            Self::CodecProfileUnsupported => "数据编码格式不支持，请升级后重试",
            Self::SchemaInvalidColumn => "数据字段异常，请稍后重试",
            Self::FrameBadMagic => "数据通道异常，正在切换备用通道",
            Self::FrameVersionUnsupported => "数据通道异常，正在切换备用通道",
            Self::FrameUnknownType => "收到未知数据块，已跳过",
            Self::FrameIncomplete => "数据块不完整，正在重试",
            Self::FrameChecksumMismatch => "数据校验失败，正在重试",
            Self::FrameOrderViolation => "数据顺序异常，正在重新同步",
            Self::FrameRowCountInvalid => "分帧参数异常，请联系管理员",
            Self::DecodeZstdFailed => "数据解压失败，正在重试",
            Self::DecodeArrowFailed => "数据解析失败，正在切换备用通道",
            Self::DecodeDictionaryMissing => "数据字典缺失，正在重新同步",
            Self::DecodeWorkerUnavailable => "后台解码不可用，正在切换备用通道",
            Self::DecodeMemoryBudget => "数据量超出内存预算，已释放历史帧",
            Self::NetConnectFailed => "网络连接失败，请检查网络",
            Self::NetHttpStatus => "服务暂时不可用，请稍后重试",
            Self::NetContentType => "服务返回格式异常，已切换备用通道",
            Self::NetFirstFrameTimeout => "加载超时，已切换分页模式",
            Self::NetStreamClosed => "连接中断，正在恢复",
            Self::NetAborted => "已取消加载",
            Self::FallbackCapability => "当前浏览器不支持流式加载，已切换兼容模式",
            Self::FallbackPagedFailed => "分页加载失败，请重试",
            Self::FallbackJsonFailed => "加载失败，请稍后重试",
            Self::FallbackDisabled => "流式加载不可用，请联系管理员",
            Self::ServerDatasetRead => "服务端读取数据失败，请稍后重试",
            Self::ServerShutdown => "服务正在重启，请稍后重试",
            Self::ServerInternal => "服务端内部错误，请稍后重试",
        }
    }

    /// 仅供服务端侧把 SDK 错误映射为 HTTP 状态；客户端不使用。
    pub const fn http_status(self) -> u16 {
        match self {
            Self::FrameRowCountInvalid => 500,
            Self::NetHttpStatus => 502,
            Self::NetFirstFrameTimeout | Self::NetStreamClosed => 504,
            _ => 500,
        }
    }
}

/// 把 schema 元数据里的 codec 取值解析成 wire CodecId（数值或名字，含保留值 4）。
fn parse_codec_id(value: &str) -> Option<u8> {
    match value {
        "plain" => Some(1),
        "dictionary" => Some(2),
        "delta" => Some(3),
        "rle" => Some(4),
        other => other.parse::<u8>().ok(),
    }
}

/// 错误上下文：帧号 / 行偏移 / HTTP 状态 / schema 版本。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ErrorContext {
    pub frame_index: Option<u64>,
    pub row_offset: Option<u64>,
    pub row_count: Option<u64>,
    pub http_status: Option<u16>,
    pub schema_version: Option<u32>,
}

impl ErrorContext {
    pub fn with_frame(mut self, frame_index: u64, row_offset: u64) -> Self {
        self.frame_index = Some(frame_index);
        self.row_offset = Some(row_offset);
        self
    }

    pub fn with_frame_rows(mut self, row_count: u64) -> Self {
        self.row_count = Some(row_count);
        self
    }

    pub fn with_http_status(mut self, status: u16) -> Self {
        self.http_status = Some(status);
        self
    }
}

/// SDK 统一错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SdkError {
    pub code: ErrorCode,
    pub layer: ErrorLayer,
    pub retryable: bool,
    pub context: ErrorContext,
    pub detail: String,
    /// `SCS-SCHEMA-004` 必填：命中列的 wire CodecId（含保留值 4 / RLE）。
    pub codec_id: Option<u8>,
    /// `SCS-SCHEMA-004` 必填：schema 级 `codec_profile_version`。
    pub codec_profile_version: Option<u16>,
}

impl SdkError {
    pub fn new(code: ErrorCode, detail: impl Into<String>) -> Self {
        Self {
            code,
            layer: code.layer(),
            retryable: code.retryable(),
            context: ErrorContext::default(),
            detail: detail.into(),
            codec_id: None,
            codec_profile_version: None,
        }
    }

    pub fn with_context(mut self, context: ErrorContext) -> Self {
        self.context = context;
        self
    }

    /// 记录 codec 定位信息（`SCS-SCHEMA-004` 的两个必填字段）。
    pub fn with_codec_profile(mut self, codec_id: Option<u8>, version: Option<u16>) -> Self {
        self.codec_id = codec_id;
        self.codec_profile_version = version;
        self
    }

    /// 客户端本地检出 codec / profile 不支持：至少带一个定位字段。
    pub fn codec_profile_unsupported(
        detail: impl Into<String>,
        codec_id: Option<u8>,
        codec_profile_version: Option<u16>,
    ) -> Self {
        debug_assert!(
            codec_id.is_some() || codec_profile_version.is_some(),
            "SCS-SCHEMA-004 requires codecId or codecProfileVersion"
        );
        Self::new(ErrorCode::CodecProfileUnsupported, detail)
            .with_codec_profile(codec_id, codec_profile_version)
    }

    pub fn user_message(&self) -> &'static str {
        self.code.user_message()
    }

    pub fn http_status(&self) -> u16 {
        self.code.http_status()
    }

    pub fn is_retryable(&self) -> bool {
        self.should_retry()
    }

    /// ADR v1.4：4xx 与协议/版本/哈希类硬失败不重试。
    pub fn should_retry(&self) -> bool {
        if !self.retryable {
            return false;
        }
        if let Some(status) = self.context.http_status {
            if (400..500).contains(&status) {
                return false;
            }
        }
        !matches!(
            self.code,
            ErrorCode::SchemaVersionUnsupported
                | ErrorCode::SchemaHashMismatch
                | ErrorCode::FrameBadMagic
                | ErrorCode::FrameVersionUnsupported
                | ErrorCode::FrameUnknownType
                | ErrorCode::NetAborted
        )
    }

    /// wire `ProtocolError` → SCS 码。
    pub fn from_protocol(error: ProtocolError, context: ErrorContext) -> Self {
        use ProtocolError as P;
        let code = match &error {
            P::BadMagic(_) => ErrorCode::FrameBadMagic,
            P::UnsupportedVersion(_) => ErrorCode::FrameVersionUnsupported,
            P::InvalidFrameType(_) => ErrorCode::FrameUnknownType,
            P::BufferTooShort { .. } | P::PayloadTooLarge(_) | P::UnexpectedPayload(_) => {
                ErrorCode::FrameIncomplete
            }
            P::CrcMismatch { .. } => ErrorCode::FrameChecksumMismatch,
            P::InvalidDataRowCount(_) => ErrorCode::FrameRowCountInvalid,
            P::Zstd(_) | P::DecompressLengthMismatch { .. } => ErrorCode::DecodeZstdFailed,
            // v0.6：CODEC_PROFILE_UNSUPPORTED 固定为 SCS-SCHEMA-004（未知 codec / rle 保留值 / profile 版本）。
            P::UnsupportedCodecProfile(_) => ErrorCode::CodecProfileUnsupported,
            P::UnsupportedCodec { .. } => ErrorCode::CodecProfileUnsupported,
            P::MissingCodecMetadata { .. }
            | P::InvalidSchemaVersion
            | P::CodecNotApplicable { .. } => ErrorCode::SchemaInvalidColumn,
            P::SchemaBodyMalformed(_) | P::StatsVersionUnsupported(_) => {
                ErrorCode::SchemaParseFailed
            }
            P::DeltaRangeViolation { .. } => ErrorCode::DecodeArrowFailed,
            // 列逻辑类型不在白名单：属于列描述非法（SCS-SCHEMA-005）。
            P::UnsupportedLogicalType(_) => ErrorCode::SchemaInvalidColumn,
            P::Arrow(_) | P::Json(_) | P::Utf8(_) => ErrorCode::DecodeArrowFailed,
            P::UncompressedTooLarge(_) | P::UnusedFieldNonZero(_) | P::Body(_) => {
                ErrorCode::FrameIncomplete
            }
        };
        let detail = error.to_string();
        let (codec_id, profile_version) = match &error {
            P::UnsupportedCodec { value, .. } => (parse_codec_id(value), None),
            P::UnsupportedCodecProfile(version) => (None, Some(*version)),
            _ => (None, None),
        };
        Self::new(code, detail)
            .with_context(context)
            .with_codec_profile(codec_id, profile_version)
    }

    /// ADR wire `ErrorCode`（ERROR 帧载荷）→ SCS 码。
    pub fn from_wire(code: WireErrorCode, detail: impl Into<String>) -> Self {
        let mapped = match code {
            WireErrorCode::ProtocolVersionUnsupported => ErrorCode::FrameVersionUnsupported,
            WireErrorCode::CodecProfileUnsupported => ErrorCode::CodecProfileUnsupported,
            WireErrorCode::SchemaVersionUnsupported => ErrorCode::SchemaVersionUnsupported,
            WireErrorCode::SchemaHashMismatch => ErrorCode::SchemaHashMismatch,
            WireErrorCode::FrameTooLarge => ErrorCode::FrameIncomplete,
            WireErrorCode::ChecksumMismatch => ErrorCode::FrameChecksumMismatch,
            WireErrorCode::FrameOrderViolation => ErrorCode::FrameOrderViolation,
            WireErrorCode::DecompressError => ErrorCode::DecodeZstdFailed,
            WireErrorCode::ProtocolError => ErrorCode::FrameBadMagic,
            // 总则：ERROR 帧只承载这三种码，各自有独立对外码（不再复用泛化码）。
            WireErrorCode::DatasetReadError => ErrorCode::ServerDatasetRead,
            WireErrorCode::ServerShutdown => ErrorCode::ServerShutdown,
            WireErrorCode::InternalError => ErrorCode::ServerInternal,
            WireErrorCode::InvalidQuery
            | WireErrorCode::DatasetNotFound
            | WireErrorCode::DatasetUnavailable => ErrorCode::NetHttpStatus,
        };
        Self::new(mapped, detail)
    }
}

impl std::fmt::Display for SdkError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} ({}): {}",
            self.code.as_str(),
            self.layer.prefix(),
            self.detail
        )
    }
}

impl std::error::Error for SdkError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_frame_type_from_protocol_is_scs_frame_003() {
        // 协议层解析到未知帧类型（reserved 之外的非法值）时，SDK 对外固定为 SCS-FRAME-003。
        let error =
            SdkError::from_protocol(ProtocolError::InvalidFrameType(9), ErrorContext::default());
        assert_eq!(error.code, ErrorCode::FrameUnknownType);
        assert_eq!(error.code.as_str(), "SCS-FRAME-003");
    }

    #[test]
    fn codec_profile_unsupported_is_scs_schema_004() {
        // v0.6：CODEC_PROFILE_UNSUPPORTED 专指未知 CodecId / RLE 保留值 / profile 版本，固定映射 004。
        let wire = SdkError::from_wire(WireErrorCode::CodecProfileUnsupported, "codec: 4");
        assert_eq!(wire.code, ErrorCode::CodecProfileUnsupported);
        assert_eq!(wire.code.as_str(), "SCS-SCHEMA-004");

        let version = SdkError::from_protocol(
            ProtocolError::UnsupportedCodecProfile(3),
            ErrorContext::default(),
        );
        assert_eq!(version.code.as_str(), "SCS-SCHEMA-004");
        // codec 错误对象两个定位字段（客户端本地检出时填）。
        assert_eq!(version.codec_profile_version, Some(3));
        assert_eq!(version.codec_id, None);

        let codec = SdkError::from_protocol(
            ProtocolError::UnsupportedCodec {
                column: "region".to_string(),
                value: "4".to_string(),
            },
            ErrorContext::default(),
        );
        assert_eq!(codec.code.as_str(), "SCS-SCHEMA-004");
        assert_eq!(codec.codec_id, Some(4));
        assert_eq!(codec.codec_profile_version, None);
        assert_ne!(version.code.as_str(), "SCS-SCHEMA-005");
    }

    #[test]
    fn invalid_column_description_is_scs_schema_005() {
        // v0.6：原 004 的「列描述非法」顺延为 005，号码不复用。
        let error = SdkError::from_protocol(
            ProtocolError::UnsupportedLogicalType("Interval".to_string()),
            ErrorContext::default(),
        );
        assert_eq!(error.code, ErrorCode::SchemaInvalidColumn);
        assert_eq!(error.code.as_str(), "SCS-SCHEMA-005");
    }

    const ALL: [ErrorCode; 30] = [
        ErrorCode::SchemaHashMismatch,
        ErrorCode::SchemaParseFailed,
        ErrorCode::SchemaVersionUnsupported,
        ErrorCode::CodecProfileUnsupported,
        ErrorCode::SchemaInvalidColumn,
        ErrorCode::FrameBadMagic,
        ErrorCode::FrameVersionUnsupported,
        ErrorCode::FrameUnknownType,
        ErrorCode::FrameIncomplete,
        ErrorCode::FrameChecksumMismatch,
        ErrorCode::FrameOrderViolation,
        ErrorCode::FrameRowCountInvalid,
        ErrorCode::DecodeZstdFailed,
        ErrorCode::DecodeArrowFailed,
        ErrorCode::DecodeDictionaryMissing,
        ErrorCode::DecodeWorkerUnavailable,
        ErrorCode::DecodeMemoryBudget,
        ErrorCode::NetConnectFailed,
        ErrorCode::NetHttpStatus,
        ErrorCode::NetContentType,
        ErrorCode::NetFirstFrameTimeout,
        ErrorCode::NetStreamClosed,
        ErrorCode::NetAborted,
        ErrorCode::FallbackCapability,
        ErrorCode::FallbackPagedFailed,
        ErrorCode::FallbackJsonFailed,
        ErrorCode::FallbackDisabled,
        ErrorCode::ServerDatasetRead,
        ErrorCode::ServerShutdown,
        ErrorCode::ServerInternal,
    ];

    #[test]
    fn catalog_codes_are_unique_and_layers_match_prefix() {
        let mut seen = std::collections::HashSet::new();
        for code in ALL {
            assert!(seen.insert(code.as_str()));
            assert!(
                code.as_str().starts_with(code.layer().prefix()),
                "{} vs {}",
                code.as_str(),
                code.layer().prefix()
            );
        }
        assert_eq!(seen.len(), 30);
        assert_eq!(
            ALL.iter()
                .filter(|code| code.retryable())
                .map(|code| code.as_str())
                .collect::<Vec<_>>(),
            vec![
                "SCS-FRAME-004",
                "SCS-FRAME-005",
                "SCS-DECODE-001",
                "SCS-NET-001",
                "SCS-NET-002",
                "SCS-NET-005"
            ]
        );
    }

    #[test]
    fn protocol_errors_map_to_stable_codes() {
        let error =
            SdkError::from_protocol(ProtocolError::BadMagic(*b"XXXX"), ErrorContext::default());
        assert_eq!(error.code, ErrorCode::FrameBadMagic);
        assert!(!error.retryable);

        let crc = SdkError::from_protocol(
            ProtocolError::CrcMismatch {
                expected: 1,
                actual: 2,
            },
            ErrorContext::default().with_frame(7, 14_000),
        );
        assert_eq!(crc.code, ErrorCode::FrameChecksumMismatch);
        assert!(crc.retryable);
        assert_eq!(crc.context.frame_index, Some(7));
        assert_eq!(crc.context.row_offset, Some(14_000));
    }

    #[test]
    fn wire_error_codes_map_without_changing_them() {
        // 三个流内 ERROR 帧码各有独立对外码（SCS-SRV-*），不再复用泛化码。
        let shutdown = SdkError::from_wire(WireErrorCode::ServerShutdown, "server restarting");
        assert_eq!(shutdown.code, ErrorCode::ServerShutdown);
        assert_eq!(shutdown.code.as_str(), "SCS-SRV-002");
        assert!(!shutdown.retryable);
        assert!(
            shutdown.detail.contains("server restarting"),
            "服务端 message 进 detail"
        );

        let read = SdkError::from_wire(WireErrorCode::DatasetReadError, "parquet io");
        assert_eq!(read.code, ErrorCode::ServerDatasetRead);
        assert_eq!(read.code.as_str(), "SCS-SRV-001");

        let internal = SdkError::from_wire(WireErrorCode::InternalError, "boom");
        assert_eq!(internal.code, ErrorCode::ServerInternal);
        assert_eq!(internal.code.as_str(), "SCS-SRV-003");
    }
}

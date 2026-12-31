# API Reference

> **接口冻结 v1.0.1 · 未发布（源码接入）**
> 代码基线 `main` @ `f0d6c3f`。签名与默认值逐条取自源码：`crates/sdk/src/*.rs`、`web/packages/stream-client/src/*.ts`。稳定级别沿用 `sdk/README.md` §4（计划稳定 / 0.x 可能破坏 / staging），与 [契约 §1](reference/SDK需求与接口契约_v1.0.1.md) 一致。

阅读方式：先看 §0 的稳定性总表，再按符号名查。每个符号都给了「签名 / 默认值 / 错误码」三项；缺一不可。

## 0. 导出清单与稳定级别

### 0.1 Rust crate `speed-stream`（`crates/sdk`）

| 稳定级别 | 入口 |
| --- | --- |
| 计划稳定 | `FrameHeader`、`FrameType`、`PayloadPrefix`、`FRAME_HEADER_LEN`、`PAYLOAD_PREFIX_LEN`、`MAGIC_BYTES`、`PROTOCOL_VERSION`、`ErrorCode`、`ErrorLayer`、`EndReason`（来自 `speedteam-protocol`） |
| 0.x 可能破坏 | `SchemaHandle`、`SchemaHash`、`ColumnDescriptor`、`CodecProfile`、`Codec`、`ColumnChoice`、`ColumnPlan`、`SampleStats`、`FrameConfig`、`FramePlan`、`SdkError`、`ErrorContext` |
| staging | `StreamWriter`、`StreamConfig`、`FrameObserver`、`FrameMeta`、`fetch_frames`、`fetch_frames_with_retry`、`parse_frames_response`、`FramesRequest`、`FramesHttpRequest`、`FramesHttpResponse`、`FramesRetrier`、`FramesFetchError`、`FrameStream`、`WireFrame`、`RetryPolicy`、`RetryLedger`、`RetryState`、`frame_key`、`is_retryable` |

`lib.rs` 未重导出但模块内可见：`DEFAULT_FRAME_ROWS = 2000`、`MIN_FRAME_ROWS = 500`、`MAX_FRAME_ROWS = 4000`（`speed_stream::frames`）、`DEFAULT_PER_FRAME_RETRIES = 1`、`DEFAULT_TOTAL_RETRIES = 3`（已重导出）。

### 0.2 TS 包 `@speedteam/stream-client`

| 稳定级别 | 入口 |
| --- | --- |
| 计划稳定 | `./generated`（wire 静态信封类型）、`SUPPORTED_SCHEMA_VERSIONS` 的取值 |
| 0.x 可能破坏 | `createStreamClient`、`ClientConfig`、`ERROR_CATALOG`、`SdkError`、`toSdkError`、`loadSchema`、`getSchemaCache`、`schemaFromReady`、`CachedSchema` |
| staging | `StreamSession` / `StreamClient` / `OpenOptions`、`createArrowDecoder`、`retryState`、`onDegrade`、`onDecodeDegraded`、`fetchFramesPage` / `parseFramesResponse` / `FrameStreamParser`、`RetryBudget`、`PrefetchController` / `FrameWindow`（SDK 内部使用，不对外配置）、`ColumnView` / `DecodedFrame` / `FrameResult` |

## 1. 帧头与前缀（Rust）

### `FrameHeader`

```rust
pub struct FrameHeader {
    pub magic: [u8; 4],        // 恒为 b"STRM"
    pub version: u16,          // 恒为 1
    pub frame_type: FrameType,
    pub frame_index: u64,
    pub row_offset: u64,
    pub row_count: u32,
    pub payload_len: u32,      // 含 12 B 前缀
    pub crc32: u32,            // 覆盖「前缀 + zstd body」
}
impl FrameHeader {
    pub const fn new(frame_type: FrameType, payload_len: u32, crc32: u32) -> Self;
    pub const fn data(frame_index: u64, row_offset: u64, row_count: u32, payload_len: u32, crc32: u32) -> Self;
    pub fn encode(&self, out: &mut [u8; FRAME_HEADER_LEN]) -> Result<(), SdkError>;
    pub fn decode(bytes: &[u8]) -> Result<Self, SdkError>;
    pub fn verify_payload(&self, payload: &[u8]) -> Result<(), SdkError>;
    pub const fn total_len(&self) -> usize;              // 36 + payload_len
    pub fn raw_frame_type(bytes: &[u8]) -> Result<u16, SdkError>;
    pub fn classify_wire(bytes: &[u8]) -> Result<WireFrameClass, SdkError>;
}
```

- 默认值：`new()` / `data()` 把 `magic` 固定为 `STRM`、`version` 固定为 `1`，其余字段用调用方传入值。
- 错误码：`SCS-FRAME-001`（magic 非 `STRM`）、`SCS-FRAME-002`（version 不支持）、`SCS-FRAME-003`（`frame_type = 0` 非法；`>= 6` 保留类型走 `WireFrameClass::Reserved` 不算错误）、`SCS-FRAME-004`（长度不足、`verify_payload` 长度不符）、`SCS-FRAME-005`（CRC32 不符）。

### `FrameType`

```rust
pub enum FrameType { Schema = 1, Data = 2, Heartbeat = 3, Error = 4, End = 5 }
impl FrameType {
    pub const fn as_u16(self) -> u16;
    pub const fn from_u16(raw: u16) -> Option<Self>;
    pub const fn as_str(self) -> &'static str;   // "SCHEMA" / "DATA" / "HEARTBEAT" / "ERROR" / "END"
}
```

错误码：`from_u16` 对 `0` 与 `>= 6` 返回 `None`（由调用方决定是否报 `SCS-FRAME-003` 或跳过）。

### `PayloadPrefix`

```rust
pub struct PayloadPrefix { pub schema_hash: SchemaHash, pub uncompressed_len: u32 }
impl PayloadPrefix {
    pub const fn new(schema_hash: SchemaHash, uncompressed_len: u32) -> Self;
    pub const fn meta(self) -> u32;                       // uncompressed_len 的别名
    pub fn encode(&self) -> [u8; PAYLOAD_PREFIX_LEN];      // 12 B
    pub fn decode(bytes: &[u8]) -> Result<Self, SdkError>;
}
```

- 默认值：无（必须显式给 `schema_hash` 与 `uncompressed_len`）。
- 错误码：`SCS-FRAME-004`（不足 12 B）。

### 常量

| 常量 | 值 | 说明 |
| --- | --- | --- |
| `MAGIC_BYTES` | `*b"STRM"` | 逐字节比较 |
| `PROTOCOL_VERSION` | `1` | 帧格式版本 |
| `FRAME_HEADER_LEN` | `36` | 帧头长度 |
| `PAYLOAD_PREFIX_LEN` | `12` | 8 B hash + 4 B `uncompressed_len` |

## 2. Schema（Rust）

### `SchemaHandle`

```rust
impl SchemaHandle {
    pub fn from_ipc(bytes: &[u8]) -> Result<Self, SdkError>;      // 解析 SCHEMA 载荷里的 schema message
    pub fn from_schema(schema: SchemaRef) -> Result<Self, SdkError>;
    pub fn from_physical_schema(schema: SchemaRef) -> Result<Self, SdkError>; // 同 from_schema
    pub fn schema(&self) -> &SchemaRef;
    pub fn schema_message(&self) -> &[u8];
    pub fn schema_hash(&self) -> SchemaHash;
    pub fn schema_version(&self) -> u32;
    pub fn codec_profile_version(&self) -> u16;
    pub fn columns(&self) -> &[ColumnDescriptor];
    pub fn column(&self, name: &str) -> Option<&ColumnDescriptor>;
}
```

- 默认值：无；`from_schema` 会写入 `schema_version` / `codec_profile_version` / 列级 `codec` metadata 后再算 hash。
- 错误码：`SCS-SCHEMA-002`（IPC 解析失败）、`SCS-SCHEMA-003`（`schema_version` 不是 1）、`SCS-SCHEMA-004`（`codec_profile_version` 或 `CodecId` 不支持，含保留值 `rle = 4`；错误对象带 `codec_id` / `codec_profile_version`）、`SCS-SCHEMA-005`（列描述非法 / 缺 metadata）。

### `ColumnDescriptor`

```rust
pub struct ColumnDescriptor {
    pub ordinal: u16,
    pub name: String,
    pub arrow_type: DataType,
    pub logical_type: LogicalType,   // dictionary 取 value type
    pub nullable: bool,
    pub codec: Codec,
    pub dictionary_ndv: Option<u64>, // 默认 None（stats 可选，不下发）
}
```

错误码：无（构造期已在 `SchemaHandle` 校验）。

### `SchemaHash`

`pub struct SchemaHash(pub u64)`（`speedteam_protocol::SchemaHash` 的再导出）。方法：`to_hex()`（补零 16 位）、`FromStr` 接受带 `0x` / 不补零的十六进制。不解析语义，只做相等比较。

## 3. codec 与分帧（Rust）

### `CodecProfile`

```rust
pub struct CodecProfile { pub version: u16 }
impl Default for CodecProfile { /* = Self::v2() */ }
impl CodecProfile {
    pub const fn v2() -> Self;                                     // version = CODEC_PROFILE_VERSION = 3
    pub fn plan(&self, schema: &SchemaHandle, sample: &SampleStats) -> ColumnPlan;
    pub fn plan_record_batch(&self, batch: &RecordBatch) -> Result<WireProfile, SdkError>;
    pub fn wire_profile(&self, batch: &RecordBatch) -> Result<WireProfile, SdkError>;
}
```

- 默认值：`CodecProfile::default() == CodecProfile::v2()`，`version == 3`（历史命名保留为 `v2()`，实际是 profile v3）。
- 错误码：`plan_record_batch` 透传协议层错误 → `SCS-SCHEMA-005` / `SCS-DECODE-002`；`StreamWriter` 构造时若 `version != 3` 抛 `SCS-SCHEMA-003`（**实现差异**，契约要求 `SCS-SCHEMA-004`）。

### `Codec` / `SampleStats` / `ColumnPlan`

```rust
pub enum Codec { Plain, Dictionary, Delta }
impl Codec {
    pub const fn as_str(self) -> &'static str;                 // "plain" / "dictionary" / "delta"
    pub fn from_id(id: CodecId) -> Result<Self, SdkError>;
    pub fn from_wire_id(raw: u8) -> Result<Self, SdkError>;
    pub const fn to_id(self) -> CodecId;
}
pub struct SampleStats { pub rows: u32, pub ndv_ratio: Vec<f64>, pub monotonic_ratio: Vec<f64>, pub run_ratio: Vec<f64> }
pub struct ColumnChoice { pub ordinal: u16, pub codec: Codec, pub rule: RuleId }
pub struct ColumnPlan { pub columns: Vec<ColumnChoice> }
impl ColumnPlan { pub fn into_codec_profile(self) -> WireProfile; }
```

- 默认值：`SampleStats::default()` 全 0（`run_ratio` 只展示，不参与决策）。
- 错误码：`from_id` / `from_wire_id` 对 `rle(4)` 与未知值抛 `SCS-SCHEMA-004`，**不静默按 plain 处理**。

### `FrameConfig` / `FramePlan`

```rust
pub struct FrameConfig {
    pub first_frame_rows: u32,               // 默认 1_000
    pub steady_rows: u32,                    // 默认 2_000（契约默认 4_000，见 VERSIONING §6）
    pub min_rows: u32,                       // 默认 500
    pub max_rows: u32,                       // 默认 4_000
    pub target_bytes: RangeInclusive<u32>,    // 默认 256 KiB..=512 KiB
}
impl FrameConfig {
    pub fn plan(&self, estimated_row_bytes: u32, is_first: bool) -> Result<FramePlan, SdkError>;
}
pub struct FramePlan { pub rows: u32, pub estimated_bytes: u32 }
```

- 默认值：见上；`plan()` 返回 `Result`（契约 §2.4 写的是直接返回 `FramePlan`，**实现差异**）。
- 算法：首帧取 `first_frame_rows`；稳态从 `steady_rows` 起「超 `target_bytes` 上限对半减、低于 128 KiB 翻倍」，最后夹紧 `[min_rows, max_rows]`。
- 错误码：`SCS-FRAME-007`（配置非法：`min_rows = 0`、`min > max`、`first/steady` 越界、`target_bytes` 空、`estimated_row_bytes = 0`）。

## 4. 写端（Rust）

### `StreamWriter`

```rust
pub struct StreamWriter<W: AsyncWrite + Unpin> { /* … */ }
impl<W: AsyncWrite + Unpin> StreamWriter<W> {
    pub async fn new(
        inner: W,
        schema: SchemaHandle,
        config: StreamConfig,
        profile: speedteam_protocol::CodecProfile,   // 第 4 个参数（契约写 3 个，实现差异）
    ) -> Result<Self, SdkError>;
    pub fn set_observer(&mut self, observer: Arc<dyn FrameObserver>);
    pub fn schema(&self) -> &SchemaHandle;
    pub fn frame_index(&self) -> u64;
    pub fn frames_sent(&self) -> u64;
    pub fn rows_sent(&self) -> u64;
    pub fn into_inner(self) -> W;
    pub async fn write_schema(&mut self) -> Result<(), SdkError>;
    pub async fn write_batch(&mut self, batch: &RecordBatch) -> Result<FrameMeta, SdkError>;
    pub async fn heartbeat(&mut self) -> Result<(), SdkError>;
    pub async fn heartbeat_if_idle(&mut self) -> Result<bool, SdkError>;
    pub async fn finish(&mut self) -> Result<(), SdkError>;              // END(complete)
    pub async fn finish_with(&mut self, reason: EndReason) -> Result<(), SdkError>;
}
```

- 默认值（来自 `StreamConfig::default()`）：`FrameConfig::default()`、`CodecProfile::v2()`、`zstd_level = 6`、`queue_depth = 4`（仅配置值，SDK 不缓存帧）、`heartbeat_interval = 10 s`。
- 顺序：`write_schema()` 必须先调用；`write_batch()` 可多次；`finish()` / `finish_with()` 收尾。
- Zstd 级别：写 DATA 时按帧号切档 —— **前 3 帧 L6、第 4 帧起 L19**（`zstd_level_for_frame`，**实现差异**：契约 v1.0.1 是稳态 L6、分级默认关闭）。
- 错误码：`SCS-SCHEMA-003`（`config.profile.version` 或 `profile.version` 不是 3、`zstd_level` 不是 6/19）、`SCS-SCHEMA-005`（`profile.decisions` 数与列数不一致）、`SCS-FRAME-006`（未写 SCHEMA 就写 DATA、重复写 SCHEMA、已 finish 后继续写）、`SCS-FRAME-007`（`row_count = 0` 或 `> max_rows`）、`SCS-NET-005`（底层 `write_all` / `flush` 失败）。
- 观测：`set_observer` 后每帧回调 `FrameMeta`；心跳回调 `on_heartbeat`；`queue_wait_ms` 目前恒为 0（SDK 内部无队列）。

## 5. `/frames` 分页通道（Rust）

### `fetch_frames`

```rust
pub async fn fetch_frames<F, Fut>(request: FramesRequest, transport: F)
    -> Result<FrameStream, SdkError>
where F: FnOnce(FramesHttpRequest) -> Fut,
      Fut: Future<Output = Result<FramesHttpResponse, SdkError>>;
```

- 默认值：`FramesRequest::new(base_url, dataset, offset)` 的 `frame_rows = DEFAULT_FRAME_ROWS = 2_000`、`cached_schema_hash = None`。
- 行为：拼 `{base}/api/v2/datasets/{dataset}/frames?offset=&frame_rows=`（dataset 做最小百分号编码）；请求头 `Accept: application/vnd.speedteam.arrow-stream;v=1`，可选 `X-Speedteam-Schema-Hash`（16 位小写 hex）。
- 错误码：`SCS-FRAME-007`（`frame_rows` 越界 `[500, 4000]` 或 dataset 非法）、`SCS-NET-002`（非 2xx，附 `http_status`）、以及 `parse_frames_response` 的全部错误。

### `FramesRequest` / `FramesHttpRequest` / `FramesHttpResponse`

```rust
pub struct FramesRequest { pub base_url: String, pub dataset: String, pub offset: u64, pub frame_rows: u32, pub cached_schema_hash: Option<SchemaHash> }
impl FramesRequest { pub fn new(base_url, dataset, offset) -> Self;
                    pub fn with_frame_rows(self, frame_rows: u32) -> Self;
                    pub fn with_cached_schema_hash(self, hash: Option<SchemaHash>) -> Self;
                    pub fn url(&self) -> Result<String, SdkError>;
                    pub fn headers(&self) -> Vec<(String, String)>; }
pub struct FramesHttpRequest { pub url: String, pub headers: Vec<(String, String)> }
pub struct FramesHttpResponse { pub status: u16, pub body: Vec<u8> }
```

错误码：`url()` 抛 `SCS-FRAME-007`（行数越界 / dataset 含非法字符）。

### `parse_frames_response`

```rust
pub fn parse_frames_response(bytes: &[u8], cached_schema_hash: Option<SchemaHash>)
    -> Result<FrameStream, SdkError>;
```

`FrameStream { schema: Option<SchemaHandle>, frames: Vec<WireFrame>, end: Option<EndBody>, rows_total: Option<u64> }`，`WireFrame { header: FrameHeader, body: Vec<u8> }`。

- 默认值：`cached_schema_hash = None` 时不做 hash 比对。
- 错误码：`SCS-FRAME-004/005`（截断 / CRC）、`SCS-FRAME-006`（DATA 多于 1 个、`frame_index` 不连续、SCHEMA 多于 1 个、END 多于 1 个）、`SCS-FRAME-007`（DATA 帧 `row_count = 0`）、`SCS-SCHEMA-001`（DATA 前缀 hash 与缓存不符）、`SCS-SCHEMA-002`（SCHEMA 解析失败）、`SCS-DECODE-002`（ERROR 帧 JSON 解析失败）、`SCS-SRV-001/002/003`（ERROR 帧 wire 码映射）、`SCS-FRAME-004`（既无 DATA 也无 END）。

### `FramesRetrier` / `fetch_frames_with_retry`

```rust
pub struct FramesRetrier { /* ledger */ }
impl FramesRetrier {
    pub fn new(policy: RetryPolicy) -> Self;
    pub fn state(&self) -> RetryState;
    pub async fn fetch<F, Fut>(&mut self, request: &FramesRequest, transport: F) -> Result<FrameStream, FramesFetchError>;
}
pub async fn fetch_frames_with_retry<F, Fut>(request: FramesRequest, transport: F, policy: RetryPolicy)
    -> Result<FrameStream, FramesFetchError>;
pub struct FramesFetchError { pub error: SdkError, pub state: RetryState, pub degraded: bool }
```

- 默认值：`RetryPolicy::default() == RetryPolicy::new(1, 3)`（每帧 1 次、整表 3 次）。
- 行为：跨页复用同一账本；不可重试错误立即返回（`degraded = false`）；预算耗尽时 `degraded = true`，调用方据此进入 JSON 降级状态（SDK 不请求 `/api/v1`）。
- 错误码：`error` 字段同上；另在 URL 构造失败时返回 `SCS-FRAME-007` 且 `degraded = false`。

### `RetryPolicy` / `RetryLedger` / `RetryState` / `frame_key` / `is_retryable`

```rust
pub struct RetryPolicy { pub per_frame: u32, pub total: u32 }   // 默认 1 / 3
pub struct RetryState { pub frame_attempts: BTreeMap<String, u32>, pub global_retries: u32, pub total: u32 }
pub struct RetryLedger { /* … */ }
impl RetryLedger {
    pub fn new(policy: RetryPolicy) -> Self;
    pub fn policy(&self) -> RetryPolicy;
    pub fn global_retries(&self) -> u32;
    pub fn remaining(&self) -> u32;
    pub fn exhausted(&self) -> bool;
    pub fn can_retry(&self, frame_key: &str) -> bool;
    pub fn record_retry(&mut self, frame_key: &str) -> bool;
    pub fn state(&self) -> RetryState;
}
pub fn is_retryable(error: &SdkError) -> bool;
pub fn frame_key(schema_hash: Option<u64>, row_offset: u64, row_count: u64) -> String; // "{hash:016x}:{offset}:{count}"
```

错误码：无（纯状态机；`is_retryable` 复用 `SdkError::should_retry()`）。

## 6. 错误对象（Rust）

### `SdkError`

```rust
pub struct SdkError {
    pub code: ErrorCode,
    pub layer: ErrorLayer,
    pub retryable: bool,
    pub context: ErrorContext,       // frame_index / row_offset / row_count / http_status / schema_version
    pub detail: String,
    pub codec_id: Option<u8>,                // SCS-SCHEMA-004 必填
    pub codec_profile_version: Option<u16>,  // SCS-SCHEMA-004 必填
}
impl SdkError {
    pub fn new(code: ErrorCode, detail: impl Into<String>) -> Self;
    pub fn with_context(self, context: ErrorContext) -> Self;
    pub fn with_codec_profile(self, codec_id: u8, version: u16) -> Self;
    pub fn codec_profile_unsupported(detail, codec_id: Option<u8>, version: Option<u16>) -> Self;
    pub fn user_message(&self) -> &'static str;
    pub fn http_status(&self) -> Option<u16>;
    pub fn should_retry(&self) -> bool;
    pub fn from_protocol(error: ProtocolError, context: ErrorContext) -> Self;
    pub fn from_wire(code: WireErrorCode, message: impl Into<String>) -> Self;
}
```

- 默认值：`ErrorContext::default()` 全 `None`；`retryable` 由 `ErrorCode::retryable()` 决定（仅 6 个码为 `true`：`SCS-FRAME-004/005`、`SCS-DECODE-001`、`SCS-NET-001/002/005`）。
- 说明：`should_retry()` 在 `SCS-NET-002` 上还要求 `http_status` 为空或 ≥ 500（4xx 不重试）。

### `ErrorCode` / `ErrorLayer`

30 个枚举值，逐条见 [ERROR-CODES](ERROR-CODES.md)。`ErrorLayer` = `Schema / Frame / Decode / Network / Fallback / Server`，`ErrorLayer::prefix()` 返回 `SCS-*` 前缀。

## 7. 观测（Rust）

```rust
pub struct FrameMeta { pub frame_index: u64, pub row_count: u32, pub row_offset: u64,
                       pub compressed_bytes: u32, pub uncompressed_bytes: u32,
                       pub encode_ms: f64, pub queue_wait_ms: f64 }
pub trait FrameObserver: Send + Sync {
    fn on_frame(&self, meta: &FrameMeta);
    fn on_heartbeat(&self, at: Instant);
    fn on_backpressure(&self, waited: Duration, queued: usize);
}
```

- 默认值：不安装任何 observer（SDK 也不安装全局 tracing subscriber）。
- 错误码：无。`on_backpressure` 目前不会被调用（SDK 内部无队列）。

## 8. 线程安全与所有权（Rust）

- `FrameHeader` / `FrameType` / `PayloadPrefix` / `FramePlan` / `FrameMeta` 均为 `Copy`，可自由复制。
- `SchemaHandle` / `SdkError` 是 `Clone` 值类型；`SdkError` 非 `std::error::Error` 实现依赖 `thiserror`，可直接 `?` 上抛。
- `StreamWriter<W>` 独占 `W`（`W: AsyncWrite + Unpin`），**不允许并发调用**：`&mut self` 保证串行；`Vec<u8>`、`&mut Vec<u8>`、`tokio::io::DuplexStream`、`TcpStream` 都是合法出口。
- `FramesRetrier` 需要 `&mut self`，一个会话一个实例，跨页共享账本；不要多线程共享同一实例。
- `FrameObserver` 需 `Send + Sync`，通过 `Arc<dyn FrameObserver>` 注入，回调在写端线程执行，实现里不要阻塞。

## 9. TS：`createStreamClient` 与 `ClientConfig`

```ts
export function createStreamClient(config?: Partial<ClientConfig>): StreamClient;
```

| 字段 | 类型 | 默认值 | 说明 |
| --- | --- | --- | --- |
| `baseUrl` | `string` | `''`（同源） | 末尾 `/` 会被去掉；分域部署需自行处理 CORS |
| `firstFrameTimeoutMs` | `number` | `5000` | 超时抛 `SCS-NET-004` 并切分页，**不占**重试预算 |
| `fallback` | `'auto' \| 'paged' \| 'json' \| 'none'` | `'auto'` | `'none'` 时流不可用直接失败（`SCS-FALLBACK-004`） |
| `retry.perFrame` | `number` | `1` | 单帧重试次数（共 2 次尝试） |
| `retry.total` | `number` | `3` | 整表会话共享预算 |
| `retry.backoffMs` | `number` | `300` | 重试退避基数 |
| `retry.jitter` | `boolean` | `true` | 退避抖动 |
| `decoder.worker` | `boolean` | `true` | `false` 仅调试，不满足 55 FPS |
| `decoder.workerUrl` | `string` | 无（用 `new URL('./decoder.worker.ts', import.meta.url)`） | 自托管 Worker chunk |
| `frameBudgetBytes` | `number` | `128 * 1024 * 1024` | 帧窗口内存预算，超出先释放不可见帧 |
| `onDegrade` | `(signal: DegradeSignal) => void` | 无 | 预算耗尽、进入 `mode === 'json'` 时触发 |
| `onDecodeDegraded` | `(info: DecodeDegradedInfo) => void` | 无 | Worker → 主线程解码时触发（`SCS-DECODE-004`） |

- 校验错误：`SCS-FRAME-007`（`retry` 字段为负、`firstFrameTimeoutMs <= 0`、`frameBudgetBytes <= 0`）。
- **没有** `onEvent` / `StreamEvent`：契约 §4.1 的事件模型未实现，观察点只有 `onDegrade` / `onDecodeDegraded` 与 `session.retryState`（实现差异）。

## 10. TS：`client.open`

```ts
open(dataset: string, options?: OpenOptions): Promise<StreamSession>;
```

| 选项 | 类型 | 默认值 | 说明 |
| --- | --- | --- | --- |
| `columns` | `string[]` | 全部列 | 只消费指定列；不存在的列被忽略 |
| `offset` | `number` | `0` | 起始绝对行号，`/stream` 查询参数名为 `from` |
| `signal` | `AbortSignal` | 无 | 取消后抛 `SCS-NET-006` |
| `mode` | `'auto' \| 'stream' \| 'paged'` | `'auto'` | 强制走某条通道 |
| `decoder` | `ArrowDecoder` | 由 `createArrowDecoder` 创建 | 注入自定义解码器 |

- 错误码：`SCS-NET-001`（连接失败）、`SCS-NET-002`（非 2xx，含 409 → `SCS-SCHEMA-003` 的 HTTP 形态见 [ERROR-CODES](ERROR-CODES.md)）、`SCS-NET-003`（`Content-Type` 不符）、`SCS-SCHEMA-002/003/004`、`SCS-FRAME-001..007`。
- 注意：SDK **不会**自动附加 `max_schema_version`，开流前 409 的协商需要网关/调用方完成。

## 11. TS：`StreamSession`

```ts
interface StreamSession {
  readonly schema: CachedSchema;
  readonly mode: 'stream' | 'paged' | 'json';
  readonly retryState: RetryState;
  readonly degraded: boolean;
  readonly degradeSignal: DegradeSignal | null;
  readonly decodeDegraded: DecodeDegradedInfo | null;
  readonly switchReason: SdkError | null;
  next(): Promise<FrameResult | null>;
  frames(): AsyncIterable<DecodedFrame>;
  abort(reason?: string): void;
  retry(options?: { fromRow?: number; mode?: 'auto' | 'paged' }): Promise<void>;
  close(): void;
}
```

| 成员 | 默认行为 | 错误码 |
| --- | --- | --- |
| `schema` | 首帧到达时填充（`schemaHash` 不补零） | `SCS-SCHEMA-002/003` |
| `mode` | `'stream'`；切分页后 `'paged'`；预算耗尽后 `'json'` | — |
| `retryState` | `{ frameAttempts: {}, globalRetries: 0, total: 3, exhausted: false }` | — |
| `degraded` / `degradeSignal` | `false` / `null` | — |
| `decodeDegraded` | `null`；Worker 不可用时带 `{ code: 'SCS-DECODE-004', reason, environment }` | `SCS-DECODE-004` |
| `switchReason` | `null`；切分页时是触发错误（首帧超时为 `SCS-NET-004`） | `SCS-NET-004` |
| `next()` | 取下一帧；响应结束返回 `null` | 见下 |
| `frames()` | `for await` 版本，到 END 自动结束 | 同上 |
| `abort(reason?)` | 立即结束，不重试、不占预算；之后 `next()` 返回 `null` | 传输层被 `signal` 中断时抛 `SCS-NET-006` |
| `retry({ fromRow?, mode? })` | 重建当前会话（默认从当前行继续） | 同 `open` |
| `close()` | 释放流与解码器；可重复调用 | — |

`next()` 可能抛：`SCS-NET-001/002/003/004/005/006`、`SCS-FRAME-001..007`、`SCS-DECODE-001/002/003/004/005`、`SCS-SCHEMA-001..005`、`SCS-SRV-001..003`、`SCS-FALLBACK-001..004`。

## 12. TS：数据类型

```ts
interface FrameResult {
  header?: FrameWireHeader;
  frame: DecodedFrame;
  meta: { compressedBytes: number; decompressMs: number; decodeMs: number };
}
interface DecodedFrame {
  frameKey: string;      // `${schemaHash}:${rowOffset}:${rowCount}`
  frameIndex: number;
  rowOffset: number;
  rowCount: number;
  columns: ColumnView[];
  schemaHash: string;    // 8 B hash 的十六进制
}
interface ColumnView {
  name: string;
  logicalType: LogicalType;
  typeMeta?: LogicalTypeMeta;
  codec: 'plain' | 'dictionary' | 'delta';
  values: Int8Array | Int16Array | Int32Array | BigInt64Array | Uint8Array | Uint16Array
        | Uint32Array | BigUint64Array | Float32Array | Float64Array | Uint8Array[] | null;
  utf8?: { offsets: Int32Array; bytes: Uint8Array };   // 长度 = 行数 + 1
  raw?: { buffers: ArrayBuffer[]; validity?: ArrayBuffer };
  validity?: Uint8Array | null;                        // 1 = 有效，0 = null
}
interface SchemaReadyColumn {
  index: number; name: string; codec: 'plain' | 'dictionary' | 'delta';
  rule?: 'r1' | 'r2' | 'r3' | 'r4'; logicalType: LogicalType;
  typeMeta?: LogicalTypeMeta;
  stats?: { ndvRatio: number; monotonicRatio: number; runRatio: number; sampleRows: number };
}
interface CachedSchema { schemaVersion: number; schemaHash: string; columns: ReadonlyArray<SchemaReadyColumn> }
```

- 默认值：`validity` 为 `null` 表示整列非空；`utf8` 仅 Utf8 / dictionary&lt;Utf8&gt; 列存在；`raw` 仅 decimal / float16 / binary 等未展开列存在。
- 错误码：无（数据结构本身不抛）。
- **导入路径**：`ColumnView` 的类型定义在 `@speedteam/protocol-ts`，`@speedteam/stream-client` 只通过 `DecodedFrame.columns` 暴露它。需要显式类型时用 `import type { ColumnView } from '@speedteam/protocol-ts'`，或 `type ColumnView = DecodedFrame['columns'][number]`（少引一个包，示例页面用的是后者）。

## 13. TS：解码器

```ts
export function createArrowDecoder(options?: { worker?: boolean; workerUrl?: string }): ArrowDecoder;
interface ArrowDecoder {
  readonly kind: 'worker' | 'inline';
  readonly degraded: DecodeDegradedInfo | null;
  setHandlers(handlers: DecoderHandlers): void;
  push(frame: StreamFrame): void;
  reset(): void;
  keepSchema(keep: boolean): void;
  dispose(): void;
}
interface DecodeDegradedInfo {
  code: 'SCS-DECODE-004';
  reason: string;
  environment: { userAgent: string; hardwareConcurrency: number; deviceMemory: number | null;
                 crossOriginIsolated: boolean; workerUrl: string | null };
}
```

- 默认值：`worker = true`；`workerUrl` 缺省用 `new URL('./decoder.worker.ts', import.meta.url)`。
- 错误码：Worker 创建失败 / 环境无 `Worker` → `inline` + `SCS-DECODE-004`（会话继续，不抛）；主线程解码失败 → `SCS-DECODE-002`。

## 14. TS：schema 工具

```ts
export const SUPPORTED_SCHEMA_VERSIONS: readonly number[];   // [1]
export interface LoadSchemaInput { schemaBytes: ArrayBuffer; schemaHash: string; cache?: SchemaCache }
export function loadSchema(input: LoadSchemaInput): Promise<CachedSchema>;
export function getSchemaCache(): SchemaCache;               // 进程级 LRU（容量 8）
export function schemaFromReady(event: { schemaHash: string; schemaVersion: number; columns: ReadonlyArray<SchemaReadyColumn> }): CachedSchema;
interface SchemaCache { get(hash: string): CachedSchema | undefined; set(s: CachedSchema): void; clear(): void; readonly size: number }
```

- 默认值：`cache` 缺省为 `getSchemaCache()`；`SUPPORTED_SCHEMA_VERSIONS = [1]`。
- 错误码：`SCS-SCHEMA-002`（IPC 解析失败）、`SCS-SCHEMA-003`（版本不在支持集；不写缓存）。
- **实现差异**：`loadSchema()` 在解析到 `CODEC_PROFILE_UNSUPPORTED` 时映射为 `SCS-SCHEMA-003`，而目录语义应为 `SCS-SCHEMA-004`；会话主链路走 Worker 的 `onError`（`fromWireCode`）仍得到 `SCS-SCHEMA-004`。

## 15. TS：错误工具

```ts
export const ERROR_CATALOG: Record<SdkErrorCode, { layer: ErrorLayer; retryable: boolean; userMessage: string; recovery: 'retry' | 'degrade' | 'rebuild' | 'release' | 'none' }>;
export function catalogSize(): number;                       // 30
export function isSdkErrorCode(value: string): value is SdkErrorCode;
export function fromWireCode(code: string, message: string, context?: SdkErrorContext): SdkError;
export function toSdkError(error: unknown): SdkError;
export class SdkError extends Error {
  readonly code: SdkErrorCode; readonly layer: ErrorLayer; readonly retryable: boolean;
  readonly context: SdkErrorContext; readonly codecId?: CodecId; readonly codecProfileVersion?: number;
  get userMessage(): string;
}
```

- 默认值：`catalogSize() === 30`；`toSdkError` 对非 `SdkError` 兜底为 `SCS-FALLBACK-003`（`AbortError` 例外，映射 `SCS-NET-006`）。
- 错误码：`ERROR_CATALOG` 是纯数据，不抛；`fromWireCode` 命中映射表时返回对应 `SCS-*`（`SCS-SCHEMA-004` 会从 detail 里补 `codecId` / `codecProfileVersion`，`SCS-SRV-*` 会补 `wireCode`），`HTTP_*` 前缀返回 `SCS-NET-002`，其余未知码返回 `SCS-FALLBACK-003`。

## 16. TS：`/frames` 单独使用

```ts
export const FRAMES_ACCEPT = 'application/vnd.speedteam.arrow-stream;v=1';
export function fetchFramesPage(request: {
  baseUrl: string; dataset: string; offset: number; frameRows: number;
  cachedSchemaHash?: string | null; signal?: AbortSignal;
}): Promise<{ frames: StreamFrame[]; dataFrames: number; rows: number; rowsTotal: number | null; rowOffset: number | null }>;
export function parseFramesResponse(bytes: Uint8Array): { frames: StreamFrame[]; dataFrames: number; rows: number; headers: FrameWireHeader[] };
export class FrameStreamParser { push(chunk: Uint8Array): StreamFrame[] }
```

- 默认值：无（`frameRows` 必填，`[500, 4000]`）；模块级并发上限 **3**，超出排队。
- 错误码：`SCS-FRAME-007`（`frameRows` 非整数或越界、`offset` 为负）、`SCS-NET-001`（网络异常）、`SCS-NET-002`（非 2xx，错误体里的 wire 码会被映射）、`SCS-NET-006`（`signal` 已取消）、`SCS-FRAME-004/006`（响应里既无 DATA 也无 END、DATA 多于 1 个）。

## 17. TS：`generated` 与内部能力

- `./generated`：由 `crates/protocol` 的 `ts-rs` 导出、构建期生成、CI diff 校验，**禁止手改**；`export * from './generated.ts'`。
- `RetryBudget`、`PrefetchController`、`FrameWindow`、`DEFAULT_FRAME_BUDGET_BYTES`、`PREFETCH_FRAMES_NORMAL/FAST`、`WINDOW_RADIUS`、`MAX_RETAINED_FRAMES`、`FAST_SCROLL_SCREENS_PER_SECOND`、`estimateScreensPerSecond` 属于 staging 导出：**预取 2/3 帧与 ±3 窗口由 SDK 内部使用，接入方不需要也不应该配置**。

## 18. 公共 API 边界

- 不返回 Arrow 对象：只出 `ColumnView` / typed array / `utf8` 视图；`apache-arrow` 与 `fzstd` 是 SDK 的直接依赖，锁精确版本，不设 peer。
- 不提供 UI：不弹 toast / 弹窗、不操作 DOM、不含组件与样式；错误展示由业务实现。
- `worker: false` 仅供调试，不满足 55 FPS 指标。
- 每个错误的 `code / layer / retryable / userMessage / recovery` 以 `ERROR_CATALOG` 为唯一真源，与 [ERROR-CODES](ERROR-CODES.md) 条目数一致（30）。

# Concepts：schema、帧、codec 与降级为什么这样设计

> **接口冻结 v1.0.1 · 未发布（源码接入）**
> 代码基线 `main` @ `852508e`。本文每个结论都对应 [契约](reference/SDK需求与接口契约_v1.0.1.md) 的小节；实现与契约不一致处单独标注「实现差异」，完整清单在 [VERSIONING](VERSIONING.md) §6。

## 0. 链路总图

```text
HTTP /stream (chunked)  ─┐
                         ├─→ 解帧（36 B 帧头 + 12 B 前缀 + CRC32）→ 解压（zstd）→ 解码（Arrow IPC / 字典 / delta）
HTTP /frames (单帧)     ─┘        │                    │                    │
                                  │                    │                    └─ 失败：SCS-DECODE-001/002/003/005
                                  │                    └─ 失败：SCS-DECODE-001
                                  └─ 失败：SCS-FRAME-001/002/003/004/005/006/007
                                                        ↓
                                              ColumnView（typed array / utf8 视图）
                                                        ↓
                                              业务渲染（表格、图表…SDK 不管）
```

每层的失败点：**连接**（`SCS-NET-*`）、**帧结构**（`SCS-FRAME-*`）、**schema**（`SCS-SCHEMA-*`）、**解码**（`SCS-DECODE-*`）、**降级预算**（`SCS-FALLBACK-*`）、**服务端 ERROR 帧**（`SCS-SRV-*`）。

## 1. Schema

- **单一来源**：schema 只来自流首的 **SCHEMA 帧**（Arrow IPC schema message），一次会话只发一次；`/frames` 在请求头 `X-Speedteam-Schema-Hash` 命中缓存时可省略。
- **`schema_hash`**：对 schema message 做 SHA-256 取前 8 字节，按 u64 LE 使用（契约 §8.2）。客户端**只做不透明比较**，不解析、不自己拼接字符串；`SchemaHandle::schema_hash()` 与 TS 的 `session.schema.schemaHash` 是同一个值的十六进制表示。
- **`schema_version`**：整体版本号，支持集只有 `[1]`（`SUPPORTED_SCHEMA_VERSIONS`）。未知版本是**硬失败** `SCS-SCHEMA-003`，不做 N-1 双解析。
- **`ColumnDescriptor`**：列顺序即线上顺序，带 `ordinal / name / arrow_type / logical_type / nullable / codec / dictionary_ndv`。`codec` 由 schema metadata 提供，缺 metadata 或出现保留值（`rle=4`）直接拒绝。
- **运行期解析与缓存**：TS 侧 `loadSchema` + `getSchemaCache`（按 hash 缓存，LRU）；命中缓存时 `/frames` 不带 SCHEMA 帧，省一遍 IPC 解析。
- **谁扣动 `SCS-SCHEMA-004`**：未知 `CodecId`（含保留值 4）或 `codec_profile_version` 不支持时，**客户端**从 SCHEMA 元数据判定并抛 `SCS-SCHEMA-004`，字段 `codec_id` / `codec_profile_version` 来自 SDK 错误对象，**不是** wire `ErrorBody` 字段（契约 §5.2、ADR §3.6）。

## 2. 帧

帧 = **36 B 帧头** + `payload_len` 字节载荷；载荷前 12 B 是前缀。

| 字段 | 类型 | 说明 |
| --- | --- | --- |
| `magic` | `[u8; 4]` | ASCII `STRM`，逐字节比较 |
| `version` | `u16` | 帧格式版本，首期 `1` |
| `frame_type` | `u16` | `1=SCHEMA 2=DATA 3=HEARTBEAT 4=ERROR 5=END`；`>=6` 保留，校验 CRC 后跳过 |
| `frame_index` | `u64` | 从 **0** 开始，**单次响应内连续** |
| `row_offset` | `u64` | 本帧首行的绝对行号 |
| `row_count` | `u32` | 本帧行数（DATA 帧不得为 0） |
| `payload_len` | `u32` | 压缩后载荷长度，**含 12 B 前缀** |
| `crc32` | `u32` | 覆盖「12 B 前缀 + zstd body」 |

要点：

- **为什么 `frame_index` 从 0 且单次响应内连续**：`/frames` 每次响应重置为 0，DATA 必须是第一个 DATA；`/stream` 一次响应内 0,1,2… 递增。客户端用它做顺序断言（乱序 = `SCS-FRAME-006`），并作为 `frameKey` 的一部分。
- **为什么 schema 只发一次**：schema 是会话常量，重复下发既浪费字节又让 hash 校验复杂；需要时用请求头 `X-Speedteam-Schema-Hash` 表达「我已缓存」。
- **12 B 前缀**：`[8 B schema_hash u64 LE][4 B uncompressed_len u32 LE]`。DATA 帧靠前缀里的 hash 自证「用的是哪份 schema」；**帧头里没有 schema_hash**。`PayloadPrefix::meta()` 只是 `uncompressed_len` 的别名（规格草案叫 `meta`）。
- **末帧不满**：客户端**不得假设行数恒定**，一律以帧头 `row_count` 为准；首帧与稳态帧、末帧都可能不同（见 §4）。
- **`HEARTBEAT`**：无载荷，只用于空闲判活（默认 10 s 一次）；`/frames` 不发心跳，收到也不打断解析。
- **`END`**：携带 `rows_total / frames_sent / reason`（`complete` / `server_shutdown` 等）。`/frames` 越界或空数据也要以 `END(complete)` 收尾。

## 3. 编码：codec_profile v3

`codec_profile v3` 只含三项（契约 §2.3）：

1. **帧行数默认值** —— 契约写默认 4,000；**实现差异**：SDK 的 `FrameConfig::default()` 是 `steady_rows = 2_000`（见 §4）。
2. **Zstd 级别** —— 契约 v1.0.1 规定稳态 `STEADY_LEVEL = 6`，分级通道（L19）保留但**默认关闭**，启用时称「带宽受限模式」（编码 P95 116 ms、并发上限 4）。**实现差异**：SDK 写端按帧号切档，前 3 帧 L6、第 4 帧起 L19（`zstd_level_for_frame`），见 [VERSIONING](VERSIONING.md) §6。
3. **字典索引宽度自适应** —— 按基数选 `Int8 / Int16 / Int32`。

编码算法仍是三种：`dictionary / delta / plain`，由规则表判定（`r1` 高基数→plain、`r2` 低基数文本→dictionary、`r3` 白名单且单调→delta、`r4` 兜底 plain）。判据是 **NDV 比** 与 **单调比例**。

- **为什么没有 RLE**：RecordBatch 是等长数组，run 数不等于行数，RLE 与「逐行切片」的帧模型不匹配；`run_ratio` 只做展示，`rle = 4` 是保留值，遇到即 `SCS-SCHEMA-004`。
- **L19 守护线**（仅在启用带宽受限模式时适用）：走阻塞线程池、不占 async 执行器；体积 ≤65%、首屏 P50/P95 ≤600/1,000 ms、滚动 ≥55 FPS、补帧间隔 P95 ≤400 ms，任一不达标回退 L6 并记录。
- **v4 备选**：跨帧字典复用、Int32 收窄、文本前缀 delta、40%/50% 两档体积目标；触发条件是「有收益的浮点列编码」，**本期不做、不加配置项、不预留开关**。

## 4. 分帧与字节预算

契约口径（§2.4、ADR v1.5 §3.7）：首帧固定 1,000；会话帧行数**开流时一次确定、会话内固定**；默认 4,000；合法区间 `[500, 4000]` 两端含；估算按物理列宽（定宽位宽 / Utf8·Binary 采样均值 + 4 B offset / Bool 1 bit / 字典索引宽度 + 字典摊销），>1 MB 按 4,000→2,000→1,000→500 降档，<256 KB 不调整；目标 256 KB–1 MB，8 MiB 硬上限。

实现（`FrameConfig`，契约 §2.4 的代码形态）：

```rust
// crates/sdk/src/codec.rs
pub struct FrameConfig {
    pub first_frame_rows: u32,   // 默认 1_000
    pub steady_rows: u32,        // 默认 2_000（契约默认 4_000，实现差异）
    pub min_rows: u32,           // 默认 500
    pub max_rows: u32,           // 默认 4_000
    pub target_bytes: RangeInclusive<u32>,  // 默认 256 KiB..=512 KiB
}
impl FrameConfig {
    pub fn plan(&self, estimated_row_bytes: u32, is_first: bool) -> Result<FramePlan, SdkError>;
}
```

`plan()` 的算法是「超目标上限对半减、低于 128 KiB 翻倍、夹紧 `[min_rows, max_rows]`」，与契约 v0.11 起作废的旧写法同源；`FramePlan { rows, estimated_bytes }`。这也解释了为什么 **`FrameConfig` 不可直接当 4,000 行/帧用**：想要 4,000 就显式设 `steady_rows = 4_000`（示例 `/stream` 支持 `frame_rows` 参数这么做）。

`/frames` 的服务端契约是「按请求 `frame_rows` 返回单帧，默认 2,000」，与 `FrameConfig` 无关；SDK 的 TS 会话分页固定用 2,000（`frames.ts` 的 `FRAME_ROWS` 常量），单独调用 `fetchFramesPage` 才可传别的值。

`SPEEDTEAM_FRAME_ROWS`（服务端环境变量）只影响未显式传 `frame_rows` 的 `/stream` 请求，合法区间同样是 `[500, 4000]`。

## 5. 背压、预取与内存窗口

- **不做应用层 ACK**：背压由 TCP / HTTP2 流控 + 服务端有界队列承担。SDK 写端只依赖 `AsyncWrite` 的写阻塞，内部不缓存整帧（`StreamWriter` 的 `queue_depth` 只是给上层生产者的配置值）。
- **服务端队列深度**：规格 4、**实现 2**（`crates/server/src/stream/mod.rs` 的 `PRODUCER_QUEUE = 2`）；想按 4 运行需要一次服务端改动（见 [VERSIONING](VERSIONING.md) §7 待办）。
- **预取与窗口收在 SDK 内部，零配置**：常速预取 2 帧、快速滚动（>3 屏/s）预取 3 帧、内存保留当前帧 ±3 帧（最多 7 帧），帧交出后窗口外立即释放。**不对外暴露任何窗口/预取参数**，接入方无需实现，也无需配置（`PREFETCH_FRAMES_NORMAL/PREFETCH_FRAMES_FAST/WINDOW_RADIUS` 是内部常量）。
- **内存预算**：`frameBudgetBytes` 默认 128 MiB；超出先释放不可见帧，仍不足抛 `SCS-DECODE-005`（硬错误，带 `required_bytes` / `available_bytes`）。
- **网关**：需要关 buffering（`X-Accel-Buffering: no`）、空闲 60 s、心跳 10 s，否则 chunked 被攒包，首帧超时。

## 6. 降级与重试（已定稿）

```text
/stream ──(首帧 5 s 超时 SCS-NET-004 / 流内可重试错误)──→ /frames（只切一次，不占预算）
   │                                                          │
   └── 不可重试错误（4xx、SCHEMA-003/004、DECODE-005、PROTOCOL_*）→ 直接失败
                                                              ↓ 每帧 1 次 / 整表 3 次耗尽
                                                        进入 JSON 降级状态（mode='json'）
```

- **流式不重开**：流内出现可重试错误就关闭连接，从最后完整帧的 `row_offset + row_count` 续到 `/frames`，整个会话**只切一次**。
- **`/frames` 预算**：每帧最多 1 次重试（共 2 次尝试），整表会话共享 3 次；切换、`abort()`、5 s 首帧超时**不占**预算。
- **不重试清单**：4xx、`SCS-SCHEMA-003`、`SCS-SCHEMA-004`、`SCS-DECODE-005`、`SCS-SRV-001/002/003`、`SCHEMA_HASH_MISMATCH`、`PROTOCOL_*`。
- **空闲超时没有独立错误码**：客户端无法区分空闲超时与连接中断，统一按 `SCS-NET-005` 处理。
- **预算耗尽**：进入 `session.mode === 'json'`、`session.degraded === true` 并发 `onDegrade({ reason: 'retry_budget_exhausted', state, lastError })`。**实现差异**：契约的 `SCS-FALLBACK-005 + budget-exhausted` 事件在实现中没有对应码，JSON v1 兜底也未接线——SDK 不会去请求 `/api/v1`。业务要展示什么、要不要自己拉 JSON，由业务决定。
- **schema 版本不支持**：流内由客户端比对支持集检出（`SCS-SCHEMA-003`）；开流前由 HTTP **409** 表达（请求需带 `max_schema_version`，SDK **不会**自动附加，需要网关/调用方处理）。

## 7. 线程模型

- 主线程只做帧头 / 前缀解析与 DOM；**zstd 解压 + Arrow IPC 解码在独立 Worker chunk**（`ArrayBuffer` transfer，零拷贝移交）。
- 公共 API 只出 `ColumnView` 与 typed array：`Int8Array…Float64Array / BigInt64Array`、`utf8: { offsets, bytes }`、二进制列走 `raw.buffers`。**任何 Arrow 对象都不出 SDK 边界**。
- Worker 创建失败或崩溃：自动切主线程解码并发 `decode-degraded`（`SCS-DECODE-004`，带失败原因与环境信息），会话继续；降级**必须可观测**。主线程解码失败才是 `SCS-DECODE-002`。
- `worker: false` 是显式调试开关，不算降级，也**不满足 55 FPS**。

## 8. 边界

- SDK **不含 UI**：不弹 toast / 弹窗、不操作 DOM、不含组件、不含样式；错误提示、占位、重试按钮都由业务实现。
- SDK **不含数据源连接器与写入回写**：`/api/v2` 两个端点由接入方实现（最小实现见示例服务端）。
- SDK 不提供灰度开关、鉴权、多数据集配额。

## 9. 自测问答（读完应能答）

1. 帧类型 1–5 分别是什么？`frame_index` 为什么从 0 且在单次响应内连续？
2. 为什么 schema 只发一次？`schema_hash` 与 `schema_version` 各管什么？为什么 `SCS-SCHEMA-003` 与 `SCS-SCHEMA-004` 不能混用？
3. 为什么没有 RLE？`run_ratio` 有什么用？
4. 为什么不做应用层 ACK？背压靠什么？预取与 ±3 窗口为什么零配置？
5. `frame_rows` 与 `limit` 的区别？为什么客户端不能假设帧行数恒定？
6. 5 s 首帧超时、`SCS-SCHEMA-003`、`SCS-SCHEMA-004` 分别发生什么？
7. 重试定稿：流是否重开？切 `/frames` 几次？每帧几次？整表几次？哪些不重试？预算耗尽怎么表达？
8. Worker 降级为什么必须可观测？`SCS-DECODE-004` 与 `SCS-DECODE-002` 的分工？
9. `SCS-DECODE-005` 为什么是硬错误？错误对象带哪两个字节数字段？
10. 为什么没有空闲超时错误码？

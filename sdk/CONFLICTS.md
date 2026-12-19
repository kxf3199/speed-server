# SDK 首期差异与冲突清单（规格 v0.2 × ADR-0001 v1.3.1 × 现有实现）

> 对照对象：
> - `SDK需求与接口契约_草案v0.2.md`、`SDK文档骨架_草案v0.2.md`、`需求说明与功能清单.md`（v0.3）
> - 现行契约已冻结为 `SDK需求与接口契约_v1.0.md`（原 `_草案v0.12`）；下表历史结论以当时草案版本为准
> - 冻结基线：`ADR-0001-arrow-stream-table-browse.md` v1.3.1（只读）
> - 现有实现：`crates/protocol`、`crates/server`、`web/packages/protocol-ts`、`web/packages/decode-worker`、`web/apps/web`
>
> 处理原则：**wire 口径不静默修改**。凡规格与 ADR/实现冲突，一律以 ADR v1.3.1 与现有二进制行为为准；
> 规格侧的表述错误只在本文列出，需产品原型师/架构师回改规格文档。

## 0. 结论速览

| # | 项 | 规格 v0.2 | ADR v1.3.1 / 现有实现 | 判定 | 本轮处理 |
| --- | --- | --- | --- | --- | --- |
| 1 | magic 比较方式 | ASCII `STRM`，逐字节，禁止按 u32 | 同（ADR §3.1；`crates/protocol/src/frame.rs` 逐字节比较） | **一致** | 按字节校验，golden 断言 |
| 2 | 字节序 | 全小端 LE | 同（ADR 三章全局约定） | **一致** | 小端编解码 |
| 3 | 帧头长度 | 36 B | 36 B | **一致** | 36 B 定长 |
| 4 | crc32 覆盖范围 | 压缩后完整 payload（含 12 B 前缀） | 同（ADR §3.1/§3.2；`payload.rs` 对前缀+压缩体取 crc） | **一致** | 同口径 |
| 5 | schema_hash 位置/算法 | SHA-256 前 8 B，u64 LE，位于 12 B 前缀，帧头内无 | 同（ADR §3.4） | **一致** | 服务端计算，客户端不透明比较 |
| 6 | 12 B 前缀后 4 B 语义 | `meta: u32`「语义以 ADR §3.1 为准」 | ADR §3.2 明确为 `uncompressed_len`（`payload_len` 已含前缀） | **同义，措辞不精确** | 字段名用 `uncompressed_len`，另提供 `meta()` 别名；见 §1.1 |
| 7 | codec 集合 / profile | plain/dictionary/delta，不含 RLE，v2 | 同（ADR §3.5；`CodecId` 1/2/3，4 为保留值） | **一致** | 数值 4/未知值在 Rust/TS 均硬报错，不降级 plain |
| 8 | `SUPPORTED_SCHEMA_VERSIONS` | `[N]`，当前 `[1]`，不匹配 `SCS-SCHEMA-003` 硬失败 | ADR 只定义 `max_schema_version` 协商 + 409；TS 侧现无支持集常量 | **规格新增约束** | TS 包补 `SUPPORTED_SCHEMA_VERSIONS=[1]`，硬失败不降级 |
| 9 | 帧类型枚举值 | `Data=0x01, Heartbeat=0x02, Error=0x03, End=0x04, Schema=0x05` | **`1=SCHEMA,2=DATA,3=HEARTBEAT,4=ERROR,5=END`**（ADR §3.1/§4.2，现有实现同） | **冲突（wire 破坏性）** | 保持 ADR/实现；规格 §2.2 需回改；见 §1.2 |
| 10 | `frame_index` 起点 | 「从 1 开始，单调递增」 | **从 0 连续递增**（ADR §3.1/§3.3；`FrameWriter`、`/frames` 均为 0） | **冲突** | 保持 0 起；规格 §2.2 需回改；见 §1.3 |
| 11 | `/frames` 响应构成 | 「可选 SCHEMA + 1 个 DATA」；仅越界/空数据提到 END | **SCHEMA(可选) + DATA + END** 总是包含 END；hash 命中省 SCHEMA（ADR §3.9 B；`routes/frames.rs` 实现） | **规格漏写 END** | 按 ADR 实现与解析；见 §1.4 |
| 12 | `/frames` 参数 | `offset` + `frame_rows`（[500,4000]），禁止 `limit` | 同（ADR §3.9 B） | **一致** | 参数名固定 `frame_rows` |
| 13 | `/frames` 并发 | 客户端最多 3 个并发 | ADR 未给数字；服务端无状态 | **规格补充** | TS 降级通道内部限制并发 ≤3 |
| 14 | 重试预算 | 每帧 1 次（共 2 次尝试）+ 整表 3 次共享；仅五类可重试；**不做流内重试**；abort 不计；5 s 首帧不重试 | ADR v1.4（架构师确认）：流不重开、单帧 1 次、整表 3 次、耗尽转 JSON 降级；非可重试含 4xx 与协议/版本/哈希类 | **已对齐** | 按 ADR v1.4 实现，见 §1.5 |
| 15 | 服务端有界队列 | `queue_depth` 默认 **4 帧**（§2.5、§8.7） | ADR 无数字（仅 TCP 背压 §2.3）；实现 `PRODUCER_QUEUE = 2`（`crates/server/src/stream/mod.rs`） | **冲突（非 wire）** | 不改服务端；SDK 写入端默认 4 并显式标注实际为 2；见 §1.6 |
| 16 | 帧头结构是否含 magic | `FrameHeader.magic: [u8;4]` | ADR：结构体**不含** magic，encode 写、decode 校验 | **API 形态差异（wire 不变）** | SDK 结构体含 magic（恒为 `STRM`，编码前校验）；见 §1.7 |
| 17 | 错误码体系 | 对外 `SCS-SCHEMA/FRAME/DECODE/NET/FALLBACK-00x` | wire 与 ERROR 帧用 ADR `ErrorCode`（SCREAMING_SNAKE_CASE） | **两套并存，非 wire 冲突** | SDK 对外用 SCS 目录，内部 1:1 映射 ADR 码；见 §1.8 |
| 18 | Worker 分发 / 依赖锁定 | 独立 chunk + `workerUrl` 覆盖；SSR 不启动；`apache-arrow`/`fzstd` 直接依赖并锁精确版本，不设 peer | 现有 `decode-worker` 为 `^21.2.0`/`^0.1.1`；Worker 由 `apps/web` 用 `new URL('../worker/entry.ts')` 启动，无 `workerUrl` 入口 | **差异** | stream-client 自建 decoder chunk 与 `workerUrl`；自身依赖锁精确版本；`decode-worker` 仍为 caret（建议后续统一） |
| 19 | `open({offset})` 与 `from` | 客户端参数 `offset` | `/stream` 查询参数为 `from` | **命名映射** | SDK 对外 `offset`，请求写 `from` |
| 20 | 分帧算法 | 首帧 1000、预算 256–512 KB、超预算对半、低于 128 KB 翻倍、夹紧 [500,4000] | ADR §3.7 为「按列宽估算 + 吸附 UI 预设」，会话级一次；现服务端用 `dataset::FramePlanner` | **算法表述不同，非 wire** | SDK `FrameConfig` 按规格实现独立规划；服务端仍以 ADR 规划器为准 |
| 21 | 预取 / ±3 帧窗口 | 默认 2/3 帧、±3 帧 | v0.4 §4.1/§4.3/§10：由业务/UI 侧实现，SDK 不内置 | **冲突（本轮按产品指令）** | 已收进 SDK 内部（2/3 帧、±3，零配置、不暴露参数）；规格文本待产品修订 |
| 22 | 首帧 1,000、稳态 [500,4000] | 同 | 同（ADR §3.7） | **一致** | 帧头 `row_count` 为准 |
| 23 | `payload_len` 含 12 B 前缀 | 是 | 是 | **一致** | — |
| 24 | DX-1/2/3 验收 | 6 人 15 分钟等 | 无对应实现 | **本轮不可验收** | README 只写方法与现状，不承诺指标 |

## 1. 重点项的原文对照

### 1.1 「12 B 前缀 = 8 B hash + 4 B 元数据」与 ADR 的 4 B `uncompressed_len`

- 规格 §2.2：`pub struct PayloadPrefix { pub schema_hash: SchemaHash, pub meta: u32 /* 4 B；语义以 ADR §3.1 为准 */ }`
- 规格 §2.2 线格式表：`36 | 12 B | payload prefix | 8 B schema_hash（u64 LE）+ 4 B 前缀元数据`
- ADR §3.2：`schema_hash 8 B` + `uncompressed_len 4 B（u32 LE，解压后明文长度）` + `body zstd(...)`。
- 结论：**同义**。规格里的「4 B 前缀元数据 / meta」就是 ADR 的 `uncompressed_len`；ADR §3.1 是帧头表，前缀定义实际在 §3.2，规格的引用章号有误。
- 处理：Rust `PayloadPrefix { schema_hash, uncompressed_len }`，并提供 `meta()` 只读别名以兼容规格命名；TS 仍为 `{ schemaHash, uncompressedLen }`。不新增任何字段、不改 12 B 布局。

### 1.2 帧类型枚举值（wire 冲突，最高优先级）

- 规格 §2.2：`pub enum FrameType { Data = 0x01, Heartbeat = 0x02, Error = 0x03, End = 0x04, Schema = 0x05 }`
- ADR §3.1：`1=SCHEMA 2=DATA 3=HEARTBEAT 4=ERROR 5=END`；§4.2 `#[repr(u16)] pub enum FrameType { Schema = 1, Data = 2, Heartbeat = 3, Error = 4, End = 5 }`
- 现有实现与生成物（`crates/protocol/src/frame.rs`、`protocol-ts/src/generated/FrameType.ts`）均为 ADR 取值。
- 结论：**规格错误**。若按规格改值，现有 `/stream`、`/frames`、Worker、桌面验证全部失效，属 wire 破坏性变更（§7.2 禁止）。
- 处理：SDK 一律使用 ADR 值；规格 §2.2 需回改为 `1=SCHEMA…5=END`。golden 测试锁定 `[6..8]` 字节。

### 1.3 `frame_index` 起点

- 规格 §2.2 线格式表：`frame_index | 从 1 开始，单调递增`
- ADR §3.1：`仅 DATA 有效：连接内从 0 连续递增`；§3.3 第 3 条：`同一连接内 frame_index 从 0 连续递增`；`/frames` 每次响应重置为 0。
- 现有实现：`FrameWriter::new` 从 0 开始；`routes/frames.rs` 固定 `0`。
- 结论：**冲突**，以 ADR 为准。若改 1 起，客户端「+1 连续性」校验会全量误判 `FRAME_ORDER_VIOLATION`。
- 处理：SDK `StreamWriter` 从 0 计数；TS 客户端每次新响应期望 0。

### 1.4 `/frames` 是否总带 END

- 规格 §2.6：「响应构成：可选 SCHEMA 帧 + **1 个 DATA 帧**；越界或空数据返回可选 SCHEMA 帧 + `END(complete)`」——正常分支未提 END。
- ADR §3.9 B：「响应体为『SCHEMA 帧（可选）+ 1 个 DATA 帧 + END 帧』」。
- 现有实现：`routes/frames.rs` 在 DATA 后**总是**追加 `END(complete)`。
- 结论：规格漏写；按 ADR/实现。SDK 客户端必须解析并忽略正常 END（不当作异常），且校验「DATA ≤ 1、控制帧各 ≤ 1」。

### 1.5 每帧 / 整表重试预算与现有重连逻辑

- 规格 §3.3：每帧 1 次（共 2 次尝试）、整表 3 次共享；仅连接失败、5xx、响应截断、CRC 不匹配、解压失败可重试；**不做流内重试**；中断后从最后完整帧的下一行 offset 走 `/frames`；abort 不计预算；5 s 首帧超时不算重试、直接降级。
- ADR §3.6：ERROR 帧 `retryable=true` 时客户端**最多重开 1 次**（带退避）；§9.3 重开一次仍失败转 `/frames`，再失败转 `/api/v1`。
- 现有实现（`apps/web/src/views/TableBrowseView.vue`）：布尔 `retried` 全局只允许一次重开；首帧超时直接 `/frames`；CRC/顺序/协议错误只 abort，不重试；无「每帧 1 次、整表 3 次」计数。
- 差异点：
  1. 规格是**帧粒度预算**（按行区间重取），ADR 是**流级重开一次**；
  2. 规格明确「不做流内重试」，ADR 的「重开流」若从原 `from` 重放则违反规格；
  3. 规格允许 CRC/解压失败重试 1 次，现有实现直接放弃。
- 处理（ADR v1.4 已确认）：
  - 流式连接**不重开**；流内可重试错误关闭连接，从最后完整帧 `row_offset + row_count` 切 `/frames`，整个会话只切一次，切换不计预算。
  - `/frames` 每帧最多 1 次重试（共 2 次尝试）；整表共享 3 次预算；仅连接失败 / 5xx / 截断 / CRC / 解压失败 / 连接中断可重试。
  - 预算耗尽进入 JSON 降级状态并发提示信号；`/api/v1` 未接线，客户端不请求该端点。
  - 4xx、`SCHEMA_VERSION_UNSUPPORTED`、`SCHEMA_HASH_MISMATCH`、`PROTOCOL_*` 不重试。
  - abort 与 5 s 首帧超时不占预算；首帧超时直接走 `/frames`。
  - 状态为按 `frameKey` 的 `frameAttempts` + `globalRetries`。
  - 未改 ADR 文档，也未改现有 `apps/web` 演示逻辑（避免回归）。

### 1.6 服务端有界队列 4 帧 vs 实现容量 2

- 规格 §2.5：`queue_depth: usize // 默认 4 帧`；§8.7：「服务端有界队列（4 帧）」。
- ADR：§2.3 只描述「socket 写阻塞 + 300 s 写超时」的背压，**没有**队列容量数字。
- 现有实现：`crates/server/src/stream/mod.rs` `const PRODUCER_QUEUE: usize = 2;`（生产者 ↔ 响应体通道容量 2）。
- 结论：规格数字**无 ADR 依据**，且与实现不同；这是内存/背压参数，不是 wire。
- 处理：不动服务端（容量 2 已通过 M2/M3 验证，改大只增内存峰值）；SDK `StreamConfig.queue_depth` 默认 4 仅表达规格默认值，SDK 内部串行写不缓存帧，README 明确「当前参考服务端实际为 2」。是否统一到 4 交架构师决定。

### 1.7 `FrameHeader` 是否含 magic

- 规格 §2.2：结构体有 `pub magic: [u8; 4]`。
- ADR §4.2：`FrameHeader` **不包含** magic，`encode_into` 在 offset 0 写入、`decode` 逐字节校验。
- 这是 API 形态差异，wire 完全一致。
- 处理：SDK 结构体含 `magic` 字段（构造时固定 `*b"STRM"`，编码前断言；解码时读入并校验），满足规格签名；内部仍复用 `protocol` 的常量与校验逻辑。

### 1.8 错误码：SCS-* 与 ADR `ErrorCode`

- 规格 §3.2 定义 27 个 `SCS-*` 码；ADR §3.6 定义 `PROTOCOL_VERSION_UNSUPPORTED`、`CHECKSUM_MISMATCH`、`DATASET_NOT_FOUND` 等。
- wire 上的 ERROR 帧载荷 `ErrorBody { code, message, retryable, dataset, detail }` 用 ADR 码，**不能改**（改则破坏已冻结语义与生成物）。
- 处理：SDK 对外暴露 `SdkError.code: SCS-*` + `layer` + `retryable` + `context`；内部把 `ProtocolError` 与 ADR `ErrorCode` 映射为 SCS 码（映射表见 `crates/sdk/src/error.rs` 与 `web/packages/stream-client/src/errors.ts`）。`ERROR_CATALOG` 覆盖全部 SCS 码并有单测。

## 2. 已核对为一致的冻结项（本轮 golden 覆盖）

1. magic `STRM` 逐字节比较，`SPST` 不采用。
2. 全小端 LE。
3. 36 B 帧头：`[4B magic][2B version][2B type][8B frame_index][8B row_offset][4B row_count][4B payload_len][4B crc32]`。
4. `payload_len` = 压缩后前缀 + 压缩体长度；`crc32` 覆盖这 `payload_len` 字节。
5. 12 B 前缀：`[8B schema_hash u64 LE][4B uncompressed_len u32 LE]`，帧头内无 `schema_hash`。
6. `schema_hash = SHA-256(schema message 段)[0..8]` 按 u64 LE；不含 4 B 长度与 stats。
7. codec 集合 `plain/dictionary/delta`，`codec_profile v2`，Zstd level 3，RLE 保留禁用。
8. `/frames` 语义：`offset` + `frame_rows`（[500,4000]，默认 2000），SCHEMA 可选（hash 命中省略）、1 个 DATA、END，越界/空数据无 DATA；`frame_index` 每次响应重置 0。
9. `SUPPORTED_SCHEMA_VERSIONS` 仅 `[1]`（SDK 侧新增常量）。
10. `workerUrl` 覆盖 + SSR 不启动（SDK 侧新增实现）。

## 3. 需上游（产品原型师/架构师）回改或确认的条目

| 优先级 | 条目 | 建议动作 |
| --- | --- | --- |
| P0 | §1.2 帧类型枚举值 | 规格回改为 ADR 的 `1..5`，否则任何人都可能照规格写出错误实现 |
| P0 | §1.3 `frame_index` 起点 | 规格回改为「从 0」 |
| P1 | §1.4 `/frames` 正常响应含 END | 规格补 END，或明确「END 可忽略」 |
| P1 | §1.5 重试预算 vs ADR 重开一次 | 已在 ADR v1.4 确认：流不重开、单帧 1 次、整表 3 次、耗尽转 JSON 降级；SDK 已按此实现 |
| P2 | §1.6 队列容量 4 vs 实现 2 | 确认目标值；若无内存预算依据，建议规格改为「实现相关，参考值 2」 |
| P2 | §1.1 `meta` 命名 | 规格统一为 `uncompressed_len`，并修正对 ADR §3.1 的引用为 §3.2 |
| P2 | §1.8 错误码双体系 | 明确 SCS-* 仅为 SDK 对外目录，wire 保持 ADR 码 |

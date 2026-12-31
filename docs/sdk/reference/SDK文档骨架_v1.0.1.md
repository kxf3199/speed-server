# SDK 文档骨架（v1.0.1 · 接口冻结版）

> 状态：**接口已冻结（v1.0），v1.0.1 为数据补丁；文档仍为骨架、尚未撰写，SDK 未实现、未对外发布、不可安装即用**。本文定义每篇文档写什么、给谁看、如何判定合格；冻结对象是 wire 与公共接口契约，不是可交付内容。留档数据见契约 §7.5，环境偏差见 §7.6。
> 配套：《SDK 需求与接口契约（v1.0.1 · 接口冻结版）》
> 适用范围：Rust crate `speed-stream`（暂定）与 TS 包 `@speedteam/stream-client`（暂定）；不含任何 UI 文档。

---

## 0. 文档信息架构与写作规范

### 0.1 目录

| # | 文档 | 目标读者 | 状态 |
| --- | --- | --- | --- |
| 1 | Quickstart | 首次接入的前端/后端工程师 | 骨架 |
| 2 | Concepts | 接入工程师、架构师 | 骨架 |
| 3 | API Reference | 实现者、二次封装者 | 骨架 |
| 4 | Recipes | 业务开发者 | 骨架 |
| 5 | Error codes | 业务开发者、值班 | 骨架 |
| 6 | Versioning & compatibility matrix | 架构师、依赖管理 | 骨架 |
| 7 | Benchmarks | 性能工程师、架构师 | 骨架 |
| 8 | Migration | 已有 JSON 接入方 | 骨架 |

阅读顺序建议：Quickstart → Concepts → API Reference；出错查 Error codes；上线前看 Versioning 与 Benchmarks；存量接入看 Migration。

### 0.2 全站写作规范（硬性）

1. 每篇页首固定横幅：`接口冻结 v1.0.1 · 未实现 · 目标 API`，不得出现「已支持」「已上线」「可直接安装」。
2. 所有代码块首行注释 `// 目标 API 草案 · 未实现`；不得出现可复制的真实包名安装命令，除非标注 `（未发布）`。
3. 性能相关只写方法与口径；具体数字只能来自验证报告，并注明报告版本与日期。
4. 每个 API 符号必须标注稳定级别（staging / 0.x 可能破坏 / 计划稳定），与契约文档一致。
5. 每个错误码必须给出触发条件、用户文案、业务处置；不允许只列 code。
6. 示例代码不得引入 UI 组件库、Vue 或状态管理；渲染示例只用原生 DOM/列表。
7. 中英文术语统一：schema、frame、frame header、codec profile、backpressure、fallback、degradation。
8. UI 边界：错误提示、toast、弹窗、占位均由业务实现；SDK 文档不得出现「SDK 自动弹提示/操作 DOM」的示例，只能写错误码与降级事件。

### 0.3 文档评审与验收流程

- 作者自检 → 产品原型师核对范围与验收点 → 架构师核对协议/版本表述 → 前端或后端工程师按文档实操一次。
- 实操未通过即文档不合格，不以「看懂」为准。
- 每篇文档合并前需附「验收记录」：谁、在什么环境、用时多久、卡在哪一步。

---

## 1. Quickstart

**目标读者**：第一次接触本 SDK 的前端或后端工程师，此前不了解 Arrow、chunked、codec_profile。

**必须覆盖**
1. 前置条件：Node/浏览器版本、Rust 版本、示例服务如何启动（注明示例服务为草案，未发布）。
2. 最小服务端片段：读取固定文件 → 建 schema → `StreamWriter` 写首帧；分页示例用 `offset` + `frame_rows`（[500, 4000]），不使用 `limit`。
3. 最小客户端片段：`createStreamClient()` → `open(dataset)` → `session.next()` 取首帧 `ColumnView`。
4. 用原生 `<ul>` 或 `<table>` 渲染首帧前 N 行；明确「不提供表格组件」。
5. 预期结果：页面出现数据、控制台打印 `schema_hash`（8 B 十六进制）/ `frame_index` / 字节数。
6. 常见失败：5 s 超时降级、Content-Type 不符、Worker 不可用（自动切主线程并发 `decode-degraded`，会话继续；给出排查命令与日志关键字），各给一条排查命令/日志关键字。
7. Worker 构建说明：独立 chunk 的静态资源处理与 `workerUrl` 覆盖；SSR 判空。
8. 下一步链接：Concepts、Recipes（取消与重试）、Error codes。

**验收点**
- 从空目录开始，只照文档复制命令与片段，能在 **15 分钟内**拉到数据并用**原生列表**渲染出第一屏。
- 首帧渲染的数据来自 `ColumnView`，文档中不出现 `RecordBatch` 等 Arrow 对象。
- 不以「组件开箱即用」作为验收；示例里不允许出现业务 UI 框架。
- 分页示例参数为 `frame_rows`；文档中的每个命令都能在给定环境执行；每个报错都能在 Error codes 找到对应码。

**依赖**：契约 §2.5、§2.6、§4.1–4.3、§5；示例服务可用。

---

## 2. Concepts

**目标读者**：要判断「能不能接、为什么这样设计」的工程师与架构师。

**必须覆盖**
1. **Schema**：单一来源、Arrow IPC schema 流首一次、`schema_hash`（SHA-256 前 8 字节，u64 LE，客户端不透明比较）、`schema_version`、`ColumnDescriptor`、运行期解析与缓存。
2. **帧**：9 字段帧头、36 字节、magic 为 ASCII `STRM`、所有多字节整数小端 LE、按字节比较 magic；帧类型编号 `1=SCHEMA / 2=DATA / 3=HEARTBEAT / 4=ERROR / 5=END`（ADR-0001 v1.4）；`frame_index` 从 0 开始、单次响应内连续；`payload_len` 含 12 B 前缀、CRC32 覆盖前缀 + zstd body；12 B 载荷前缀 = 8 B schema_hash + 4 B `uncompressed_len`（`meta()` 为别名），**帧头内不含 schema_hash**。
3. **编码**：`codec_profile v3` 只含三项——① 默认 4,000 行/帧；② Zstd **稳态 L6**（`STEADY_LEVEL = 6`），`/stream` 与 `/frames` 一致，分级通道（L19）保留但**默认关闭**，启用时称「带宽受限模式」并标注编码 P95 116 ms、并发上限 4；③ 字典索引宽度按基数选 Int8 / Int16 / Int32；编码仍是 dictionary / delta / plain；规则表判定依据（NDV 比、单调比例）；**为什么取消 RLE**（RecordBatch 等长、run 数不等于行数）；run_ratio 仅展示；**L19 守护线**：走阻塞线程池、不占 async 执行器，体积 ≤65%、首屏 P50/P95 ≤600/1,000 ms、滚动 ≥55 FPS、补帧间隔 P95 ≤400 ms，任一不达标回退 L6 并记录；v4 备选（跨帧字典复用、Int32 收窄、文本前缀 delta、40% / 50% 两档体积目标）以「有收益的浮点列编码」为触发，不进首期；**全部未知 CodecId（含 RLE 保留值 4 及其他）Rust/TS 双侧硬报错**，统一错误码 `SCS-SCHEMA-004`（`CODEC_PROFILE_UNSUPPORTED`）；该码是**客户端本地错误**（ADR §3.6），由客户端从 SCHEMA 元数据判定、不进 wire `ErrorBody`，`codec_id` / `codec_profile_version` 是 SDK `ScsError` 对象字段；`SCS-SCHEMA-003` 只表示 `SCHEMA_VERSION_UNSUPPORTED`，两者不混用。
4. **分帧与预算（ADR v1.5 §3.7）**：首帧固定 1,000；会话帧行数**开流时一次确定、会话内固定**；默认 4,000（省略 `frame_rows` 且无 `SPEEDTEAM_FRAME_ROWS` 时），合法区间 [500, 4,000] 两端含，UI 预设 500/1,000/2,000/4,000 仅为 UI 预设；估算按 schema 物理列宽（定宽 byte width、Utf8/Binary 采样平均长度 + 4 B offset、Bool 1 bit、Dictionary 索引宽度 + 字典摊销），>1 MB 按 4,000→2,000→1,000→500 降档，<256 KB 不调整；目标 256 KB–1 MB、8 MiB 硬上限不变；`/frames` 按请求 `frame_rows`（默认 2,000）单帧返回；客户端**不得假设帧行数恒定**，一律以帧头 `row_count` 为准。
5. **背压**：不引入应用层 ACK；TCP/HTTP2 流控 + 服务端有界队列（规格 4、实现 2）；**SDK 内部默认常速预取 2 帧、快速滚动 3 帧、内存保留当前帧 ±3，不对外暴露参数**；代理缓冲用网关配置（关 buffering、空闲 60 s、心跳 10 s）解决。
6. **降级与重试**：流 → 分页 → JSON 的触发条件；`/frames` 用 `offset` + `frame_rows`，正常响应 = 可选 SCHEMA + 1 个 DATA + END，越界/空数据 = 可选 SCHEMA + END(complete)；重试定稿——流式不重开，流内五类错误切 `/frames` 仅一次，`/frames` 每帧 1 次、整表 3 次，耗尽降级 JSON；切换/abort/5 s 首帧不占预算；4xx、`SCS-SCHEMA-003`、`SCS-SCHEMA-004`、`SCS-DECODE-005`、`SCHEMA_HASH_MISMATCH`、`PROTOCOL_*` 不重试。空闲超时**没有独立错误码**：客户端无法区分空闲超时与连接中断，统一按 `SCS-NET-005` 处理。schema 版本不支持统一抛 `SCS-SCHEMA-003`：流内由客户端比对 SEMVER 支持集检出，开流前由 HTTP 409 返回（请求带 `max_schema_version`）。
7. **线程模型**：Worker 默认独立 chunk、ArrayBuffer transfer；公共 API 只出 `ColumnView` 与 typed array，不暴露 Arrow 对象；Worker 创建失败或崩溃时自动切主线程解码并发 `decode-degraded` 事件（`SCS-DECODE-004`，可观测、不静默），会话继续，主线程解码失败复 `SCS-DECODE-002`；`worker: false` 仅供调试且不满足 55 FPS。
8. **边界**：SDK 不含 UI、不含数据源连接器、不含写入；错误提示、toast、弹窗、占位由业务实现，SDK 只抛错误码与降级事件。

**验收点**
- 读者能画出「请求 → 帧 → 解码 → ColumnView → 业务渲染」的链路图，并指出每一层可能失败的点。
- 能正确回答：帧类型 1–5 的映射、`frame_index` 为什么从 0 且在单次响应内连续、为什么 schema 只发一次、为什么没有 RLE、为什么不做应用层 ACK、`frame_rows` 与 `limit` 的区别、5 s 超时与 `SCS-SCHEMA-003` / `SCS-SCHEMA-004` 分别发生什么。
- 能完整复述重试定稿：流式不重开、流内切 `/frames` 仅一次、每帧 1 次、整表 3 次、哪些不重试、预算耗尽如何降级。
- 能说清 Worker 降级的可观测要求：切主线程必须发 `decode-degraded`（`SCS-DECODE-004`），禁止静默；主线程解码失败复 `SCS-DECODE-002`。
- 能说清 `SCS-DECODE-005` 是硬错误：先释放不可见帧，仍不足才抛，SDK 错误对象带 `required_bytes` / `available_bytes`。
- 能回答「为什么没有空闲超时错误码」：无法与连接中断区分，统一归 `SCS-NET-005`。
- 能说清为什么客户端不能假设帧行数恒定，以及末帧不满时如何以帧头 `row_count` 为准。
- 能说清预取与窗口是 SDK 内部默认行为：常速 2 帧、快速 3 帧、保留 ±3，接入方零配置、无需自己实现。
- 能说清 SDK 与业务的 UI 边界：哪些是 SDK 抛的码/事件，哪些由业务展示。
- 文中每个结论都能链接到契约文档对应小节，不出现「据说/一般」这类模糊表述。

**依赖**：契约 §0、§2、§3、§5；《需求说明与功能清单》v0.3 §9。

---

## 3. API Reference

**目标读者**：直接调用两个包、或在其上做二次封装的工程师。

**必须覆盖**
1. 两个包的入口清单，逐个页面：签名、参数、返回值、默认值、稳定级别、可能抛出的错误码。
2. Rust：`SchemaHandle`、`FrameHeader`、`FrameType`（1=SCHEMA…5=END）、`CodecProfile`、`FrameConfig`、`StreamWriter`、`fetch_frames`、`SdkError`、`FrameObserver`；`PayloadPrefix` 的 8 B `schema_hash` + 4 B `uncompressed_len`（`meta()` 别名）单独说明。
3. TS：`createStreamClient`（含 `onEvent` / `StreamEvent`）、`open`、`next/frames`、`abort`、`retry`、`createArrowDecoder`、`loadSchema` / `getSchemaCache`、`toSdkError` / `ERROR_CATALOG` / `SUPPORTED_SCHEMA_VERSIONS` / generated 类型；`ColumnView` / `DecodedFrame` 类型页。
4. 默认行为专页：帧参数、profile、降级、重试（每帧 1 次 / 整表 3 次，已定稿）、超时、Worker 独立 chunk 与主线程降级（`decode-degraded`）、`queue_depth` 配置 4 / 服务端实际 2；预取（常速 2 帧 / 快速滚动 3 帧）与内存保留当前帧 ±3 为 **SDK 内部默认行为**，不对外暴露参数，接入方零配置即可用。
5. 线程安全与所有权说明（Rust）、AbortSignal 与生命周期（TS）。
6. generated 类型来源：ts-rs 构建期生成、CI diff 校验；禁止手改。
7. 公共 API 边界：不返回 Arrow 对象，只出 `ColumnView` 与 typed array；`worker: false` 仅调试；不弹 toast/弹窗、不操作 DOM，错误展示由业务实现。
8. 每个代码块标注「目标 API 草案 · 未实现」。

**验收点**
- 契约文档中的每个入口都能在 Reference 找到独立锚点，稳定级别一致。
- 每个符号都有「默认值」与「错误码」两项；缺一即不合格。
- 文档构建后无死链；`ERROR_CATALOG` 与错误码页条目数一致（CI 校验）。

**依赖**：契约 §1–§5；generated 类型产物（草案阶段为示例文件）。

---

## 4. Recipes

**目标读者**：已经跑通 Quickstart、要把 SDK 接进真实页面的业务开发者。

**必须覆盖**
1. 用原生列表/表格做无限滚动（不含虚拟滚动组件）。
2. 按 `ColumnDescriptor` 动态渲染列（列名、类型、宽度建议）。
3. 跳到指定行：`open({ offset })` 与分页降级路径。
4. 页面卸载/切路由时 `abort`，避免泄漏与无谓重试。
5. 错误态：按 layer 展示不同文案与「重试 / 刷新 / 切分页」按钮。
6. 首帧超时后的降级提示与手动恢复。
7. Worker 不可用或崩溃：自动切主线程解码并订阅 `decode-degraded`（`SCS-DECODE-004`）做可观测提示，会话继续；主线程解码失败按 `SCS-DECODE-002` 处理；`worker: false` 仅调试，需注明不满足 55 FPS 且不发降级事件。
8. 预取与内存窗口：说明常速 2 帧 / 快速 3 帧预取与 ±3 帧保留由 SDK 内部完成，业务无需实现、也无需配置；只解释窗口外引用释放时机与「不缓存整表」的后果。
9. 只读列子集（`columns`）与列缺失时的处理。

**验收点**
- 每个 Recipe 都是可运行片段（草案），包含输入、预期输出、失败表现。
- 每个 Recipe 明确「不做什么」（例如不内置虚拟滚动、不管样式）。
- 至少 3 个 Recipe 被业务工程师在示例工程中复现成功，并记录耗时与改动行数。

**依赖**：契约 §4；Quickstart 示例工程。

---

## 5. Error codes

**目标读者**：业务开发者、值班与支持人员。

**必须覆盖**
1. 完整错误码表：code、layer、**来源**、触发条件、用户文案、业务处置、可重试、是否自动恢复；来源三值固定为 `客户端本地` / `服务端·开流前 HTTP` / `服务端·流内 ERROR 帧`（ADR-0001 §3.6 通道表），表中无「待确认」；不设 `SCS-FRAME-008`（空闲超时归 `SCS-NET-005`）；含 `SCS-SRV-001`～`003` 三行，来源标 `服务端·流内 ERROR 帧`。
2. 分层检索说明：`SCS-SCHEMA` / `SCS-FRAME` / `SCS-DECODE` / `SCS-SRV` / `SCS-NET` / `SCS-FALLBACK`；说明 SCS-FRAME 层只有 001–007、编号不复用；说明「层」不等于「来源」；`SCS-SRV` 是纯 SDK 目录扩展，wire 与协议版本不变。
3. 错误对象结构与量化字段：`code`、`layer`、`retryable`、`user_message`、`context`（frame_index、row_offset、http_status、schema_version）；SDK `ScsError` 对象字段单列：`SCS-SCHEMA-004` 的 `codec_id` / `codec_profile_version` 由客户端从 SCHEMA 元数据填充、**不是 wire `ErrorBody` 字段**；`SCS-SRV-*` 必带原始 `wire_code` 与服务端 message（放 detail）；`SCS-DECODE-005` 带 `required_bytes` / `available_bytes`。
4. 降级链路图：哪个码触发流→分页→JSON，哪个码终止；`SCS-SCHEMA-003` 与 `SCS-SCHEMA-004` 均为硬失败（后者为客户端本地判定，服务端不下发），不降级、不重试；`SCS-DECODE-005` 为硬错误（不重试、不自动降级）；`SCS-SRV-001`～`003` 为服务端 ERROR 帧，可重试与自动恢复默认「否」，按现有降级链处理；Worker 不可用不进入本链路，走主线程降级 + `decode-degraded`；预算耗尽用 `SCS-FALLBACK-005` + `budget-exhausted` 事件标识。
5. 帧级重试矩阵（已定稿）：流式不重开；流内 5xx / 连接中断 / 截断 / CRC32 / 解压失败切 `/frames` 仅一次；`/frames` 每帧 1 次（共 2 次尝试）、整表 3 次；切换、abort、5 s 首帧超时不占预算；4xx、`SCS-SCHEMA-003`、`SCS-SCHEMA-004`、`SCS-DECODE-005`、`SCS-SRV-001/002/003`、`SCHEMA_HASH_MISMATCH`、`PROTOCOL_*` 不重试。
6. Worker 故障处理：Worker 创建失败或崩溃时自动切主线程解码，发 `decode-degraded`（携带 004、失败原因、环境信息），会话继续；降级必须可观测、不允许静默；主线程解码失败复 `SCS-DECODE-002`；`worker: false` 是显式调试选项，不算降级。
7. 日志与 trace 字段对照：如何用 trace_id + frame_index（单次响应内从 0 连续）定位单帧。
8. 错误码变更流程：新增/废弃需版本说明；目录内不留「保留但未实现」的码。
9. UI 呈现边界：SDK 不弹 toast/弹窗、不操作 DOM；文档需区分「SDK 抛出的码/事件」与「业务应展示的文案与控件」。
10. 错误码覆盖规则与计数口径（与契约 §3.4 一致）：每个码至少 1 个行为断言用例；仅映射的码断言「wire `ErrorCode` → `SCS-*`」映射正确；补不了用例的从目录移除并在 Migration 注明；新增码须同时有表行、catalog 条目、用例、文档条目；**对外错误码数 = 表内行数 − 控制路径行数**，`SCS-NET-006`（abort）不算错误码，当前表内 31 行、对外 **30 个**。
11. 来源标注与总则（ADR §3.6）：每个码标三值之一；`SCS-SCHEMA-003` 标「客户端本地 + 开流前 HTTP 409」，并说明 409 是请求带 `max_schema_version`、服务端版本更高时的开流前拒绝，不是 ERROR 帧；写清总则「流内 ERROR 帧只下发 `DATASET_READ_ERROR` / `SERVER_SHUTDOWN` / `INTERNAL_ERROR`，对应 `SCS-SRV-001/002/003`，其余一律客户端检出」。
12. wire 码 → SCS 码映射表（唯一依据）：三行 `DATASET_READ_ERROR` → `SCS-SRV-001`、`SERVER_SHUTDOWN` → `SCS-SRV-002`、`INTERNAL_ERROR` → `SCS-SRV-003`；表外明确写「任何其他 wire `ErrorCode` 不按 ERROR 帧下发理解」。

**验收点**
- 契约 §3 的每个错误码都在本页有条目，覆盖率 100%。
- 每个条目都能回答「为什么发生 / 用户看到什么 / 业务该做什么」。
- 提供按 code 搜索的锚点；CI 断言枚举与文档条目一一对应。
- 抽 5 个码让值班同学按文档处置，5/5 能在 5 分钟内给出动作。
- 重试矩阵与契约 §3.3 完全一致：单一口径，无「两种可能」或「待确认」表述。
- 明确写出 `SCS-SCHEMA-003` / `SCS-SCHEMA-004` 双硬失败、五类可重试错误、不重试清单、`SCS-DECODE-005` 硬错误、预算耗尽码 `SCS-FALLBACK-005`。
- 每个码都能在断言用例集合里找到对应用例；仅映射的码给出映射断言，目录里没有「保留但未实现」的码。
- 每个码都有「来源」标注，取值只允许 `客户端本地` / `服务端·开流前 HTTP` / `服务端·流内 ERROR 帧`，无「待确认」；`SCS-SCHEMA-003` 标「客户端本地 + 开流前 HTTP 409」；`SCS-SCHEMA-004` 写明不进 wire `ErrorBody`。
- 写清「ERROR 帧只下发 `DATASET_READ_ERROR` / `SERVER_SHUTDOWN` / `INTERNAL_ERROR`」总则，并给出 wire 码 → SCS 码映射表；不再出现「透出 `wire_code`、暂无 SCS 条目」的临时写法。
- 至少 3 个错误示例给出业务侧展示建议，并明确这些展示不由 SDK 执行。

**依赖**：契约 §3、§4.8。

---

## 6. Versioning & compatibility matrix

**目标读者**：架构师、依赖管理、准备上线的技术负责人。

**必须覆盖**
1. 五个版本维度：protocol、frame、schema、codec_profile、包版本。
2. 0.x 破坏性变更规则：minor 才可破坏、CHANGELOG `BREAKING`、废弃期、staging 例外。
3. 兼容矩阵：包版本 × protocol × frame_version × schema_version × codec_profile。
4. `schema_version` 协商：客户端支持集仅 `[N]`，未知版本 `SCS-SCHEMA-003` 硬失败（含开流前 HTTP 409 路径）；不做 N-1；灰度顺序为客户端先发、服务端后升版本。
5. v1.0 冻结条件（三条：三项指标在 65% 口径下通过——留档 60.60% / 首屏 361/384 ms / FPS 57.83–59.84 且 longtask 0 / 补帧间隔 P95 38.53 ms；30 个对外码全部有行为断言；003/004 双侧一致）与**冻结声明**：冻结后 wire 或公共接口变更须升 schema/协议版本并经架构师评审；冻结 ≠ 发布。文档须写正式留档数据（commit `ae82853` / `6246078`、41,000 行窗口、基线 3,169,172 B、全 L6 / 并发 8 / 阻塞池 2、5 轮中位 + P95、46.84 B/行、单帧编码 P95 7.61 ms），三档附注（l6 60.60% / 38.53 ms；l6+l19 53.32% / 130.3 ms；l19 51.09% / 133.3 ms，后两档标带宽受限模式、未达标、不作默认），历史对照 `eedc963` 标注「不作结论」，并写「已知局限与环境偏差」（Chrome 157、无 GPU、5 vCPU / 9.8 GiB、CDP 模拟网络、60 Hz vsync 封顶、Float64 占 35.5%）与 FPS 余量风险（低点 57.83，复测更差先查滚动帧预算、不回退 L3），明确对外发布前须按 §8 基线复测。
6. 依赖约束：`apache-arrow` 与 `fzstd` 为直接依赖、锁精确版本、不设 peer；Worker 独立 chunk 与 `workerUrl`。
7. wire 冻结项：magic `STRM`、小端 LE、36 B 帧头、帧类型 `1=SCHEMA…5=END`、`frame_index` 从 0、`payload_len` 含 12 B 前缀、CRC32 覆盖前缀 + body、12 B 载荷前缀（8 B hash + 4 B `uncompressed_len`）；magic 变更属 wire 破坏性变更，等协议 v2。
8. 待办与风险：服务端队列规格 4、实现 2，按 4 运行需一次服务端改动；重试预算已按 ADR-0001 v1.4 定稿，不再列为待确认；流内 ERROR 帧三码已建 `SCS-SRV-001`～`003`（v0.9），映射表见契约 §3.2；错误码计数按「表内行数 − 控制路径行数」口径（当前 31 行 / 对外 30 个）。

**验收点**
- 矩阵覆盖所有已发布（含草案）版本，无空行、无「待定」。
- 任取一个包版本，能查出它支持哪些 schema/codec 版本。
- 冻结条件可直接勾选核对（与契约 §7.4 三条一致）；达成证据按 §7.5 留档数据引用（体积 60.60%、首屏 361/384 ms、FPS 57.83–59.84），并注明环境偏差见 §7.6、FPS 余量按低点看。
- 文档中的版本常量与代码常量一致（CI 校验），包括 `SUPPORTED_SCHEMA_VERSIONS = [N]`、`frame_version = 1`、`codec_profile_version = 3`、帧类型 1–5。
- 写清队列 4/2 差异与「按 4 运行需服务端改动」，不把待办写成已实现；重试口径为单一定稿版本。

**依赖**：契约 §7；验证报告。

---

## 7. Benchmarks

**目标读者**：性能工程师、架构师、需要判断「是否值得接」的技术负责人。

**必须覆盖（只写方法，不写数字）**
1. 环境基线：服务端 8 vCPU / 16 GB、Ubuntu 24.04、Rust release 单进程；客户端 Chrome 131、8 vCPU / 16 GB、1920×1080、DPR 1、每轮冷启动。
2. 数据集：500 万行 × 30 列及列构成、文件 hash 记录方式。
3. 网络档位：A 档 100 Mbps / 30 ms（验收）、B 档 10 Mbps / 100 ms（仅参考），tc netem 配置。
4. 采样规则：预热 1 轮丢弃、正式 5 轮中位数 + P95。
5. 三项指标的测量步骤：体积（Content-Length 累加，通过线 ≤基线 65%，5 轮中位 + P95）、首屏（requestStart → 首帧渲染完成，P50/P95 ≤600/1,000 ms）、滚动（60 s、FPS ≥55、P95 长任务/掉帧/heap、补帧间隔 P95 ≤400 ms）。
6. 需要记录的原始数据与产物：trace、网络 HAR、heap snapshot、脚本版本。
7. 报告模板：环境、版本矩阵、原始数据表、结论、复现命令。
8. 正式留档数据与偏差（与契约 §7.5 / §7.6 一致）：commit `ae82853` / `6246078`、41,000 行窗口（首帧 1,000 + 10 × 4,000）、SCHEMA/DATA/END 全含、基线 gzip-9 JSON 3,169,172 B；全 L6 得 1,920,492 B = 60.60%（46.84 B/行）、首屏 361/384 ms、FPS 57.83–59.84（第 1 轮一次 33.5 ms 掉帧，longtask 0）、补帧间隔 P95 38.53 ms、单帧编码 P95 7.61 ms；三档附注（l6 / l6+l19 53.32% / l19 51.09%，后两档标带宽受限、未达标、不作默认）与历史对照 `eedc963`（不作结论）；并列出环境偏差、FPS 余量风险与「冻结 ≠ 发布」。
9. 禁止事项：不得用单次最好成绩、不得换数据集/网络档、不得混用解压前后字节、不得把留档的 41,000 行窗口与无 GPU 环境结果当作 §8 基线（Chrome 131 / 8 vCPU / 16 GB / 真 netem）的验收结论；FPS 不得只写 59.84 或用区间上端代表余量（低点 57.83），也不得写成受 vsync 封顶后的「性能上限」。

**验收点**
- 第三方按文档可在 1 个工作日内复现，结果与报告同数量级。
- 每个结论都能追溯到原始数据与脚本版本。
- 文档中不出现未注明来源的性能数字。

**依赖**：契约 §5；验证报告模板；基准脚本（草案，未发布）。

---

## 8. Migration

**目标读者**：正在用 `/api/v1` JSON 分页、准备切到 v2 流的团队。

**必须覆盖**
1. 能力对照：JSON 分页 vs 流式（分页大小、首屏、错误处理、取消）。
2. 服务端切换：`/api/v2` 端点、`Accept` 协商、开关 `table_stream.enabled`、按 dataset/用户 hash 灰度；分页参数 `offset` + `frame_rows`，不再用 `limit`。
3. 客户端切换：`createStreamClient` 与旧请求的映射、`fallback: 'auto'` 的行为、保留 JSON 回退；渲染层改接 `ColumnView`，不再拿 JSON 数组直接铺表。
4. 数据映射：字段名/类型对应的 `ColumnDescriptor`、缺失列与新增列的处理。
5. schema 变更：只支持 `[N]`，客户端先发、服务端后升 `schema_version`；老客户端 `SCS-SCHEMA-003` 硬失败并提示升级，不做 N-1 双解析。
6. 构建与部署：Worker 独立 chunk 的静态资源配置、`workerUrl` 自托管、SSR 判空；`apache-arrow` / `fzstd` 为直接依赖；服务端队列规格 4、当前实现 2，按 4 运行需一次服务端改动。
7. 回滚：关闭开关、回到 JSON 分页的步骤与验证点；回滚不依赖反向协议。
8. 灰度节奏：内部 → 10% → 50% → 100%，每步观察指标；首期只预留、不实现灰度。
9. 帧格式对齐：帧类型 `1=SCHEMA…5=END`、`frame_index` 从 0 且单次响应内连续、`/frames` 正常响应以 END 收尾；旧编号实现需一次性对齐。
10. 重试与迁移：流式不重开，流内五类错误切 `/frames` 仅一次；`/frames` 每帧 1 次、整表 3 次；切换/abort/首帧超时不占预算；4xx 与协议/schema 类错误不重试；预算耗尽降级 JSON。
11. UI 边界：迁移文档只写错误码、降级事件与业务展示建议，不得写成 SDK 负责 toast/弹窗/占位。
12. 错误码口径变更（v0.6）：`SCS-FRAME-008` 已从目录移除，空闲超时改按 `SCS-NET-005`；`SCS-SCHEMA-004` 改为 `CODEC_PROFILE_UNSUPPORTED`，原「列描述非法」顺延为 `SCS-SCHEMA-005`；`SCS-DECODE-004` 由「直接转 JSON」改为「切主线程解码 + `decode-degraded`」；`SCS-DECODE-005` 为硬错误并带 `required_bytes` / `available_bytes`。接入方需同步错误码映射、埋点与提示文案。
13. 错误码来源变更（v0.7～v0.9，ADR §3.6）：`SCS-SCHEMA-004` 是客户端本地错误，不会出现在 wire `ErrorBody`，服务端不发送；接入方若曾按「服务端错误帧」处理该码，需改为读取 SDK `ScsError` 对象的 `codec_id` / `codec_profile_version`。来源按三值标注；`SCS-SCHEMA-003` 增加开流前 HTTP 409 路径（非 ERROR 帧）；v0.9 新增 `SCS-SRV-001`～`003` 承接流内 ERROR 帧三码，接入方需把「只认 wire_code」的旧逻辑改为认 `SCS-SRV-*`（同时保留 detail 里的原始 `wire_code` 与 message）。

**验收点**
- 按文档可从 JSON 接入切到流式，并保留一键回滚；回滚步骤 ≤5 分钟。
- 文档明确「首期只预留、不实现灰度」，避免被理解为已支持。
- 至少 1 个存量接入方按文档完成演练并记录问题。
- 文档中不出现 `limit` 参数、不承诺 N-1 兼容、不把应用层 ACK 写成既有能力。
- 帧类型编号、`frame_index` 起点、END 帧、`payload_len`/CRC 范围与 `uncompressed_len` 的表述与契约 v0.9 完全一致；队列 4/2 差异写清，重试为单一定稿口径。
- 错误码迁移说明覆盖 v0.6 四项变更、v0.7 来源变更、v0.8 三值来源/409 路径与 v0.9 的 SCS-SRV 新增，且不出现已删除的码。
- UI 边界写清：SDK 只抛码/事件，展示由业务完成。

**依赖**：契约 §7；《需求说明与功能清单》v0.3 §9.7。

---

## 9. 全站验收清单（合并前逐项勾选）

- [ ] 每页有「接口冻结 v1.0.1 · 未实现」横幅
- [ ] 每个代码块标注「目标 API 草案」
- [ ] 每个入口标注稳定级别，且与契约一致
- [ ] 每个错误码有原因 + 用户文案 + 业务处置 + 可重试资格 + **来源**标注，来源只取三值之一
- [ ] 不出现 `SCS-FRAME-008`；空闲超时统一按 `SCS-NET-005` 说明
- [ ] `SCS-SCHEMA-003` 只写 schema 版本不支持（含开流前 HTTP 409 路径）、`SCS-SCHEMA-004` 只写 codec_profile 不支持，且都带对应上下文字段
- [ ] `SCS-SCHEMA-004` 写成客户端本地错误（ADR §3.6）：不进 wire `ErrorBody`、服务端不发送，`codec_id` / `codec_profile_version` 为 SDK `ScsError` 字段
- [ ] `SCS-SRV-001`～`003` 存在，来源标 `服务端·流内 ERROR 帧`，错误对象带原始 `wire_code` 与服务端 message（detail）
- [ ] wire 码 → SCS 码映射表存在且被标为唯一依据；无「透出 wire_code、暂无 SCS 条目」的临时写法
- [ ] 错误码计数写明「表内 31 行 / 对外 30 个，`SCS-NET-006` 为控制路径不计入」
- [ ] 错误码表来源三值齐全、无「待确认」；`SCS-SCHEMA-003` 标「客户端本地 + 开流前 HTTP 409」
- [ ] 不写「SCS 与 wire `ErrorCode` 1:1 映射」；ERROR 帧只承载 `DATASET_READ_ERROR` / `SERVER_SHUTDOWN` / `INTERNAL_ERROR`
- [ ] `codec_profile v3` 三项齐全（默认 4,000 行/帧、Zstd 分级、字典索引宽度自适应），正文无 v2 残留；v4 备选明确不进首期
- [ ] 分帧按 ADR v1.5 §3.7 写：首帧固定 1,000、会话帧行数开流时一次确定、默认 4,000、[500, 4,000] 两端含、UI 预设仅为预设
- [ ] 估算方法与降档写清：物理列宽四项（定宽 / Utf8·Binary / Bool / Dictionary）、>1 MB 按 4,000→2,000→1,000→500、<256 KB 不调整；目标 256 KB–1 MB、8 MiB 硬上限
- [ ] 写明 `SPEEDTEAM_FRAME_ROWS` 的生效条件与 [500, 4,000] 约束；客户端不得假设行数恒定，以帧头 `row_count` 为准
- [ ] 体积通过线写作 ≤基线 65%（同数据集、gzip JSON、5 轮中位 + P95），文档无 40%/50% 作为现行门槛，也无「对半减 / 128 KB 翻倍」旧写法
- [ ] L19 守护线写清：阻塞线程池、不占 async 执行器；体积 ≤65%、首屏 P50/P95 ≤600/1,000 ms、滚动 ≥55 FPS、补帧间隔 P95 ≤400 ms；不达标回退 L6 并记录
- [ ] L19 不作默认：写 `STEADY_LEVEL = 6`，分级通道默认关闭；启用时标「带宽受限模式」并注明编码 P95 116 ms、并发上限 4
- [ ] 40% / 50% 两档写入 v4 备选，触发条件为「有收益的浮点列编码」，且写明本期不做、不加配置项、不预留开关
- [ ] 正式留档数据与契约 §7.5 逐项一致（commit `ae82853` / `6246078`、41,000 行、基线 3,169,172 B、60.60%、46.84 B/行、361/384 ms、57.83–59.84、38.53 ms、7.61 ms）；三档附注齐全且后两档标「未达标、不作默认」；历史对照 `eedc963` 标「不作结论」；FPS 余量按低点表述；§7.6 六项偏差齐全，且写明「冻结 ≠ 发布、发布前按 §8 基线复测」
- [ ] 全站无「草案 v0.x」旧横幅、无 371/384 ms、130.3 ms、5,000 行参考值等已作废数字
- [ ] Worker 不可用写成「切主线程 + `decode-degraded` 可观测、会话继续」，不写成直接转 JSON
- [ ] `SCS-DECODE-005` 写成硬错误，并列出 `required_bytes` / `available_bytes`
- [ ] 每个码至少在断言用例集合中有 1 条；仅映射的码有映射断言；目录无「保留但未实现」的码
- [ ] wire 口径一致：`STRM`、小端 LE、帧类型 1=SCHEMA…5=END、`frame_index` 从 0、`frame_rows`、`payload_len` 含 12 B 前缀、CRC 覆盖前缀 + body、8 B hash + 4 B `uncompressed_len`
- [ ] `/frames` 正常响应含 END，越界/空数据返回 END(complete)
- [ ] 重试为单一定稿口径（每帧 1 次 / 整表 3 次），无「两口径/待确认」残留
- [ ] 预算耗尽以 `SCS-FALLBACK-005` + `budget-exhausted` 事件表达，SDK 不弹提示、不操作 DOM
- [ ] 服务端队列 4/2 差异与「按 4 运行需服务端改动」已写入待办与风险
- [ ] Quickstart 由 6 名工程师实测，≥5 人 15 分钟内用原生列表渲染首屏
- [ ] 零配置路径在示例服务上跑通
- [ ] 冻结条件按契约 §7.4 三条核对，证据引用 §7.5 留档数据；环境偏差按 §7.6 披露，FPS 不用区间上端代表余量
- [ ] 文档无「已支持 / 已上线 / 可直接安装」表述
- [ ] 无 UI 组件、Vue、状态管理相关示例
- [ ] 所有版本号与兼容矩阵可通过 CI 校验
- [ ] 所有链接可达，锚点可跳转

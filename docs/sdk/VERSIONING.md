# Versioning & compatibility matrix

> **接口冻结 v1.0.1 · 未发布（源码接入）**
> 代码基线 `main` @ `852508e`。冻结对象是 **wire 与公共接口契约**；冻结 ≠ 发布（两个包都还没发 registry）。

## 1. 五个版本维度

| 维度 | 当前值 | 定义位置 | 变更含义 |
| --- | --- | --- | --- |
| protocol（帧格式） | `PROTOCOL_VERSION = 1` | `crates/sdk/src/frame.rs`、`speedteam_protocol::PROTOCOL_VERSION` | 帧头字段 / 字节序 / magic 变化 → 必须升协议版本并改 ADR |
| frame_version（帧头内 `version` 字段） | `1` | 36 B 帧头 | 同上，wire 破坏性变更 |
| schema_version | `1`（支持集 `[1]`） | schema metadata `speedteam.schema_version`，`SUPPORTED_SCHEMA_VERSIONS` | 列语义变化（列增删、类型变化）→ 升版本；客户端硬失败 |
| codec_profile | `3`（`CODEC_PROFILE_VERSION = 3`） | schema metadata `speedteam.codec_profile_version` | 编码规则 / 字典键宽策略变化 → 升版本；未知值 `SCS-SCHEMA-004` |
| 包版本 | `0.1.0`（`crates/sdk`、`web/packages/*` 均 `0.1.0`） | 各 `Cargo.toml` / `package.json` | 0.x 期间 API 可能破坏，见 §2 |

容易混淆的两个「版本」：

- `CodecProfile::v2()` 是**历史命名**，实际返回 `version = CODEC_PROFILE_VERSION = 3`；文档与代码注释里仍能看到 v2，一律按 3 理解。
- `schema_hash` 不是版本号：它是 schema message 的 SHA-256 前 8 字节，只做不透明比较（契约 §8.2）。

## 2. 0.x 期间的破坏性变更规则

- 只有 **minor** 位可以带破坏性变更（`0.1 → 0.2`）；patch 位只做修复。
- CHANGELOG 必须写 `BREAKING`，并给出「旧写法 → 新写法」对照；本仓库的变更记录集中在根 `CHANGELOG.md` 与 [MIGRATION](MIGRATION.md)。
- 废弃期：标 `#[deprecated]` / `@deprecated` 至少保留一个 minor 版本再删。
- staging 级别入口（见 [API-REFERENCE](API-REFERENCE.md) §0）**不承诺**废弃期，随时可改。
- wire 冻结项（见 §8）不属于 0.x 可变范围：任何改动都必须先改 ADR 并升协议版本。

## 3. 兼容矩阵

| 包版本 | protocol / frame_version | schema_version | codec_profile | 说明 |
| --- | --- | --- | --- | --- |
| `0.1.0`（当前，`main@852508e`） | `1 / 1` | `1` | `3` | 本文档对应版本 |
| `1.0.0`（冻结快照，未发布） | `1 / 1` | `1` | `3` | 契约 v1.0/v1.0.1 描述的能力集合；仅作为口径基准 |

- 任意一行都可反查：`protocol` 决定能不能解帧、`schema_version` 决定能不能解列、`codec_profile` 决定能不能解编码。
- 不存在「兼容旧 protocol」的兼容层：`version != 1` 直接 `SCS-FRAME-002`。
- 服务端与客户端的灰度顺序固定为**客户端先发、服务端后升** `schema_version`（契约 §8.6）。

## 4. `schema_version` 协商

| 场景 | 表现 |
| --- | --- |
| 客户端支持集 | `SUPPORTED_SCHEMA_VERSIONS = [1]`，不做 N-1 双解析 |
| 流内发现未知版本 | 客户端比对支持集 → `SCS-SCHEMA-003` 硬失败，不降级、不重试 |
| 开流前拒绝 | 服务端返回 **HTTP 409**（请求需带 `max_schema_version`）；客户端归到 `SCS-SCHEMA-003` |
| 谁加 `max_schema_version` | **不是 SDK**：SDK 不自动附加该参数，网关或调用方需处理（实现差异第 7 条） |
| 版本升级流程 | 先发客户端（容忍新版本）→ 再切服务端 schema_version → 老客户端收到 409/硬失败并提示升级 |

## 5. v1.0 冻结条件与冻结声明

三条冻结条件（契约 §7.4，均已达成）：

1. 三项指标在 65% 口径下通过：体积 60.60%、首屏 P50/P95 361/384 ms、滚动 FPS 57.83–59.84 且 longtask 0、补帧间隔 P95 38.53 ms。
2. 30 个对外错误码全部有行为断言用例。
3. `SCS-SCHEMA-003` / `SCS-SCHEMA-004` 的语义在 Rust 与 TS 双侧一致。

**冻结声明**：冻结后 wire 或公共接口的变更须升 schema / 协议版本并经架构师评审。**冻结 ≠ 发布**：两个包尚未发布，发布前必须按契约 §8 基线与 `sdk/BENCH-PROFILE-V3.md` 的方法复测。

留档数据（唯一合法来源：`sdk/BENCH-PROFILE-V3.md`，2026-12-20，ADR v1.6，提交 `ae82853` / `6246078`）：

| 指标 | 值 | 条件 |
| --- | --- | --- |
| 体积 | 1,920,492 B = **60.60%**（46.84 B/行） | 基线为 gzip-9 JSON 3,169,172 B；41,000 行窗口（首帧 1,000 + 10 × 4,000）；全 L6；5 轮一致 |
| 首屏 | P50 **361 ms** / P95 **384 ms** | A 档 100 Mbps / 30 ms（CDP 模拟） |
| 滚动 FPS | **57.83–59.84**，longtask 0 | 60 s，60 Hz vsync 封顶；第 1 轮出现一次 33.5 ms 掉帧 |
| 补帧间隔 | P95 **38.53 ms** | 同上 |
| 单帧编码 | P95 **7.61 ms**（L6，P50 7.45 / 7.48） | 服务端 release，全 L6，并发 8，阻塞池 2 |

三档附注（后两档**未达标、不作默认**）：全 L6 = 60.60% / 38.53 ms（默认）；L6+L19 = 53.32% / 130.3 ms；全 L19 = 51.09% / 133.3 ms——后两档受带宽限制，属「带宽受限模式」。历史对照 `eedc963` **不作结论**。

环境偏差（契约 §7.6 六项）：Chrome 157.0.8103.38、无 GPU（SwiftShader）、5 vCPU / 9.8 GiB、CDP 模拟网络、60 Hz vsync 封顶、Float64 占 35.5%。**FPS 余量按低点 57.83 看**，不要用区间上端代表余量。

## 6. 实现 × 契约差异清单（必须显式知晓）

| # | 项 | 契约 v1.0.1 | 实现（基线 `852508e`） | 接入影响 |
| --- | --- | --- | --- | --- |
| 1 | `FrameConfig` 默认值 | 默认 4,000 行/帧，目标 256 KB–1 MB | `steady_rows = 2000`、`target_bytes = 256 KiB..=512 KiB`，`Default` 见 `crates/sdk/src/codec.rs` | 想要 4,000 行必须显式设置；`/stream` 的服务端规划另算 |
| 2 | 分帧算法 | 4,000→2,000→1,000→500 逐档降；<256 KB 不调整 | 「超 `target_bytes` 上限对半减、<128 KiB 翻倍、夹紧 `[min,max]`」 | 字节预算口径不同，别按契约公式预估帧大小 |
| 3 | `StreamWriter::new` | 3 参数 | **4 参数**（多一个 `speedteam_protocol::CodecProfile`） | 照抄契约签名会编译失败 |
| 4 | profile 版本不匹配 | `SCS-SCHEMA-004` | `SCS-SCHEMA-003`（`StreamWriter::new`） | 错误分类判断要对齐代码 |
| 5 | Zstd 分级 | 稳态 L6，分级默认关闭 | 写端前 3 帧 L6、第 4 帧起 L19（`zstd_level_for_frame`） | 体积/CPU 与留档（全 L6）不完全可比，长流后续帧更省带宽更耗 CPU |
| 6 | 错误码成员 | 31 行 − `SCS-NET-006` = 30 个，含 `SCS-FALLBACK-005` | 目录 30 条，**无** `SCS-FALLBACK-005`，**有** `SCS-NET-006` | 预算耗尽只有状态 + `onDegrade`，没有专用码 |
| 7 | TS 事件模型 | `onEvent` / `StreamEvent` | 无；只有 `onDegrade` / `onDecodeDegraded` | 事件驱动的 UI 要自己基于这两个回调 + `session.retryState` 组合 |
| 8 | 开流前 409 | 请求带 `max_schema_version` | SDK 不附加该参数 | 需要网关或调用方补；否则老客户端不会收到 409 |
| 9 | JSON v1 兜底 | 预算耗尽降级到 `/api/v1` | **未实现**：只置 `mode='json'` + 信号，不请求任何端点 | 兜底数据要业务自己拉 |
| 10 | `SCS-DECODE-002` 文案 / recovery | 「请刷新页面」/ 硬报错不降级 | 「数据解析失败，正在切换备用通道」/ `recovery = 'degrade'` | 文案按目录取；不要假设它一定终止会话 |
| 11 | `/frames` 行数 | 请求可控 | 会话内固定 2,000（`frames.ts` 的 `FRAME_ROWS`）；单独 `fetchFramesPage` 可传 | 会话级分页粒度不可配 |
| 12 | 服务端队列深度 | 规格 4 | 实现 2（`PRODUCER_QUEUE`） | 大并发下背压更早出现，见 §7 |
| 13 | 服务端写端 | 建议用 SDK `StreamWriter` | `crates/server` 仍用 `crates/protocol` 自身实现 | `FrameConfig` 与服务端规划器并存，行为可能不同 |
| 14 | `loadSchema()` 的 codec 错误 | codec 不支持应为 `SCS-SCHEMA-004` | `loadSchema` 把 `CODEC_PROFILE_UNSUPPORTED` 映射成 `SCS-SCHEMA-003`（会话主链路仍是 004） | 单独调 `loadSchema` 时注意码不一致 |

## 7. 待办、风险与发版路径

**待办（不写成已实现）**

1. 服务端队列深度按规格改为 4（当前 2），需要一次服务端改动 + 复测背压。
2. `/api/v1` JSON 兜底接线，补 `SCS-FALLBACK-005` 或明确取消该码。
3. `StreamWriter` 的 Zstd 分级与契约对齐（或把「前 3 帧 L6」写进契约）。
4. `FrameConfig` 默认值与分档算法对齐 ADR v1.5 §3.7。
5. `open()` 支持 `max_schema_version`，补齐 409 协商路径。
6. 发布前按 §8 基线（Chrome 131 / 8 vCPU / 16 GB / 真 netem / 144 Hz）复测，FPS 用低点。

**发版路径（尚未执行）**

1. 补库构建：TS 包产出 `dist`（`main/module/types` 指向产物）、声明 `peerDependencies`（`apache-arrow@21.2.0`、`fzstd@0.1.1` 精确版本，暂不设 peer → 改为显式 peer）。
2. 处理 `workspace:*` 依赖：发版前改成具体版本号，否则 registry 安装无法解析。
3. 打 tag（与 commit 对应）→ 发 `crates.io` 与 npm 私有/公开源 → 文档横幅从「未发布（源码接入）」改为正式版本号。
4. 发布公告里同步 §6 差异清单的处理结果。

## 8. wire 冻结项（不在 0.x 可变范围）

| 项 | 值 |
| --- | --- |
| magic | ASCII `STRM`，逐字节比较 |
| 字节序 | 所有多字节整数 **小端 LE** |
| 帧头 | **36 B**，9 字段 |
| 帧类型 | `1=SCHEMA 2=DATA 3=HEARTBEAT 4=ERROR 5=END`；`>= 6` 保留可跳过 |
| `frame_index` | 从 **0** 开始，单次响应内连续 |
| `payload_len` | **含 12 B 前缀** |
| CRC32 | 覆盖「12 B 前缀 + zstd body」 |
| 12 B 前缀 | 8 B `schema_hash`（u64 LE）+ 4 B `uncompressed_len`（u32 LE） |
| codec 集合 | `plain(1) / dictionary(2) / delta(3)`；`rle(4)` 保留禁用 |
| `/frames` 语义 | `offset` + `frame_rows`，`[500, 4000]`，响应 = SCHEMA（可选）+ 1 DATA + END |

magic 变更属 wire 破坏性变更，必须等协议 v2。

## 9. 依赖约束

| 项 | 约束 |
| --- | --- |
| `apache-arrow` | SDK 直接依赖：`stream-client` 锁 **`21.2.0`**（精确），`decode-worker` 用 **`^21.2.0`**；业务侧不要再引不同大版本 |
| `fzstd` | 直接依赖，锁 **`0.1.1`** |
| `arrow`（Rust） | workspace 统一 `60`（ADR 要求 ≥ 60.0.0，`schema_hash` 依赖 metadata 排序行为） |
| `zstd`（Rust） | workspace `0.13` |
| peer 约束 | 当前**不设** peer；发版前需补（见 §7） |
| Worker | 独立 chunk，`workerUrl` 可覆盖；SSR 必须判空 |

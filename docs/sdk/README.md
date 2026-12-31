# Speedteam 流式 SDK 文档（外部接入）

> **接口冻结 v1.0.1 · 未发布（源码接入）**
> 代码基线：`main` @ `f0d6c3f`（`f0d6c3f6aceb7e52800b3af156f5813393eb492e`）。当前只支持按源码 / git commit 或本地路径接入，**不能**从 crates.io 或 npm 安装。

本目录面向**第一次接入**的外部开发者：两个包、一条 wire 协议、30 个对外错误码、一套重试与降级口径。读完 `QUICKSTART` 能在 15 分钟内看到数据；`CONCEPTS` 解释为什么这样设计；出错先查 `ERROR-CODES`。

**基线变更说明**：文档最初对齐 `852508e`；现已 rebase 到 `f0d6c3f`（P0 审计归档提交）。`f0d6c3f` 对 `crates/sdk`、`crates/protocol` 的改动经 `git diff -w` 核对**只有 rustfmt 格式化**（无签名、默认值、错误码或 wire 语义变化），其余是 `crates/account` / `web/apps/account` / `deploy` 的 P0 功能与 `Cargo.lock`，不影响本文任何结论；`writer.rs` 与 TS 包在 `f0d6c3f` 中完全未变。

## 1. 文档目录

| # | 文档 | 目标读者 | 说明 |
| --- | --- | --- | --- |
| 0 | [QUICKSTART](QUICKSTART.md) | 首次接入的前端 / 后端工程师 | 从零起服务、起页面、渲染首屏 |
| 1 | [CONCEPTS](CONCEPTS.md) | 接入工程师、架构师 | schema / 帧 / 编码 / 分帧 / 背压 / 降级 / 线程模型 |
| 2 | [API-REFERENCE](API-REFERENCE.md) | 实现者、二次封装者 | 每个入口的签名、默认值、稳定级别、错误码 |
| 3 | [RECIPES](RECIPES.md) | 业务开发者 | 无限滚动、动态列、跳行、取消、错误态、只读列子集 |
| 4 | [ERROR-CODES](ERROR-CODES.md) | 业务开发者、值班 | 30 个码的来源 / 触发 / 文案 / 处置 + 重试矩阵 |
| 5 | [VERSIONING](VERSIONING.md) | 架构师、依赖管理 | 五个版本维度、兼容矩阵、冻结声明、差异清单 |
| 6 | [BENCHMARKS](BENCHMARKS.md) | 性能工程师、架构师 | 口径、方法、留档数据与环境偏差 |
| 7 | [MIGRATION](MIGRATION.md) | 已有 JSON 分页接入方 | 能力对照、切换、回滚、错误码口径迁移 |
| 8 | [INTEGRATION-CHECKLIST](INTEGRATION-CHECKLIST.md) | 技术负责人 | 上线前逐项勾选：依赖、端点、配置、重试、门槛 |

配套材料：

- 示例工程：[`examples/sdk-minimal`](../../examples/sdk-minimal/README.md)（Rust 最小服务端 + 原生 DOM 页面，已实跑）
- 契约原文（引用基准，随包提供只读副本）：[reference/SDK需求与接口契约_v1.0.1.md](reference/SDK需求与接口契约_v1.0.1.md)
- 文档骨架（写作范围说明）：[reference/SDK文档骨架_v1.0.1.md](reference/SDK文档骨架_v1.0.1.md)
- 仓库内既有报告：`sdk/BENCH-PROFILE-V3.md`、`sdk/BENCH-5M-V2.md`、`sdk/FPS-BASELINE.md`、`sdk/MIGRATION.md`、`sdk/CONFLICTS.md`

阅读顺序：QUICKSTART → CONCEPTS → API-REFERENCE；出错查 ERROR-CODES；上线前看 VERSIONING 与 BENCHMARKS；存量接入看 MIGRATION。

## 2. 引用约定

- 正文里的 `契约 §x.y` 指《SDK 需求与接口契约 v1.0.1》对应小节，链接统一指向 [reference/SDK需求与接口契约_v1.0.1.md](reference/SDK需求与接口契约_v1.0.1.md)，请按 § 号在该文件内检索。
- `API / 类型 / 错误码` 一律保持代码原文（`snake_case` 字段、`SCS-*` 码、Rust / TS 标识符），正文说明用中文。
- 每篇页首横幅固定为 `接口冻结 v1.0.1 · 未发布（源码接入）`。

## 3. 三分钟事实表

| 项 | 值 | 依据 |
| --- | --- | --- |
| 帧头长度 | **36 B**，magic ASCII `STRM`，多字节整数小端 | 契约 §2.2、`crates/sdk/src/frame.rs` |
| 载荷前缀 | **12 B** = 8 B `schema_hash` + 4 B `uncompressed_len`（帧头内**不含** hash） | 契约 §8.2、`PayloadPrefix` |
| 帧类型 | `1=SCHEMA 2=DATA 3=HEARTBEAT 4=ERROR 5=END`（`>=6` 保留，可跳过） | 契约 §8.1 |
| `frame_index` | 从 **0** 开始，单次响应内连续 | 契约 §8.1 |
| 对外错误码 | **30 个**（目录含 `SCS-NET-006` 控制路径，见 [ERROR-CODES](ERROR-CODES.md) §2） | 契约 §3.2、`crates/sdk/src/error.rs` |
| `/frames` 并发 | **≤ 3**（SDK 内部模块级限流，不对外暴露参数） | 契约 §2.6、`web/packages/stream-client/src/frames.ts` |
| `frame_rows` | `[500, 4000]` 两端含，`/frames` 默认 2000 | 契约 §8.3、`DEFAULT_FRAME_ROWS` |
| `schema_version` | 支持集 `[1]`，未知版本硬失败 | 契约 §8.6、`SUPPORTED_SCHEMA_VERSIONS` |
| `codec_profile` | `v3`（`CODEC_PROFILE_VERSION = 3`） | 契约 §2.3 |
| 重试预算 | 每帧 1 次、整表 3 次；流不重开、流内只切一次 `/frames` | 契约 §3.3、§8.4 |
| 预取 / 窗口 | 常速 2 帧、快速 3 帧、保留 ±3（**SDK 内部，不对外暴露**） | 契约 §3.7、`prefetch.ts` |
| 帧窗口内存预算 | `frameBudgetBytes` 默认 128 MiB，超出先释放不可见帧 | `ClientConfig.frameBudgetBytes` |

## 4. 当前分发状态（必读）

| 渠道 | 状态 |
| --- | --- |
| crates.io `speed-stream` | **未发布**。用 git commit 引用或本地 path 依赖（写法见 [INTEGRATION-CHECKLIST](INTEGRATION-CHECKLIST.md) §1） |
| npm `@speedteam/stream-client` | **未发布**，且包内依赖是 `workspace:*`，`npm install` 形式的远程引用当前不可用；只能在 pnpm workspace 内用 `workspace:*`，或本地 `link:` / `file:` 同时链接三个包 |
| Worker chunk | 由消费方打包器产出独立 chunk，可用 `workerUrl` 覆盖（示例见 [QUICKSTART](QUICKSTART.md) §7） |
| 后端 `/api/v2` 两个端点 | 需要接入方自行实现（示例服务端已提供最小实现与响应头清单） |

发布前必须完成的动作见 [VERSIONING](VERSIONING.md) §7。

## 5. 与契约不一致之处（不得静默）

SDK 已实现但未发布；实现与冻结契约存在若干偏差，接入判断依赖这些细节时必须按代码为准。完整清单、逐条影响与建议见 [VERSIONING](VERSIONING.md) §6，摘要如下：

1. `FrameConfig` 默认 `steady_rows = 2000`、目标字节 `256 KiB..=512 KiB`，算法为「超目标对半减 / 低于 128 KiB 翻倍」；契约 §2.4 的默认值与此不同。
2. `StreamWriter::new` 是**四参数**（多一个 `speedteam_protocol::CodecProfile`）；profile 版本不匹配抛 `SCS-SCHEMA-003`（契约要求 `SCS-SCHEMA-004`）。
3. `StreamWriter` 写 DATA 时按帧号切 Zstd 级别：**前 3 帧 L6、第 4 帧起 L19**；契约 v1.0.1 规定稳态 L6、分级默认关闭。
4. 错误码目录**没有** `SCS-FALLBACK-005`，预算耗尽只通过会话状态与 `onDegrade` 信号表达；目录里的 `SCS-NET-006`（abort）属控制路径，不计入对外 30 个。
5. TS 侧**没有** `onEvent` / `StreamEvent`，用 `onDegrade` / `onDecodeDegraded`。
6. JSON v1 兜底**未实现**：预算耗尽只进入 `mode === 'json'` 状态并发信号，不请求 `/api/v1`。
7. 服务端队列深度实现为 2（规格 4）；SDK 的 `queue_depth = 4` 只是配置值。

## 6. 验收记录（本次交付）

| 项 | 结果 |
| --- | --- |
| 示例服务端 `cargo run -p sdk-minimal-server` | 通过，`/stream`、`/frames`、静态页均返回 200 |
| 示例页面 `pnpm build` + 浏览器首屏 | 通过，首帧 `ColumnView` 用原生 `<table>` 渲染，控制台打印 `schema_hash` / `frame_index` / 字节数 |
| 文档代码块与实际代码一致性 | 逐段取自 `examples/` 与两个包源码 |
| 性能数字来源 | 仅 `sdk/BENCH-PROFILE-V3.md`（2026-12-20），并注明环境偏差 |

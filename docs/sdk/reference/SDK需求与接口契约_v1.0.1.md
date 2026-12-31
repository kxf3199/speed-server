# SDK 需求与接口契约（v1.0.1 · 接口冻结版）

> 状态：**接口已冻结（v1.0），v1.0.1 为数据补丁（仅更新 §7.5 留档数据，不改冻结范围）；仍未实现、未对外发布、接入文档未完成、不可安装即用**。冻结对象是 wire 协议与公共接口契约，不是可交付的包；证据见 §7.4、留档数据见 §7.5，环境偏差见 §7.6。
> 冻结版本口径：体积门槛 **65%**（留档 60.60% 判通过）；L19 不作默认（`STEADY_LEVEL = 6`）、分级通道默认关闭；40% / 50% 两档转入 v4 备选。
> 关联：`需求说明与功能清单.md` v0.3（§9.5 帧头、§8 验收口径）；ADR-0001 v1.4（错误码来源见 §3.6 通道表）；**ADR v1.5 §3.7（帧行数与体积预算）**
> 范围：只做协议与数据层，UI 由业务侧自行接入。
> 代码块统一标注「目标 API 草案」，不能据此认为包已存在。

---

## 变更记录

### v1.0.1（本版 · 数据补丁）

来源：本轮正式留档（commit `ae82853` / `6246078`）。**只改数据，不改接口、不改冻结范围**。

| # | 项 | v1.0 | v1.0.1 | 依据 | 影响位置 |
| --- | --- | --- | --- | --- | --- |
| 1 | 留档提交 | `eedc963` | `ae82853` / `6246078` | 本轮正式留档 | §7.5 |
| 2 | 首屏 P50 / P95 | 360 / 379 ms | **361 / 384 ms** | 同上 | §7.4、§7.5 |
| 3 | FPS | 59.84（单值） | **57.83–59.84 区间**（第 1 轮一次 33.5 ms 掉帧，其余 59.84；longtask 0） | 同上，如实写区间 | §7.4、§7.5、§7.6 |
| 4 | 补帧间隔 P95 | 41.02 ms | **38.53 ms** | 同上 | §7.4、§7.5 |
| 5 | 三档数据 | 仅 l6 与 l19 两组 | 附注形式补齐：l6 60.60% / 38.53 ms；l6+l19 53.32% / 130.3 ms；l19 51.09% / 133.3 ms，后两档标「带宽受限模式、未达标、不作默认」 | 同上 | §7.5 |
| 6 | 历史对照 | 无 | 保留 `eedc963`（360/379 ms、59.84、41.02 ms），注明因 reactor 线程配置调整重跑、指标未实质变化、不作结论 | 可重复性核对 | §7.5 |
| 7 | 风险提示 | 无 | 新增：FPS 低点 57.83 距 55 余量不宽；§8 基线复测若更差，先排查滚动帧预算，**不回退 L3**（回退等于用体积换帧率） | 留档数据推论 | §7.5、§7.6 |

**v1.0.1 说明**：
1. 补丁只落在 §7.4 证据句、§7.5 数据表与 §7.6 偏差说明；wire 字段、帧类型、错误码、公共入口签名均未变，冻结范围与变更规则不变。
2. 体积仍为 60.60%（1,920,492 B / 46.84 B/行 / 基线 3,169,172 B），未改善也未恶化，65% 结论不受影响。
3. FPS 由单值改为区间，是因为第 1 轮 33.5 ms 掉帧属实测事实；判定仍按 ≥55 通过，但余量表述必须用低点。
4. 三档结论不变：仅 l6 作默认；l6+l19 与 l19 均为带宽受限模式、未达标、不作默认。

### v1.0（历史 · 接口冻结）

来源：架构师终审通过三条冻结条件 + L6 正式留档（commit `eedc963`）。

| # | 项 | v0.12 | v1.0 | 依据 | 影响位置 |
| --- | --- | --- | --- | --- | --- |
| 1 | §7.5 数据性质 | 当前验证状态（非冻结结论），5,000 行、无 GPU 参考值 | 换为**正式留档数据**：41,000 行窗口、commit `eedc963`、全 L6 / 并发 8 / 阻塞池 2、5 轮中位 + P95 | L6 正式留档 | §7.5 |
| 2 | 冻结声明 | 只有「3 条冻结条件 + 冻结动作」 | 新增**v1.0 冻结声明**：逐条写明达成证据，并声明冻结后 wire / 公共接口变更须升 schema 或协议版本、经架构师评审 | 三条条件达成 | §7.4 |
| 3 | 环境偏差 | 未系统记录 | 新增**已知局限与环境偏差**：Chrome 157 / 无 GPU / 5 vCPU / 9.8 GiB、CDP 模拟网络、60 Hz vsync 封顶、Float64 占 35.5%；明确 v1.0 是接口冻结，对外发布前须按 §8 基线复测 | 如实披露 | §7.6 |
| 4 | 发布状态 | 未实现、未发布 | **保留**「未对外发布、接入文档未完成、不可安装即用」：接口冻结 ≠ 发布 | 防止误读 | 文首、§7.4 |

**v1.0 说明**：
1. 体积门槛维持 65%，留档结果 60.60%（1,920,492 B）判通过；分级 L19 的 53.32% 继续标「未达标、已回退」，不因冻结改称默认方案。
2. 冻结的是接口与线格式；两个包仍未实现，任何「可安装」「已支持」表述仍属错误。
3. 冻结后变更规则：wire 字段、帧类型、错误码语义、公共入口签名任一变更 → 升 `schema_version` 或 `protocol_version`，并经架构师评审；仅文档措辞修正不触发升版。
4. §7.6 的环境偏差不推翻冻结结论，但对外发布前必须先按 §8 基线（Chrome 131 / 8 vCPU / 16 GB / 真 netem）复测一次；复测不通过则回退到 v0.12 的待定状态重新评审。

### v0.12（历史）

来源：**架构师终审体积门槛**。

| # | 项 | v0.11 | v0.12 | 依据 / 理由 | 影响位置 |
| --- | --- | --- | --- | --- | --- |
| 1 | 体积通过标准 | 体积 ≤基线 **50%** | 体积 ≤基线 **65%**；现行有效结果 **60.60%（全 L6）判定为通过**；53.32% 分级结果仍标「未达标、已回退」 | 架构师终审 | §7.4、§7.5、文档骨架 Benchmarks / Versioning |
| 2 | 40% / 50% 两档 | 50% 为当前门槛，40% 为历史门槛 | 两档均转入 **v4 备选**；触发条件：**「有收益的浮点列编码」**；本期不做、不加配置项、不预留开关 | 同上 | §5.2、文档骨架 Concepts |
| 3 | L19 与分级通道 | 默认分级：`/stream` 前 3 帧 L6、其余 L19 | **L19 不作默认，`STEADY_LEVEL = 6`**；分级通道保留但**默认关闭**；启用时文档标为「**带宽受限模式**」，注明**编码 P95 116 ms、并发上限 4** | 同上 | §2.3、§2.5、§4.1、§5.2 |
| 4 | §7.5 验证状态 | 体积 60.60% 未达 50%、处置待定 | 60.60% 对 65% 记**通过**；新增已知局限：fixture 中 **5 个均匀 Float64 列占压缩后字节 35.5%** 且强制 **plain 8 B 定宽**，换真实数据评估归入 **v4** | 同上 | §7.5 |
| 5 | 守护线阈值 | 体积 ≤50% | 体积 **≤65%**；首屏 P50/P95 ≤600/1,000 ms、滚动 ≥55 FPS、补帧间隔 P95 ≤400 ms 不变；分级启用后不达标仍回退 L6 并记录 | 同上 | §2.3、§5.2 |

**v0.12 说明**：
- 「60.60% 通过」只针对**当前有效结果**（全 L6）；53.32% 的分级方案未达标且已回退，不得因为门槛放宽而改称达标。
- 65% 是终审结论，v0.11 的「50% 处置待架构师定夺」在本版关闭。
- 分级通道不是默认能力：默认 `STEADY_LEVEL = 6`，启用即进入「带宽受限模式」，须同时列出编码 P95 116 ms 与并发上限 4，供业务评估。
- 40% / 50% 两档不再作为门槛，只在「有收益的浮点列编码」出现时作为 v4 评估目标；本期不加配置项、不预留开关。
- 变更对照位置沿用 v0.11（变更记录对照栏 + 正文阈值），架构师已确认无需挪动。

### v0.11（历史）

| # | 项 | v0.10 | v0.11（ADR v1.5 §3.7） | 依据 / 理由 | 影响位置 |
| --- | --- | --- | --- | --- | --- |
| 1 | 单帧未压缩体积 | 256–512 KB；低于 128 KB 可翻倍、超出对半减 | **256 KB–1 MB**；**8 MiB 硬上限不变**。变更对照：**「256 KB–1 MB，放宽上界以容纳 4,000 行；8 MiB 硬上限不变」** | ADR v1.5 §3.7 | §2.4、§5.1 |
| 2 | 会话帧行数 | 稳态默认 4,000、受 256–512 KB 预算下调（对半减/翻倍） | **默认 4,000**（profile v3，省略 `frame_rows` 且无环境变量时）；合法区间 **[500, 4,000] 任意整数，两端含**；UI 预设 500/1,000/2,000/4,000 **仅为 UI 预设，不是服务端唯一取值** | 同上 | §2.4、§5.1、§5.2 |
| 3 | 决策时机 | 未写死 | **开流时一次确定，会话内固定，不逐帧调整** | 同上 | §2.4 |
| 4 | 估算方法与降档 | 无 | 按 schema 物理列宽估算单行未压缩字节：定宽按 byte width、Utf8/Binary 按采样平均长度 + 4 B offset、Bool 按 1 bit、Dictionary 按索引宽度（Int8/Int16/Int32）+ 字典摊销；默认 4,000；估算单帧 > 1 MB 时按 **4,000 → 2,000 → 1,000 → 500** 逐档下调直到 ≤ 1 MB；< 256 KB **不下调也不上调**（保持 4,000） | 同上 | §2.4、§5.1 |
| 5 | `/stream` 与 `/frames` 的行数来源 | 未区分 | `/stream`：首帧固定 1,000，其后一律用会话帧行数，末帧可不满；请求 `frame_rows` 合法时**直接作为会话帧行数，不再二次估算**。`/frames`：按请求 `frame_rows`（**默认 2,000**）返回单帧 | 同上 | §2.4、§2.6、§5.1 |
| 6 | 环境变量 | 无 | `SPEEDTEAM_FRAME_ROWS`：未设置时不参与；设置则**覆盖会话估算结果**，仍受 [500, 4,000] 约束 | 同上 | §2.4、§5.1 |
| 7 | 实现约束 | 无 | **客户端不得假设帧行数恒定**（末帧可能不满），一律以帧头 `row_count` 为准 | 同上 | §2.4、文档骨架 Concepts |
| 8 | 冲突写法清理 | 「超出预算对半减」「低于 128 KB 可翻倍」「吸附 UI 预设」 | 全部删除，改用 ADR §3.7 的逐档下调与「UI 预设仅为预设」表述 | 与 ADR 不一致 | §2.4、§5.1、§5.2 |
| 9 | 验证状态 | 无 | 新增 §7.5：体积现行有效结果 60.60%（全 L6，已按守护线回退）、分级 53.32%（未达标、已回退）；首屏 P50/P95 371/384 ms、FPS 59.84、补帧间隔 P95 130.3 ms 通过；**体积 50% 的最终处置待架构师定夺，结论前不视为达标** | 实测结果与待定事项 | §7.5、文档骨架 Benchmarks / Versioning |

**v0.11 说明**：
- 本版以 ADR v1.5 §3.7 原文为准；v0.10 中「对半减 / 128 KB 翻倍 / 吸附 UI 预设」等写法**作废**，不再作为实现依据。
- 4,000 是默认会话帧行数，不是每帧恒等值：首帧固定 1,000，末帧可不满，任何帧 `row_count` 落在 [500, 4,000]（首帧 1,000 亦落在此区间）。
- 「估算 > 1 MB 逐档下调」与「< 256 KB 不上调」共同保证：默认值尽量取 4,000，但体积目标优先。
- `SPEEDTEAM_FRAME_ROWS` 只覆盖会话帧行数，不改变首帧 1,000、不改 `/frames` 的单帧语义。
- 体积 50% 暂不判定达标：现行有效结果是 60.60%（全 L6），分级结果 53.32% 未达标且已回退；最终处置等架构师结论。

### v0.10（历史）

| # | 项 | v0.9 | v0.10 | 来源 / 理由 | 影响位置 |
| --- | --- | --- | --- | --- | --- |
| 1 | 体积通过标准 | 体积 ≤基线 **40%** | 体积 ≤基线 **50%**；口径不变（同数据集、同 gzip JSON 基线、5 轮中位 + P95）；首屏 ≤1 MB 不变 | 架构师拍板（ADR v1.5 待出） | §7.4、文档骨架 Benchmarks / Versioning |
| 2 | `codec_profile` 版本与内容 | v2：dictionary / delta / plain + Zstd L3、样本 2,000 行 | **v3**，只含三项：① 默认 **4,000 行/帧**；② **Zstd 分级**（`/stream` 前 3 帧 L6、其余 L19；`/frames` 固定 L6）；③ **字典索引宽度按基数选 Int8 / Int16 / Int32** | 同上 | §2.3、§5.1、§5.2、§7.1、§7.3 |
| 3 | v4 备选（不进首期） | — | 跨帧字典复用、Int32 收窄、文本前缀 delta 列为 **v4 备选**，首期不实现、不预留开关 | 同上 | §2.3、§5.2 |
| 4 | L19 守护线 | 无 | L19 **必须走阻塞线程池**、不占用 async 执行器；指标：体积 ≤50%、首屏 P50/P95 ≤600/1,000 ms、滚动 ≥55 FPS、补帧间隔 P95 ≤400 ms；**任一不达标即回退 L6 并记录，不再追 40%** | 同上：L19 压缩开销高，必须可回退且有量化退出条件 | §2.3、§5.2、§7.4 |
| 5 | 分帧默认值与边界关系 | 稳态默认 2,000，硬边界 [500, 4,000] | 稳态默认改为 **4,000（= 硬边界上界）**；首帧仍固定 **1,000**；实际行数仍受 256–512 KB 未压缩预算约束，超出对半减、低于 128 KB 可翻倍，最终夹紧到 [500, 4,000]（**该行已被 v0.11 按 ADR v1.5 §3.7 替换，见 v0.11 变更记录**） | 同上：4,000 是上限值，不是每帧恒等 4,000 | §2.4、§5.1、文档骨架 Concepts |
| 6 | 冻结条件阈值同步 | 条件①写 40% | 条件①改为 **50%**，其余两项不变 | 同上 | §7.4 |
| 7 | 全文版本引用清理 | 多处 `codec_profile v2`、`codec_profile_version = 2`、`profile v2` | 正文、示例、表、骨架统一改为 v3；wire 无 `codec_profile` 字段，协议版本仍为 1，本项不构成 wire 变更 | 同上 | 全文 |

**v0.10 说明**：
- `codec_profile_version` 由 2 升 3 属规则表变更（§7.1 规则），客户端不识别时仍抛 `SCS-SCHEMA-004`；wire 载荷布局、帧头、帧类型、协议版本均不变。
- 「默认 4,000 行/帧」与首帧 1,000、硬边界 [500, 4,000] 不矛盾：首帧固定 1,000；稳态以 4,000 为上界起算，再按 256–512 KB 预算下调；任何帧仍夹紧在 [500, 4,000]。（**v0.11 已改为 ADR §3.7 口径：256 KB–1 MB、逐档下调，本句仅存档**）
- Zstd 分级只影响编码侧 CPU/体积权衡，不改变 wire；`/frames` 固定 L6，避免分页通道出现高压缩延迟。
- 守护线是**发布门槛**而非建议：L19 任一指标不达标，回退 L6 并记录，体积标准维持 50%，不再回到 40%。
- v4 备选不写入任何接口签名，也不新增配置项。

### v0.9（历史）

来源：以下两条由产品/架构拍板确认（ADR §3.6 通道表的落地补齐）。

| # | 项 | v0.8 | v0.9 | 来源 / 理由 | 影响位置 |
| --- | --- | --- | --- | --- | --- |
| 1 | 三个 ERROR 帧码的落地 | ERROR 帧只下发三码，但目录无对应条目，临时写法「以 `wire_code` + message 透出」 | 新建 `SCS-SRV` 层（**纯 SDK 目录扩展**，wire 不变、协议版本仍为 1）：`SCS-SRV-001` DATASET_READ_ERROR、`SCS-SRV-002` SERVER_SHUTDOWN、`SCS-SRV-003` INTERNAL_ERROR；来源均标 `服务端·流内 ERROR 帧`；错误对象必带原始 `wire_code` 与服务端 message（放 detail，不丢信息）；可重试与自动恢复默认「否」，按现有降级链处理；补 wire 码 → SCS 码映射表作为**唯一映射依据** | 拍板：业务需要可识别的码，不能只拿 wire_code | §3.1、§3.2、§3.3、§4.8、§8.8 |
| 2 | 码数口径统一 | 表内 28 行，对外码数口径未写死 | 写死统计规则：`SCS-NET-006`（abort）是控制路径、不是错误码，不计入覆盖统计；对外错误码数 = 表内行数 − 控制路径行数。v0.9 表内 31 行（含 3 个 `SCS-SRV`），对外错误码 **30 个** | 拍板：与实现侧口径一致，避免两侧数字对不上 | §3.4 |

**v0.9 说明**：
- `SCS-SRV` 只新增 SDK 对外目录条目，**不新增 wire 码、不改 36 B 帧头与帧类型编号、协议版本仍为 1**；服务端行为不变，仍只发原有三个 wire 码。
- 映射表（§3.2）是唯一依据：除表内三行外，任何 wire `ErrorCode` 都不得理解为可随 ERROR 帧到达。
- v0.8 的「以 `wire_code` + message 透出、不静默丢弃」为临时写法，本版替换为正式条目 + 映射表。
- 码数：v0.8 表内 28 行 / 对外 27 个 → v0.9 表内 31 行 / 对外 **30 个**（3 个 `SCS-SRV` 计入）。

### v0.8（历史）

来源：错误码口径定稿；v1.0 冻结条件收敛。

| # | 项 | v0.5 | v0.6 | 来源 / 理由 | 影响位置 |
| --- | --- | --- | --- | --- | --- |
| 1 | `SCS-FRAME-008`（空闲超时） | 表内单列一行 | **从目录删除**，不作为对外码：客户端无法区分「空闲超时」与「连接中断」，两者处置相同（切 `/frames` 仅一次），统一归入 `SCS-NET-005`；服务端若需在 ERROR 帧携带诊断信息，放进 NET 类 detail，不新增码 | 两个码语义不可区分，只会给业务一个没有动作差别的错误码 | §3.2、§3.3、§5.1、文档骨架 Error codes |
| 2 | `SCS-DECODE-004`（Worker 不可用） | 不自动回退主线程，Worker 不可用时直接降级 JSON | **可恢复降级**：Worker 创建失败或崩溃时自动切换主线程解码，并发 `decode-degraded` 事件（携带 004、失败原因、环境信息），会话继续；主线程解码失败复用 `SCS-DECODE-002`；降级必须可观测，不允许静默 | Worker 不可用不等于数据不可用，直接降 JSON 白丢可用性；静默降级会让 FPS 退化无从定位 | §3.2、§4.6、§5.3、§5.4、§8.5、文档骨架 Concepts / Recipes / Error codes |
| 3 | `SCS-DECODE-005`（内存预算） | 持续超限则降级 JSON | **硬错误**：单帧所需内存超出窗口预算时先释放不可见帧，仍不足即抛 005，错误体带 `required_bytes` / `available_bytes`；不重试、不自动降级 | 内存不足是确定性失败，重试与降级都改变不了预算；量化字段便于业务定位 | §3.1、§3.2、§3.3、§5.3、文档骨架 Error codes |
| 4 | 003 / 004 分层语义 | 003 同时表示 schema_version 与 codec_profile 不支持 | `SCS-SCHEMA-003` 只表示 `SCHEMA_VERSION_UNSUPPORTED`；`SCS-SCHEMA-004` 改为 `CODEC_PROFILE_UNSUPPORTED`（含未知 CodecId、RLE 保留值 4 及其他），错误体带 `codec_id` 与 `codec_profile_version`；TS `ERROR_CATALOG` 同步；原 004「列描述非法」顺延为 `SCS-SCHEMA-005` | 两类不支持的原因与处置不同（提示升级 vs 服务端 profile 不兼容），必须可区分 | §2.1、§2.3、§3.1、§3.2、§4.7、§7.2、文档骨架 Concepts |
| 5 | 错误码覆盖规则 | 无 | 对外目录内每个码至少 1 个行为断言用例；仅映射的码也要断言映射正确；补不了用例的码从目录移除并在 Migration 注明，不留「保留但未实现」的码 | 目录里挂着无法断言的码等于假承诺 | §3.4（新增）、§6 DX-3、§7.4、文档骨架 Error codes / Migration |
| 6 | v1.0 冻结条件 | 7 条 | 收敛为 **3 条**：① 500 万 × 30 列 fixture 跑体积 / 首屏 / FPS 三项并记录环境；② 目录内所有码满足第 5 条；③ 003 / 004 双侧一致 | 原条件混入一次性检查项，冻结门槛只保留可判定、可重复的三项 | §7.4、文档骨架 Versioning |
| 7 | 59.84 FPS 口径 | 未标注 | 注明 5,000 行、无 GPU 环境下的 59.84 FPS / p95 16.8 ms **仅作参考，不能作为验收结论** | 该数据不是 500 万 × 30 列 fixture 的结果，不能用来判定冻结条件① | §7.4、文档骨架 Benchmarks / Versioning |

**v0.6 说明**：
- `SCS-FRAME-008` 从目录移除后，SCS-FRAME 层保留 001–007，**不重编号**（已发布过的编号不复用）。
- `SCS-SCHEMA-004` 让位给 `CODEC_PROFILE_UNSUPPORTED`，原「列描述非法」改为 `SCS-SCHEMA-005`：仅编号顺延，触发条件与处置不变。
- 未知 CodecId 的唯一对外码为 `SCS-SCHEMA-004`；`SCS-DECODE-002` 只表示 apache-arrow 解码失败，不再兼指未知 CodecId。
- 空闲超时不再产生独立错误码：一律以 `SCS-NET-005`（连接中断）呈现。

### v0.5（历史）

来源：预取与窗口边界确认；未知 CodecId 报错范围确认；全栈实现现状复核。

| # | 项 | v0.4 | v0.5 | 原因 / 依据 | 影响位置 |
| --- | --- | --- | --- | --- | --- |
| 1 | 预取与窗口归属 | 移出 SDK，由业务/UI 实现 | **收进 SDK 内部实现，不对外暴露参数**：常速预取 2 帧、快速滚动 3 帧、内存保留当前帧 ±3；接入方零配置即可用 | 若交给业务，零配置验收不成立，55 FPS 指标无法保证 | §0.1、§0.2、§4.1、§4.3、§5.1、§5.4、§8.7、文档骨架 Concepts / API Reference / DX |
| 2 | 未知 CodecId 报错范围 | 「遇 4 或未知值报错」 | 明确为**全部未知值（含 4 及其他）**；Rust 与 TS 双侧硬报错，不静默降级、不按 plain 解释 | 避免误解码与静默数据错误 | §2.3、§3.2、文档骨架 Concepts |
| 3 | 实现现状复核 | — | `payload_len` 含 12 B 前缀、CRC32 覆盖前缀 + 压缩体、`/stream` 用 `from` / `/frames` 用 `offset`，三处与现有实现一致，文档无需改 | 全栈实现对齐 | 仅变更记录 |

**v0.5 更正说明**：v0.4 的「预取与 ±3 帧窗口移出 SDK」作废；v0.4 核对表第 21 项按本版结论改为「收进 SDK 内部」。v0.5 不把预取帧数、窗口大小作为公开配置项。

### v0.4（历史）

来源：架构师采纳规格口径并升 ADR-0001 v1.4；同时逐条核对全栈《sdk-CONFLICTS-v0.2.md》24 项差异。

| # | 项 | v0.3 | v0.4 | 依据 | 影响位置 |
| --- | --- | --- | --- | --- | --- |
| 1 | 重试口径 | 规格与 ADR「最多重开一次」两口径并列，待架构师确认 | 按规格口径定稿：流式连接不重开；流内五类错误关闭连接后切 `/frames` 一次；`/frames` 每帧 1 次（共 2 次尝试）；整表会话 3 次；耗尽降级 JSON；切换、abort、5 s 首帧不占预算；4xx、`SCS-SCHEMA-003`、`SCHEMA_HASH_MISMATCH`、`PROTOCOL_*` 不重试 | 架构师定稿；ADR-0001 v1.4 | §3.2、§3.3、§4.1、§4.5、§5.1、§5.3、§8.4 |
| 2 | UI 边界 | 仅写「SDK 不含 UI」 | 预算耗尽不弹 toast/弹窗、不操作 DOM；SDK 只抛可识别错误码 `SCS-FALLBACK-005` 与降级事件，展示由业务决定 | ADR「预算耗尽在 UI 提示」的 SDK 侧落点 | §0.2、§3.1、§3.3、§4.1、文档骨架 Error codes / Migration |
| 3 | 24 项差异核对 | 未逐条核对 | 见下方「24 项核对结果」；本轮修正 10 项，v0.3 已修正并复核 3 项，其余 10 项确认不影响规格，1 项为状态说明 | `sdk-CONFLICTS-v0.2.md` | 全文 |

**重试定稿说明**：v0.3 中「待架构师确认」「ADR 最多重开一次」的并列表述全部删除；`SCS-FALLBACK-005` 为新增错误码，用于「预算耗尽、已降级 JSON」的可识别信号。

**24 项核对结果**（编号沿用 `sdk-CONFLICTS-v0.2.md` §0）：

| 分类 | 编号 | 处理 |
| --- | --- | --- |
| 本轮修正 | 4、6、7、14、15、17、19、20、21、23 | 4/23：`payload_len` 含 12 B 前缀、CRC 覆盖前缀+body；6：补 TS `schemaHash` / `uncompressedLen` 命名；7：未知 CodecId / RLE 保留值一律报错；14：重试定稿；15：补「SDK 写入端不缓存帧」；17：SCS-* 与 ADR `ErrorCode` 映射；19：对外 `offset`、请求参数 `from`；20：SDK 规划器与服务端 ADR 规划器边界；21：v0.4 曾移出 SDK，**v0.5 更正为收进 SDK 内部** |
| v0.3 已修正、本轮复核一致 | 9、10、11 | 帧类型 1–5、`frame_index` 0 起、`/frames` 含 END |
| 已核对、不影响规格 | 1、2、3、5、8、12、13、16、18、22 | 逐项与冻结基线一致，无需改对外文档；18 的 Worker 直接依赖、独立 chunk 已在 v0.3 写清（「不自动回退主线程」一项已由 v0.6 改为可恢复降级，见 v0.6 变更记录） |
| 状态说明 | 24 | DX-1/2/3 为 v1.0 验收门槛，本轮未实现、不可验收 |

### v0.3（历史）

来源：以下变更由全栈对照 ADR-0001 v1.3.1 提出；帧类型编号、`frame_index` 起点、载荷前缀字段命名、END 帧等以**架构师冻结口径**为准。重试预算一项架构师尚未回复，保持「待确认」，不写成结论。

| # | 项 | v0.2 | v0.3 | 来源 / 依据 | 影响位置 |
| --- | --- | --- | --- | --- | --- |
| 1 | 帧类型编号 | `Data=1, Heartbeat=2, Error=3, End=4, Schema=5` | `1=SCHEMA, 2=DATA, 3=HEARTBEAT, 4=ERROR, 5=END`；全文清理旧编号 | 全栈对照 ADR-0001 v1.3.1；架构师冻结 | §2.2、§8.1、文档骨架 |
| 2 | `frame_index` 起点 | 从 1 开始，单调递增 | 从 0 开始，单次响应内连续 | 全栈对照 ADR-0001 v1.3.1；架构师冻结 | §2.2、§8.1、文档骨架 |
| 3 | `/frames` END 帧 | 正常响应 = 可选 SCHEMA + 1 DATA | 正常响应 = 可选 SCHEMA + 1 DATA + END；越界/空数据 = 可选 SCHEMA + END(complete) | 全栈对照 ADR-0001 v1.3.1；架构师冻结 | §2.6、§5.3、§8.3、文档骨架 |
| 4 | 载荷前缀 4 B 字段 | `meta`，引用 ADR §3.1 | 正名 `uncompressed_len`，保留 `meta()` 别名；引用改为 ADR §3.2 | 全栈对照 ADR-0001 v1.3.1；架构师冻结 | §2.2、§8.1、§8.2、文档骨架 |
| 5 | 服务端有界队列 | 4 帧 | 规格 4 帧；`queue_depth` 默认 4 仅作配置项，服务端实际容量 2；按 4 运行需一次服务端改动，列入待办与风险 | 全栈对照 ADR-0001 v1.3.1 | §2.5、§5.1、§8.7、§8.8、文档骨架 |
| 6 | 重试预算 | 每帧 1 次（共 2 次尝试）/整表 3 次 | **待架构师确认**：规格口径与 ADR「最多重开一次」并列；SDK 暂按规格实现，不单方面定为结论 | 规格 vs ADR-0001 v1.3.1；架构师未回口径 | §3.3、§4.5、§8.4、文档骨架 |
| 7 | 变更记录 | 无 v0.3 小节 | 新增本小节，逐项标注来源与「以架构师冻结口径为准」 | 本文件 | 变更记录 |

**旧编号清理**：旧帧类型编号表述全部删除；`frame_index` 的「从 1 开始」全部改为「从 0 开始」；`meta` 字段名改为 `uncompressed_len`；`meta` 的 ADR 引用章号由 §3.1 更正为 §3.2（帧头 / magic 仍为 §3.1）。

### v0.2（历史）

7 条待评审问题已全部拍板，相关表述由「提案」改为结论，不再保留备选项。

| # | 提案（v0.1） | 结论（v0.2） | 影响位置 |
| --- | --- | --- | --- |
| 1 | 字节序提案小端；magic 提案 `SPST` | 小端 LE 固定；magic 固定 ASCII `STRM`，按字节逐位比较，禁止按 u32 读取；`SPST` 不采用，magic 变更属 wire 破坏性变更，等协议 v2；帧头 version = 1、36 B 布局不变 | §2.2、§7.2、文档骨架 |
| 2 | `schema_hash` 提案 128-bit 截断 BLAKE3 | SHA-256 取前 8 字节（64-bit），u64 LE；仅服务端计算，客户端按不透明值比较；位于 12 B 载荷前缀（8 B hash + 4 B 元数据，v0.3 起正名为 `uncompressed_len`），**不在 36 B 帧头内**；TS 不引入哈希依赖 | §2.1、§2.2、§4.7、§5 |
| 3 | `/frames` 单帧还是多帧未定；参数用 `limit` | 每次响应 = 可选 SCHEMA 帧 + 1 个 DATA 帧；越界/空数据 = 可选 SCHEMA + END(complete)；参数改为 `offset` + `frame_rows`；允许最多 3 个并发 `/frames` 请求 | §2.6、§4.5、§5.3 |
| 4 | 每帧 1 次、整表 3 次（提案），流内重试未定 | 每帧 1 次（共 2 次尝试），整表 3 次共享预算；仅限连接失败、5xx、响应截断、CRC 不匹配、解压失败；不做流内重试，中断后从最后完整帧的下一行 offset 走 `/frames`；abort 不计预算，5 s 首帧超时不重试直接降级 | §2.6、§3.2、§3.3、§4.5、§5.3 |
| 5 | Worker 分发与 peer 依赖范围未定 | 默认独立 chunk + `workerUrl` 覆盖；SSR 不启动；apache-arrow 与 fzstd 为直接依赖并锁精确版本，不设 peer；公共 API 不暴露 Arrow 对象，只出 ColumnView 与 typed array | §4.1、§4.2、§4.3、§4.6、§5、§6 |
| 6 | 是否同时支持 schema_version N 与 N-1 未定 | 首期只支持 `[N]`；遇 `SCS-SCHEMA-003` 硬失败并提示升级，不静默降级；N-1 对外发布前再评估 | §7.3、§7.4、§3.2 |
| 7 | 是否引入应用层 ACK 未定 | 不引入；沿用 TCP/HTTP2 流控 + 有界队列 4 帧 + 客户端 ±3 帧窗口；代理缓冲用网关配置解决 | §2.5、§5.4、§8.7 |

**wire 口径冲突修正**：`limit` → `frame_rows`；`SPST` → `STRM`；`128-bit BLAKE3` → `SHA-256/64`；`schema_hash` 长度由 16 B 改为 8 B，并从「帧内携带」的模糊表述明确为「载荷前缀前 8 B」，36 B 帧头内不含 schema_hash。

---

## 0. 范围与边界

### 0.1 两个包

| 包 | 建议命名（暂定） | 语言 | 职责 |
| --- | --- | --- | --- |
| 协议与写入端 | `speed-stream`（Rust crate） | Rust | schema 类型与 ColumnDescriptor、schema_hash / schema_version、帧头编解码、codec 选择（v2）、流写入、分页降级、错误码、tracing |
| 读取端 | `@speedteam/stream-client`（TS 包） | TypeScript | chunked 流客户端、帧解析、Worker 内 Zstd 解压、apache-arrow 增量解码、schema 运行期解析与缓存、首帧超时降级、取消与重试、错误码映射、内部预取与 ±3 帧窗口 |

命名仅为提案，评审后可改；**包版本与协议版本相互独立**（见 §5）。

### 0.2 明确不做

- 表格组件、虚拟滚动组件、列宽/列排序等任何 UI 实现
- 预算耗尽等错误的 UI 呈现：不弹 toast、不弹窗、不操作 DOM；SDK 只抛错误码与降级事件，展示由业务决定
- 预取帧数与 ±3 帧窗口的**对外配置项**（由 SDK 内部实现并固定默认值，接入方零配置）
- Vue composable、Pinia/Vuex 等状态管理、样式与主题
- 数据源连接器（Parquet/S3/PostgreSQL 的读取与鉴权）
- 写入路径（浏览器 → 服务端）、编辑回写
- SSE 与 WebSocket 传输
- 应用层 ACK / credit 机制（v1 不做）
- schema_version N-1 双解析路径（首期只支持 N）
- `/frames` 多帧批量响应（后续协议版本再做）
- 服务端业务查询语言、权限模型、多租户
- 在 SDK 内初始化全局 tracing subscriber 或全局日志

### 0.3 分层职责（避免边界模糊）

```
业务 UI ── 只消费 ColumnView + ColumnDescriptor
   ↑
TS client：连接 / 帧 / 解压 / 解码 / schema 缓存 / 降级 / 取消
   ↑ HTTP chunked（application/vnd.speedteam.arrow-stream;v=1）
Rust crate：schema / 帧头 / codec / 分帧 / 心跳 / 背压 / 分页 / 错误码
   ↑
业务数据源（不在 SDK 内）
```

### 0.4 错误呈现边界

- SDK 只负责：抛出可识别的 `SCS-*` 错误码、发出降级/重试事件、返回可由调用方释放的帧。
- 业务负责：toast / 弹窗 / 占位 / 重试按钮等所有展示与交互。
- 包内不得引用 `document` / `window`、不得操作 DOM；预算耗尽只抛 `SCS-FALLBACK-005` 并发出 `budget-exhausted` 事件，随后按降级链处理。
- 该边界对 TS 包与 Rust crate 同时生效；Rust 侧只返回错误与事件，不感知 UI。

---

## 1. 稳定级别定义

| 级别 | 含义 | 兼容承诺 |
| --- | --- | --- |
| `staging` | 设计仍在验证，可能整体替换 | 不承诺兼容，patch 版本也可能破坏；仅在 CHANGELOG 标注「STAGING」 |
| `0.x 可能破坏` | 接口方向已定，细节可能调整 | 破坏性变更只发生在 minor（0.1 → 0.2），patch 仅修复；需迁移说明 |
| `计划稳定` | 设计与线格式已定，等待 v1.0 冻结 | 0.x 期间原则上不改签名；确需改动须架构师评审 + 迁移说明 |

帧头字段与生成的静态信封类型属于「计划稳定」；流写入端、Worker 解码管线属于 `staging`。

---

## 2. Rust crate 核心入口（8 个）

```rust
// 目标 API 草案 · 未实现 · 不可安装即用
```

### 2.1 `SchemaHandle` — schema 类型与列描述

```rust
// 目标 API 草案 · 未实现 · 稳定级别：0.x 可能破坏
pub struct SchemaHandle { /* 内部持有 Arrow Schema + 缓存 */ }

impl SchemaHandle {
    /// 解析流首下发的 Arrow IPC schema 消息（只解析一次）
    pub fn from_ipc(bytes: &[u8]) -> Result<Self, SdkError>;

    /// SHA-256 前 8 字节（64-bit，u64 LE）；客户端只做不透明比较
    pub fn schema_hash(&self) -> SchemaHash; // u64

    pub fn schema_version(&self) -> u32;

    /// 列访问统一入口；顺序与线上列顺序一致
    pub fn columns(&self) -> &[ColumnDescriptor];
}

pub struct SchemaHash(pub u64); // 格式化时按 16 进制展示

pub struct ColumnDescriptor {
    pub ordinal: u16,
    pub name: String,
    pub arrow_type: ArrowDataType,
    pub nullable: bool,
    pub codec: Codec,          // 由规则表命中，不含 RLE
    pub dictionary_ndv: Option<u64>,
}
```

**默认行为**：不缓存到全局；每次 `from_ipc` 产生独立实例，是否跨请求复用由调用方决定。
**hash 计算归属**：仅服务端计算；输入只覆盖 SCHEMA 载荷的 schema message 段，不含 stats 段；写 IPC 前排序 metadata；arrow-rs 固定 ≥60.0.0，Cargo.lock 锁死；升级须过 golden schema 快照测试。
**错误**：`SCS-SCHEMA-002`（解析失败）、`SCS-SCHEMA-005`（列描述非法）。

### 2.2 `FrameHeader` — 9 字段帧头编解码

```rust
// 目标 API 草案 · 未实现 · 稳定级别：计划稳定（线格式由 ADR-0001 v1.4 §3.1 / 功能清单 §9.5 固定）
pub const FRAME_HEADER_LEN: usize = 36;

pub struct FrameHeader {
    pub magic: [u8; 4],      // 固定 ASCII "STRM"，逐字节比较，禁止按 u32 读取
    pub version: u16,        // 帧格式版本，首期为 1
    pub frame_type: FrameType,
    pub frame_index: u64,    // 从 0 开始，单次响应内连续
    pub row_offset: u64,
    pub row_count: u32,
    pub payload_len: u32,
    pub crc32: u32,          // 覆盖压缩后的完整 payload（含 12 B 前缀）
}

impl FrameHeader {
    pub fn encode(&self, out: &mut [u8; FRAME_HEADER_LEN]) -> Result<(), SdkError>;
    pub fn decode(bytes: &[u8]) -> Result<Self, SdkError>;
    pub fn verify_payload(&self, payload: &[u8]) -> Result<(), SdkError>;
}

/// 编号以 ADR-0001 v1.4 为准：1=SCHEMA、2=DATA、3=HEARTBEAT、4=ERROR、5=END
#[repr(u16)]
pub enum FrameType {
    Schema = 1,
    Data = 2,
    Heartbeat = 3,
    Error = 4,
    End = 5,
}

/// 载荷前缀，位于 36 B 帧头之后、zstd 数据之前
pub struct PayloadPrefix {
    pub schema_hash: SchemaHash,   // 8 B，u64 LE
    pub uncompressed_len: u32,     // 4 B，解压后数据长度
}

impl PayloadPrefix {
    /// 兼容别名，等价于 uncompressed_len
    pub fn meta(&self) -> u32 { self.uncompressed_len }
}
```

**默认行为**：magic 固定 ASCII `STRM`，version 1，所有多字节整数小端（LE），与 Arrow 布局对齐；`SPST` 不采用。
**帧类型编号**：1=SCHEMA、2=DATA、3=HEARTBEAT、4=ERROR、5=END（ADR-0001 v1.4）；不使用任何旧编号。
**frame_index**：从 0 开始，单次响应内连续递增。
**magic 变更**：属 wire 破坏性变更，等协议 v2；本期不得改动。
**结构体形态**：SDK `FrameHeader` 含 `magic` 字段（构造时固定 `STRM`，编码前断言，解码时逐字节校验）；ADR 的结构体不含 magic，wire 完全一致。
**错误**：`SCS-FRAME-001`～`SCS-FRAME-006`。

线格式（已定稿）：36 B 帧头 + 12 B 载荷前缀 + zstd body。

**帧头（36 B）**

| 偏移 | 长度 | 字段 | 说明 |
| --- | --- | --- | --- |
| 0 | 4 B | magic | ASCII `STRM`，逐字节比较 |
| 4 | 2 B | version | 帧格式版本，首期 1 |
| 6 | 2 B | type | `1=SCHEMA`、`2=DATA`、`3=HEARTBEAT`、`4=ERROR`、`5=END` |
| 8 | 8 B | frame_index | 从 0 开始，单次响应内连续 |
| 16 | 8 B | row_offset | 本帧首行在全表中的绝对偏移 |
| 24 | 4 B | row_count | 本帧行数；首帧 1,000，稳态 [500, 4,000] |
| 28 | 4 B | payload_len | 压缩后完整 payload 字节数，**含 12 B 前缀** |
| 32 | 4 B | crc32 | 覆盖 `payload_len` 的全部字节（12 B 前缀 + zstd body） |

**载荷前缀（12 B，紧随帧头）**

| 偏移（相对前缀） | 长度 | 字段 | 说明 |
| --- | --- | --- | --- |
| 0 | 8 B | schema_hash | SHA-256 前 8 字节，u64 LE |
| 8 | 4 B | uncompressed_len | 解压后明文长度，u32 LE；`meta()` 为兼容别名 |

**payload body**：`zstd(RecordBatch)`；与 12 B 前缀一起构成 `payload_len` 字节，CRC32 覆盖整体。

> 说明：`schema_hash` 为 8 B（SHA-256 前 8 字节），位于载荷前缀，不在 36 B 帧头内；4 B 字段正名为 `uncompressed_len`，`meta()` 仅保留为兼容别名；`uncompressed_len` 的 ADR 引用为 §3.2，帧头 / magic 仍引用 §3.1。
> TS 生成类型使用 `schemaHash` / `uncompressedLen`（camelCase），Rust 侧为 `schema_hash` / `uncompressed_len`（snake_case）；由 ts-rs 命名映射保证，wire 不变。

### 2.3 `CodecProfile` — v3 规则表

```rust
// 目标 API 草案 · 未实现 · 稳定级别：0.x 可能破坏
pub enum Codec { Plain, Dictionary, Delta } // 不含 RLE

pub struct CodecProfile { pub version: u16 } // 当前 = 3

impl CodecProfile {
    pub fn v3() -> Self;

    /// 首帧前用前 2,000 行样本计算一次，结果全程一致
    pub fn plan(&self, schema: &SchemaHandle, sample: &SampleStats) -> ColumnPlan;
}

pub struct SampleStats {
    pub rows: u32,
    pub ndv_ratio: Vec<f64>,        // NDV / rows
    pub monotonic_ratio: Vec<f64>,  // 递增比例
    pub run_ratio: Vec<f64>,        // 仅诊断展示，不参与 v2 决策
}
```

**默认行为**：`CodecProfile::v3()`；默认 4,000 行/帧；Zstd 稳态 **L6**（`STEADY_LEVEL = 6`），`/stream` 与 `/frames` 均 L6；分级通道（L19）保留但**默认关闭**；字典索引宽度按列基数选 Int8 / Int16 / Int32；样本 2,000 行；不读 run_ratio 做决策。
**v3 只含三项**：① 默认 4,000 行/帧；② Zstd 稳态 L6（`STEADY_LEVEL = 6`），分级通道默认关闭；③ 字典索引宽度按基数选 Int8 / Int16 / Int32。
**v4 备选（首期不做）**：跨帧字典复用、Int32 收窄、文本前缀 delta；以及 **40% / 50% 两档体积目标**——触发条件为「**有收益的浮点列编码**」，本期不做、不加配置项、不预留开关。
**L19 守护线（仅分级通道启用时适用）**：L19 必须走**阻塞线程池**，不占用 async 执行器；量化指标为体积 ≤65%、首屏 P50/P95 ≤600/1,000 ms、滚动 ≥55 FPS、补帧间隔 P95 ≤400 ms；**任一不达标即回退 L6 并记录，不再追 40%。**启用分级通道时文档须同时标注「带宽受限模式」、编码 P95 **116 ms**、并发上限 **4**。
**未知编码**：线上 `CodecId` 只允许 plain / dictionary / delta 三值；**全部未知值（含 RLE 保留值 4 及其他）**一律硬报错，统一使用 `SCS-SCHEMA-004`（`CODEC_PROFILE_UNSUPPORTED`）；该码是**客户端本地错误**（ADR §3.6），不出现在 wire `ErrorBody`、服务端不发送；`codec_id` 与 `codec_profile_version` 是 SDK `ScsError` 对象字段，由客户端从 SCHEMA 元数据填充；Rust 与 TS 双侧一致，不静默降级、不按 plain 解释。
**错误**：`SCS-SCHEMA-003`（仅 `SCHEMA_VERSION_UNSUPPORTED`）、`SCS-SCHEMA-004`（`CODEC_PROFILE_UNSUPPORTED`）。

### 2.4 `FrameConfig` / `FramePlan` — 分帧与字节预算

```rust
// 目标 API 草案 · 未实现 · 稳定级别：0.x 可能破坏
pub struct FrameConfig {
    pub first_frame_rows: u32, // 固定 1,000
    pub steady_rows: u32,      // 默认 4,000（省略 frame_rows 且无环境变量时）
    pub min_rows: u32,         // 合法区间下界 500（含）
    pub max_rows: u32,         // 合法区间上界 4,000（含）
    pub target_bytes: RangeInclusive<u32>, // 目标 256 KiB..=1 MiB；硬上限 8 MiB
}

impl FrameConfig {
    /// 开流时一次确定会话帧行数；首帧固定 1,000
    pub fn plan(&self, estimated_row_bytes: u32, is_first: bool) -> FramePlan;
}

pub struct FramePlan { pub rows: u32, pub estimated_bytes: u32 }
```

**决策时机（ADR v1.5 §3.7）**：会话帧行数在**开流时一次确定**，会话内固定，不逐帧调整。
**估算方法**：按 schema 物理列宽估算单行未压缩字节——定宽类型按 byte width；Utf8 / Binary 按采样平均长度 + 4 B offset；Bool 按 1 bit；Dictionary 按索引宽度（Int8 / Int16 / Int32）+ 字典摊销。
**默认与降档**：默认 4,000 行；若估算单帧 > 1 MB，按 **4,000 → 2,000 → 1,000 → 500** 逐档下调，直到 ≤ 1 MB；若估算 < 256 KB，**不下调也不上调**（保持 4,000）。
**目标体积**：单帧未压缩目标 **256 KB–1 MB**；**8 MiB 硬上限不变**，任何情况下不得突破。
**合法区间**：`frame_rows` 合法值为 **[500, 4,000] 任意整数，两端含**；UI 预设 500 / 1,000 / 2,000 / 4,000 **仅为 UI 预设，不是服务端唯一取值**。
**`/stream`**：首帧固定 1,000 行；其后一律使用会话帧行数；末帧可不满；请求带合法 `frame_rows` 时，**直接作为会话帧行数，不再二次估算**。
**`/frames`**：按请求 `frame_rows`（默认 2,000）返回单帧。
**环境变量**：`SPEEDTEAM_FRAME_ROWS` 未设置时不参与；设置则**覆盖会话估算结果**，仍受 [500, 4,000] 约束。
**实现约束**：客户端**不得假设帧行数恒定**（末帧可能不满），一律以帧头 `row_count` 为准。
**规划器边界**：本节 `FrameConfig` 是 SDK 写入端的参考实现；参考服务端仍以 ADR v1.5 §3.7 的 `FramePlanner` 为准，决策时机与估算方法一致。两者不要求逐行一致，客户端一律以帧头 `row_count` 为准。
**错误**：`SCS-FRAME-007`（行数越界）。

### 2.5 `StreamWriter` — 流写入端

```rust
// 目标 API 草案 · 未实现 · 稳定级别：staging
pub struct StreamWriter<W: AsyncWrite + Unpin> { /* ... */ }

impl<W: AsyncWrite + Unpin> StreamWriter<W> {
    pub async fn new(w: W, schema: SchemaHandle, cfg: StreamConfig) -> Result<Self, SdkError>;

    /// 流首以 SCHEMA 帧单独写一次 Arrow IPC schema；DATA 帧只带 schema_hash
    pub async fn write_schema(&mut self) -> Result<(), SdkError>;

    /// 写入一帧；下游 socket / 服务端有界队列满时 await（背压），不丢弃
    pub async fn write_batch(&mut self, batch: &RecordBatch) -> Result<FrameMeta, SdkError>;

    /// 空闲 10 s 时发送心跳帧
    pub async fn heartbeat(&mut self) -> Result<(), SdkError>;

    pub async fn finish(&mut self) -> Result<(), SdkError>;
}

pub struct StreamConfig {
    pub frame: FrameConfig,
    pub profile: CodecProfile,
    pub zstd_level: i32,          // 稳态 6（STEADY_LEVEL）；分级通道默认关闭
    pub queue_depth: usize,       // 默认 4（仅配置项；服务端实际容量 2）
    pub heartbeat_interval: Duration, // 10 s
}
```

**默认行为**：Zstd 稳态 L6（`STEADY_LEVEL = 6`；`/stream` 与 `/frames` 一致，分级通道默认关闭，见 §5.2）、profile v3、队列深度配置 4、心跳 10 s；写超时 300 s 由上层 HTTP 层配置。
**队列现状**：规格为 4 帧，现有服务端实现容量为 2；`queue_depth` 默认 4 仅作配置项，服务端实际按 2 运行。SDK 写入端自身不缓存帧、不做额外排队，背压以 socket 写阻塞为准。按 4 运行需一次服务端改动，已列入 §8.8 待办与风险。
**错误**：`SCS-FRAME-007`（帧参数越界）、`SCS-FRAME-004`（写出长度与 payload_len 不一致）。

### 2.6 `fetch_frames` — 分页降级通道

```rust
// 目标 API 草案 · 未实现 · 稳定级别：staging
pub async fn fetch_frames(
    client: &HttpClient,
    dataset: &str,
    offset: u64,
    frame_rows: u32, // 默认 2,000；[500, 4000] 任意整数，两端含；参数名不是 limit
) -> Result<FrameStream, SdkError>;
```

**默认行为**：`GET /api/v2/datasets/{dataset}/frames?offset=&frame_rows=`；`frame_rows` 默认 2,000，按请求值返回单帧，不再二次估算；与流式共用同一帧编码。
**响应构成**：正常响应 = 可选 SCHEMA 帧 + **1 个 DATA 帧** + `END` 帧；越界或空数据返回可选 SCHEMA 帧 + `END(complete)`，不返回 DATA 帧。控制帧（SCHEMA / HEARTBEAT / ERROR / END）最多各 1 个。
**并发**：允许客户端最多 3 个并发 `/frames` 请求支撑 SDK 内部预取；服务端无状态。
**参数映射**：SDK 对外统一使用 `offset`；`/stream` 查询参数名为 `from`，`/frames` 为 `offset`，由 SDK 映射，语义均为全表绝对行偏移。
**边界**：分页是降级与跳转通道，不是主路径；后续多帧批量需新增 `frames` 参数并升协议版本，不改现有语义。
**错误**：`SCS-NET-002`（HTTP 状态）、`SCS-FRAME-004`（响应帧不完整）。

### 2.7 `SdkError` — 统一错误

```rust
// 目标 API 草案 · 未实现 · 稳定级别：0.x 可能破坏
pub struct SdkError {
    pub code: ErrorCode,        // 见 §3
    pub layer: ErrorLayer,      // Schema | Frame | Decode | Network | Fallback
    pub retryable: bool,
    pub context: ErrorContext,  // frame_index / row_offset / http_status / schema_version
}

impl SdkError {
    pub fn user_message(&self) -> &'static str;
    pub fn http_status(&self) -> u16; // 仅服务端侧使用
}
```

**默认行为**：`retryable` 由错误码表固定；`user_message` 为文案，不含内部堆栈。
**错误**：无（错误本身不再抛错）。

### 2.8 `FrameObserver` — tracing 与指标

```rust
// 目标 API 草案 · 未实现 · 稳定级别：staging
pub trait FrameObserver: Send + Sync {
    fn on_frame(&self, meta: &FrameMeta);
    fn on_heartbeat(&self, at: Instant);
    fn on_backpressure(&self, waited: Duration, queued: usize);
}

pub struct FrameMeta {
    pub frame_index: u64, pub row_count: u32, pub row_offset: u64,
    pub compressed_bytes: u32, pub uncompressed_bytes: u32,
    pub encode_ms: f64, pub queue_wait_ms: f64,
}
```

**默认行为**：不安装全局 subscriber，只发出 `tracing` span 与事件；调用方自行接入。
**约定字段**：`trace_id`、`dataset`、`frame_index`、`row_offset`、`schema_version`、`codec_profile_version`。

---

## 3. 统一错误码表（草案）

### 3.1 错误对象与分层

- 分层前缀：`SCS-SCHEMA` / `SCS-FRAME` / `SCS-DECODE` / `SCS-SRV` / `SCS-NET` / `SCS-FALLBACK`，前三位固定表示层，便于日志检索；`SCS-SRV` 专供流内 ERROR 帧下发的服务端错误（v0.9 新增）。
- 所有错误对象必须携带：`code`、`layer`、`retryable`、`user_message`、`context`。
- **结构化上下文**：`SCS-SCHEMA-004` 的 `codec_id` / `codec_profile_version` 是 SDK `ScsError` 对象字段（客户端从 SCHEMA 元数据填充，不随 wire `ErrorBody` 传输）；`SCS-DECODE-005` 的 `required_bytes` / `available_bytes` 同属对象字段；帧与重试相关错误带 `frame_index` / `row_offset` / `schema_hash`。
- **命名对齐**：架构师口径中的 `ScsError` 即本文的 `SdkError` 错误对象（TS `SdkError` / Rust `SdkError`），两者字段一致，不新增第二套错误类型。
- **降级可观测**：任何自动降级（切 `/frames`、切主线程解码、降级 JSON）都必须发出事件，不允许静默；主线程解码降级对应 `decode-degraded` 事件。
- **双体系边界**：`SCS-*` 是 SDK 对外目录，wire ERROR 帧与 `protocol` crate 使用 ADR `ErrorCode`（SCREAMING_SNAKE_CASE）；两侧**不是 1:1 全集映射**：ERROR 帧只下发 `DATASET_READ_ERROR`、`SERVER_SHUTDOWN`、`INTERNAL_ERROR` 三个码，分别对应 `SCS-SRV-001/002/003`（映射表见 §3.2，唯一依据）；其余码（`PROTOCOL_*`、`CHECKSUM_MISMATCH`、`SCHEMA_VERSION_UNSUPPORTED` 等）全部由客户端本地检出（ADR §3.6 通道表），wire 不改。`SCS-SRV` 层属 SDK 目录扩展，不新增 wire 码、不改帧头与帧类型，协议版本仍为 1。`SCS-SCHEMA-004`（`CODEC_PROFILE_UNSUPPORTED`）同样是客户端本地码，wire 侧没有对应 `ErrorBody`，服务端不发送。
- **来源总则（ADR §3.6 通道表）**：流内 ERROR 帧只承载上述三个 wire 码，对应 `SCS-SRV-001/002/003`，错误对象必带原始 `wire_code` 与服务端 message；开流前拒绝走 HTTP 状态（当前仅 `SCS-SCHEMA-003` 的 409 路径）；其余一律客户端从字节流、响应头或计时检出。§3.2 的「来源」列按此三值标注。
- **UI 边界**：SDK 不弹 toast、不弹窗、不操作 DOM；业务根据 `code` / `layer` / 降级事件自行展示。

### 3.2 错误码

| 错误码 | 层 | 来源 | 触发条件 | 用户可读文案 | 业务侧处置建议 | 可重试资格 | 默认自动恢复 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| SCS-SCHEMA-001 | schema | 客户端本地 | 载荷前缀中的 schema_hash 与已缓存 schema 不一致 | 数据已更新，请刷新页面 | **不重试**；不占预算；上报 trace，由业务刷新页面或重新进入 | 否 | 否（不重试） |
| SCS-SCHEMA-002 | schema | 客户端本地 | Arrow IPC schema 消息无法解析 | 数据格式无法读取，请刷新页面 | 不做重试；上报 trace，降级 JSON 分页 | 否 | 否 |
| SCS-SCHEMA-003 | schema | 客户端本地 + 开流前 HTTP 409 | schema_version 超出客户端支持范围（首期仅支持 `[N]`）；或开流请求带 `max_schema_version`、服务端支持版本更高时被 **HTTP 409** 拒绝（非 ERROR 帧）；**只表示 schema 版本不支持，不再兼指 codec_profile** | 当前页面版本过旧，请升级后重试 | **硬失败**：提示升级，不降级、不重试、不渲染半截数据 | 否 | 否（硬失败） |
| SCS-SCHEMA-004 | schema | 客户端本地 | codec_profile 不受支持：`codec_profile_version` 不识别，或列 `codec_id` 为未知值（含 RLE 保留值 4 及其他）；判定数据来自 SCHEMA 元数据，**不进 wire `ErrorBody`、服务端不下发**（ADR §3.6） | 数据编码版本不兼容，请联系管理员 | **硬失败**：不按 plain 解释、不静默降级；`codec_id` / `codec_profile_version` 写入 SDK `ScsError` 对象，Rust / TS 双侧一致 | 否 | 否（硬失败） |
| SCS-SCHEMA-005 | schema | 客户端本地 | 列描述非法（重名、未知类型、ordinal 断裂） | 数据字段异常，请稍后重试 | 上报并降级；不要按列名猜测 | 否 | 否 |
| SCS-FRAME-001 | frame | 客户端本地 | magic 不匹配（非 `STRM`） | 数据通道异常，正在切换备用通道 | 不重试；丢弃当前流，按降级链处理 | 否 | 是（降级） |
| SCS-FRAME-002 | frame | 客户端本地 | 帧 version 不支持 | 数据通道异常，正在切换备用通道 | 不重试；记录版本号，按降级链处理 | 否 | 是（降级） |
| SCS-FRAME-003 | frame | 客户端本地 | 未知 frame_type | 收到未知数据块，已跳过 | 控制帧可忽略；数据帧不可忽略，不重试，累计 3 次降级 | 否 | 是（降级） |
| SCS-FRAME-004 | frame | 客户端本地 | payload_len 与实际读取不一致（响应截断/超长） | 数据块不完整，正在重试 | 该行区间走 `/frames` 重取；仍失败降级 | 是 | 是（受预算约束） |
| SCS-FRAME-005 | frame | 客户端本地 | crc32 校验失败 | 数据校验失败，正在重试 | 同上；记录 frame_index | 是 | 是（受预算约束） |
| SCS-FRAME-006 | frame | 客户端本地 | frame_index 未从 0 开始、单次响应内不连续，或重复/跳号；row_offset 不连续 | 数据顺序异常，正在重新同步 | 不重试；终止当前流，记录缺口区间，按降级链处理 | 否 | 是（降级） |
| SCS-FRAME-007 | frame | 客户端本地 | row_count 越界（首帧 ≠1,000，稳态超出 [500,4,000]） | 分帧参数异常，请联系管理员 | 服务端配置问题；客户端拒绝该帧并上报 | 否 | 否 |
| SCS-DECODE-001 | decode | 客户端本地 | Zstd 解压失败（含帧层数据损坏） | 数据解压失败，正在重试 | 该区间走 `/frames` 重取；仍失败降级 | 是 | 是（受预算约束） |
| SCS-DECODE-002 | decode | 客户端本地 | apache-arrow 解码失败（含主线程降级后的解码失败）；**不表示未知 CodecId**，未知 CodecId 归 `SCS-SCHEMA-004` | 数据解析失败，请刷新页面 | **硬报错**：不重试、不静默降级；附带 `schema_hash` 与 `frame_index` 上报 | 否 | 否（硬报错） |
| SCS-DECODE-003 | decode | 客户端本地 | dictionary 页缺失或 id 越界 | 数据字典缺失，正在重新同步 | 重新拉取 schema 与首帧；仍失败降级 | 否 | 是（重取） |
| SCS-DECODE-004 | decode | 客户端本地 | Worker 创建失败或运行中崩溃 | 后台解码不可用，已切换主线程解码 | **可恢复降级**：自动切主线程解码，发 `decode-degraded` 事件（携带 004、失败原因、环境信息），会话继续；主线程解码失败复用 `SCS-DECODE-002`；禁止静默切换 | 否 | 是（主线程解码） |
| SCS-DECODE-005 | decode | 客户端本地 | 单帧所需内存超出窗口预算：先释放不可见帧，仍不足以容纳该帧 | 数据量超出内存预算，无法渲染该区间 | **硬错误**：不重试、不自动降级；`required_bytes` / `available_bytes` 写入 SDK `ScsError` 对象，由业务决定刷新或缩列 | 否 | 否（硬错误） |
| SCS-SRV-001 | server | 服务端·流内 ERROR 帧 | 流内 ERROR 帧携带 wire `DATASET_READ_ERROR`（服务端读取数据集失败） | 数据读取失败，请稍后重试 | 错误对象带原始 `wire_code` 与服务端 message（detail）；按现有降级链处理，不新增重试 | 否 | 否 |
| SCS-SRV-002 | server | 服务端·流内 ERROR 帧 | 流内 ERROR 帧携带 wire `SERVER_SHUTDOWN`（服务端关闭/重启） | 服务暂时不可用，请稍后重试 | 同上；可提示稍后重试，不自动重连 | 否 | 否 |
| SCS-SRV-003 | server | 服务端·流内 ERROR 帧 | 流内 ERROR 帧携带 wire `INTERNAL_ERROR`（服务端内部错误） | 服务异常，请稍后重试 | 同上；附带服务端 message 与 trace 上报 | 否 | 否 |
| SCS-NET-001 | network | 客户端本地 | DNS/TCP/TLS 连接失败（流尚未建立） | 网络连接失败，请检查网络 | 不重试；直接降级或展示重试入口，不计预算 | 否 | 是（降级） |
| SCS-NET-002 | network | 客户端本地 | HTTP 5xx（4xx 不在重试范围） | 服务暂时不可用，请稍后重试 | 仅 5xx 可重试；401/403 交由业务登录流程 | 是（仅 5xx） | 是（仅 5xx，受预算约束） |
| SCS-NET-003 | network | 客户端本地 | Content-Type 不是 stream v1 | 服务返回格式异常，已切换备用通道 | 不重试；直接降级分页 | 否 | 是（降级） |
| SCS-NET-004 | network | 客户端本地 | 5 s 内未收到首帧 | 加载超时，已切换分页模式 | 直接切 `/frames`；不计重试预算 | 否 | 是（降级） |
| SCS-NET-005 | network | 客户端本地 | chunked 流提前结束或空闲超时（连接中断） | 连接中断，正在恢复 | 关闭流，从最后完整帧的下一行 offset 切 `/frames`，仅一次；切换不计预算 | 是（切分页，仅一次） | 是（切分页） |
| SCS-NET-006 | network | 客户端本地 | 调用方 abort | 已取消加载 | 不算错误，不弹提示、不上报 error、不计预算 | — | — |
| SCS-FALLBACK-001 | fallback | 客户端本地 | 流式能力缺失（WebAssembly / ReadableStream 不可用） | 当前浏览器不支持流式加载，已切换兼容模式 | 转分页；Worker 缺失不属于本码，走 `SCS-DECODE-004` 主线程降级，会话继续 | 否 | 视缺失项 |
| SCS-FALLBACK-002 | fallback | 客户端本地 | 分页通道失败 | 分页加载失败，请重试 | 转 JSON v1；不再重试分页 | 否 | 是（转 JSON） |
| SCS-FALLBACK-003 | fallback | 客户端本地 | JSON v1 也失败 | 加载失败，请稍后重试 | 终止自动恢复，展示统一错误态 | 否 | 否 |
| SCS-FALLBACK-004 | fallback | 客户端本地 | 配置禁用降级（`fallback: 'none'`） | 流式加载不可用，请联系管理员 | 按业务配置处理，不自动恢复 | 否 | 否 |
| SCS-FALLBACK-005 | fallback | 客户端本地 | 整表重试预算耗尽（3 次） | 加载多次失败，已切换基础模式 | 已降级 JSON；发 `budget-exhausted` 事件，由业务决定提示方式 | 否 | 是（降级 JSON） |

> 「可重试资格」按 §3.3 定稿口径标注；具体次数与整表预算以 §3.3 为准。
> 表中「自动恢复」是默认值，业务可通过配置调整；`staging` 期间可变更。
> 「来源」三值（依据 ADR-0001 §3.6 通道表）：`客户端本地` = 客户端从字节流、响应头或计时检出；`服务端·开流前 HTTP` = 开流请求被 HTTP 状态拒绝；`服务端·流内 ERROR 帧` = 服务端在流内下发 ERROR 帧。表内 31 行（含 3 个 `SCS-SRV`）已全部定稿，无「待确认」；对外错误码 30 个（`SCS-NET-006` 为控制路径，不计入，见 §3.4）。
> 流内 ERROR 帧只承载 `DATASET_READ_ERROR`、`SERVER_SHUTDOWN`、`INTERNAL_ERROR` 三个 wire 码，分别对应 `SCS-SRV-001/002/003`（映射表见下）；收到时错误对象必带原始 `wire_code` 与服务端 message（detail），不丢信息。
> SCS-FRAME 层不设「空闲超时」码：客户端无法区分空闲超时与连接中断，两者处置相同，统一按 `SCS-NET-005` 处理；服务端若需诊断信息，放 ERROR 帧的 NET 类 detail，不新增码。
> 目录内不留「保留但未实现」的码；覆盖要求与计数口径见 §3.4。

**wire 码 → SCS 码映射（唯一依据）**

| wire `ErrorCode` | SCS 码 | 来源 | 说明 |
| --- | --- | --- | --- |
| `DATASET_READ_ERROR` | `SCS-SRV-001` | 服务端·流内 ERROR 帧 | 服务端读取数据集失败 |
| `SERVER_SHUTDOWN` | `SCS-SRV-002` | 服务端·流内 ERROR 帧 | 服务端关闭/重启 |
| `INTERNAL_ERROR` | `SCS-SRV-003` | 服务端·流内 ERROR 帧 | 服务端内部错误 |

> 除上表三行外，任何 wire `ErrorCode` 都不按 ERROR 帧下发理解：`PROTOCOL_*`、`CHECKSUM_MISMATCH`、`SCHEMA_VERSION_UNSUPPORTED`、`SCHEMA_HASH_MISMATCH` 等均为客户端检出后的协议侧枚举名。
> 新增 `SCS-SRV` 层不改 wire：服务端仍只发这三个 wire 码，36 B 帧头、帧类型编号与协议版本（1）均不变。

### 3.3 重试语义（已定稿，ADR-0001 v1.4）

**总则**：流式连接不重开，不做流内重放；重试只发生在 `/frames` 通道，降级与重试分开计数。

**流内可重试错误**：HTTP 5xx、连接中断、响应截断、CRC32 失败、解压失败。
- 关闭当前流，从最后完整帧的下一行 `row_offset` 切到 `/frames`，**只切一次**。
- 该切换属于降级，不是重试，**不计入整表预算**；若没有完整帧，从原请求的起始行开始。
- 缺口帧身份为 `schema_hash:row_offset:row_count`，重取同一行区间。

**`/frames` 重试**：
- 每帧最多 1 次重试（共 2 次尝试），仅限上述五类错误。
- 重试请求使用同一 `offset` + `frame_rows`；单帧两次尝试均失败即停止该帧，按降级链处理。
- 整表会话共享 **3 次**重试预算，跨帧共享；耗尽后抛 `SCS-FALLBACK-005`、发出 `budget-exhausted` 事件，降级 JSON，不再重试。

**不计预算**：
- 流式 → `/frames` 的切换（只一次）。
- `abort`。
- 5 s 首帧超时：直接走 `/frames`，不重试、不计预算。

**一律不重试**：
- 4xx（含 401/403/404/429）。
- `SCS-SCHEMA-003`（wire `SCHEMA_VERSION_UNSUPPORTED`）。
- `SCS-SCHEMA-004`（客户端本地错误，ADR §3.6，不进 wire `ErrorBody`）与 `SCS-DECODE-005`（内存预算硬错误）：重试不改变原因。
- `SCHEMA_HASH_MISMATCH`（对应 `SCS-SCHEMA-001`）。
- `PROTOCOL_*`（对应 `SCS-FRAME-001/002/003` 等协议/格式错误）。

| 场景 | 动作 | 次数 | 计入预算 |
| --- | --- | --- | --- |
| 流内 5xx / 连接中断 / 截断 / CRC32 / 解压失败 | 关闭流，切 `/frames` | 仅 1 次 | 否 |
| `/frames` 单帧同类错误 | 重取同一帧 | 每帧 1 次（共 2 次尝试） | 是 |
| 整表会话 | 跨帧共享 | 3 次 | — |
| 5 s 首帧超时 | 直接 `/frames` | 0 | 否 |
| abort | 停止 | 0 | 否 |
| 4xx / `SCS-SCHEMA-003` / `SCS-SCHEMA-004` / `SCS-DECODE-005` / `SCHEMA_HASH_MISMATCH` / `PROTOCOL_*` | 不重试，按错误码处置 | 0 | 否 |

> 预算耗尽时 SDK 只抛 `SCS-FALLBACK-005` + `budget-exhausted` 事件，不弹 toast/弹窗、不操作 DOM；展示由业务决定。
> 主线程解码降级（`SCS-DECODE-004`）不是重试：不计预算，也不改变会话的降级层。

### 3.4 错误码覆盖规则（对外目录准入）

1. 凡出现在对外目录（`ERROR_CATALOG` 与错误码文档）里的码，**至少要有 1 个行为断言用例**（触发该码并断言 `code` / `layer` / `context` 关键字段）。
2. 只能映射、无法在 SDK 内触发的码（如纯 wire 侧错误），也必须断言「wire `ErrorCode` → `SCS-*`」映射正确，不接受「文档写了但代码没有对应分支」。
3. 补不了用例的码**从目录移除**，并在 Migration 文档注明移除项与替代路径；目录内不留「保留但未实现」的码。
4. 新增码必须同时提交：错误码表行、`ERROR_CATALOG` 条目、至少 1 个行为断言用例、文档条目；四项缺一不予合入。
5. CI 校验：错误码枚举数量 = `ERROR_CATALOG` 条目数 = 错误码文档条目数 = 断言用例覆盖的码集合（以上均**不含控制路径** `SCS-NET-006`）。
6. **计数口径**：对外错误码数 = §3.2 表内行数 − 控制路径行数。`SCS-NET-006`（调用方 abort）是控制路径、不是错误码，不计入覆盖统计。当前 §3.2 表内 31 行（含 `SCS-SRV-001`～`003`），对外错误码 **30 个**，该数字须与实现侧 `ERROR_CATALOG` 的非控制项数量一致。

---

## 4. TS 包核心入口（8 个）

```ts
// 目标 API 草案 · 未实现 · 不可安装即用
```

### 4.1 `createStreamClient`

```ts
// 目标 API 草案 · 未实现 · 稳定级别：0.x 可能破坏
export interface ClientConfig {
  baseUrl?: string;                 // 默认 ''（同源）
  firstFrameTimeoutMs?: number;     // 默认 5000
  fallback?: 'auto' | 'paged' | 'json' | 'none'; // 默认 'auto'
  retry?: { perFrame?: number; total?: number; backoffMs?: number; jitter?: boolean }; // 1 / 3 / 300 / true
  decoder?: { worker?: boolean; workerUrl?: string }; // true / 包内独立 chunk
  onEvent?: (event: StreamEvent) => void; // 降级 / 重试 / 预算耗尽；不含任何 UI 行为
}

export type StreamEvent =
  | { kind: 'retry'; code: string; attempt: number; frameRows: number }
  | { kind: 'fallback'; from: 'stream' | 'paged'; to: 'paged' | 'json'; code: string }
  | { kind: 'decode-degraded'; code: 'SCS-DECODE-004'; reason: string; env: { workerSupported: boolean; hardwareConcurrency: number; userAgent: string } }
  | { kind: 'budget-exhausted'; total: 3 }
  | { kind: 'error'; error: SdkError };

export function createStreamClient(config?: Partial<ClientConfig>): StreamClient;
```

**默认行为**：零配置可用；`baseUrl` 默认同源，`Accept: application/vnd.speedteam.arrow-stream;v=1`，首帧 5 s 超时，降级顺序 流 → 分页 → JSON；重试按 §3.3 定稿（每帧 1 次、整表 3 次），仅限五类错误。
**内置预取与窗口**：SDK 内部默认常速预取 2 帧、快速滚动（>3 屏/s）3 帧，内存保留当前帧 ±3；不对外暴露 `prefetch` / `window` 参数，接入方零配置即可用。预取与窗口只影响内部调度，不改变帧顺序。
**错误**：配置非法时同步抛 `SCS-FRAME-007` / `SCS-SCHEMA-005`。

### 4.2 `client.open`

```ts
// 目标 API 草案 · 未实现 · 稳定级别：staging
export interface OpenOptions {
  columns?: string[];   // 默认全部列
  offset?: number;      // 默认 0
  signal?: AbortSignal;
  mode?: 'auto' | 'stream' | 'paged'; // 默认 'auto'
}

export interface StreamClient {
  open(dataset: string, options?: OpenOptions): Promise<StreamSession>;
}

export interface ColumnView {
  name: string;
  type: string;                 // Arrow 类型的字符串名，不暴露 Arrow 对象
  values: TypedArray | string[];
  nulls?: Uint8Array;
}

export type TypedArray =
  | Int8Array | Uint8Array | Int16Array | Uint16Array
  | Int32Array | Uint32Array | Float32Array | Float64Array
  | BigInt64Array | BigUint64Array;

export interface DecodedFrame {
  columns: ColumnView[];
  rowCount: number;
  schemaHash: string;           // 8 B，16 进制展示
}

export interface StreamSession {
  readonly schema: CachedSchema;
  readonly mode: 'stream' | 'paged' | 'json';
  next(): Promise<FrameResult | null>;
  frames(): AsyncIterable<DecodedFrame>;
  abort(reason?: string): void;
  retry(options?: { fromRow?: number; mode?: 'auto' | 'paged' }): Promise<void>;
  close(): void;
}
```

**默认行为**：`mode: 'auto'`；5 s 未收首帧自动切 `paged`；`next()` 返回 `null` 表示流结束；对外只暴露 `ColumnView` 与 typed array。对外参数 `offset`，`/stream` 请求写 `from`，由 SDK 映射。开流请求带 `max_schema_version`；服务端支持的 `schema_version` 更高时返回 **HTTP 409**，客户端抛 `SCS-SCHEMA-003`（硬失败，不重试、不降级；该路径不是 ERROR 帧）。
**错误**：`SCS-NET-004` 触发降级而非抛出；降级后仍失败抛 `SCS-FALLBACK-003`。

### 4.3 `session.next` / `session.frames`

```ts
// 目标 API 草案 · 未实现 · 稳定级别：staging
export interface FrameResult {
  header: FrameHeader;      // 来自 generated 类型
  frame: DecodedFrame;      // ColumnView + typed array
  meta: { compressedBytes: number; decompressMs: number; decodeMs: number };
}
```

**默认行为**：按帧顺序产出；内部用 `apache-arrow` 的 `RecordBatchReader` 增量解码，但公共 API 不返回 Arrow 对象，只出 `ColumnView`；SDK 内部保留当前帧 ±3 的引用，超出即释放内部引用，不缓存整表；交出的帧由调用方持有，`close()` 释放全部内部引用。
**错误**：`SCS-FRAME-*`、`SCS-DECODE-*`。

### 4.4 `session.abort`

```ts
// 目标 API 草案 · 未实现 · 稳定级别：staging
abort(reason?: string): void;
```

**默认行为**：立即取消 fetch 与 Worker 任务，释放 SDK 内部缓冲；不触发重试、不上报 error、不计整表预算；后续 `next()` 立即结束。
**错误**：仅产生 `SCS-NET-006`（可忽略）。

### 4.5 `session.retry`

```ts
// 目标 API 草案 · 未实现 · 稳定级别：staging
retry(options?: { fromRow?: number; mode?: 'auto' | 'paged' }): Promise<void>;
```

**默认行为**：不做流内重试、不重开流；从最后完整帧的下一行 `row_offset` 走 `/frames`，帧身份为 `schema_hash:row_offset:row_count`；仅 §3.3 列出的五类错误具备重试资格。
**重试预算（已定稿，ADR v1.4）**：`/frames` 每帧 1 次（共 2 次尝试）；整表会话共享 3 次；耗尽抛 `SCS-FALLBACK-005` 并降级 JSON；流→分页切换、abort、5 s 首帧超时不计预算。默认退避 300 ms + jitter。
**错误**：续拉失败抛 `SCS-FALLBACK-002`；预算耗尽抛 `SCS-FALLBACK-005`。

### 4.6 `createArrowDecoder`

```ts
// 目标 API 草案 · 未实现 · 稳定级别：staging
export function createArrowDecoder(options?: {
  worker?: boolean;          // 默认 true；false 仅供调试/测试
  workerUrl?: string;        // 覆盖包内独立 chunk，供业务自托管
}): ArrowDecoder;

export interface ArrowDecoder {
  push(frame: WireFrame): Promise<DecodedFrame>; // 跨 Worker 只传 ArrayBuffer
  dispose(): void;
}
```

**默认行为**：独立 chunk Worker（`new Worker(new URL('./decoder.worker.ts', import.meta.url), { type: 'module' })`），Zstd 在 Worker 解压，`ArrayBuffer` transfer 回主线程；SSR 环境不启动 Worker；`apache-arrow` 与 `fzstd` 为直接依赖并锁精确版本，不设 peer 依赖。
**调试回退**：`worker: false` 仅用于调试/测试，不是默认能力；文档需注明它不满足 55 FPS 指标。
**错误**：`SCS-DECODE-001`、`SCS-DECODE-004`（Worker 创建失败或崩溃时自动切主线程解码，发 `decode-degraded` 事件，会话继续）、`SCS-DECODE-002`（主线程解码失败）。

### 4.7 `loadSchema` / `getSchemaCache`

```ts
// 目标 API 草案 · 未实现 · 稳定级别：staging
export function loadSchema(input: {
  schemaBytes: ArrayBuffer;
  schemaHash: string;   // 8 B，16 进制；客户端不重算、只做不透明比较
  cache?: SchemaCache;
}): Promise<CachedSchema>;

export interface CachedSchema {
  schemaVersion: number;
  schemaHash: string;   // 8 B，16 进制
  columns: ReadonlyArray<ColumnDescriptor>;
}

export function getSchemaCache(): SchemaCache; // 进程内 LRU，默认容量 8
```

**默认行为**：按 `schema_hash` 缓存；运行期解析一次；不做静态列类型生成。
**错误**：`SCS-SCHEMA-002`、`SCS-SCHEMA-001`。

### 4.8 `toSdkError` / `ERROR_CATALOG` / generated 类型

```ts
// 目标 API 草案 · 未实现 · 稳定级别：0.x 可能破坏（catalog）/ 计划稳定（generated）
export function toSdkError(e: unknown): SdkError;
export const ERROR_CATALOG: Readonly<Record<ErrorCode, ErrorMeta>>;
export const SUPPORTED_SCHEMA_VERSIONS: readonly number[]; // 首期 [1]，不做 N-1

// 由 ts-rs 构建期生成，产物提交到 packages/protocol-ts
import type { FrameHeader, ControlMessage, ErrorPayload } from '@speedteam/stream-client/generated';
```

**默认行为**：未知异常统一映射为 `SCS-FALLBACK-003`，保留 `cause`；`ERROR_CATALOG` 必须覆盖全部错误码（CI 校验）；wire 侧只有 `DATASET_READ_ERROR` / `SERVER_SHUTDOWN` / `INTERNAL_ERROR` 会随 ERROR 帧到达，其余 wire 码名（`PROTOCOL_*`、`CHECKSUM_MISMATCH`、`SCHEMA_VERSION_UNSUPPORTED` 等）只是协议侧枚举名，由客户端检出后映射到对应 `SCS-*`；`SCS-SCHEMA-004`（`CODEC_PROFILE_UNSUPPORTED`）为客户端本地码，不接收服务端 `ErrorBody`（ADR §3.6）。三个 ERROR 帧码对应 `SCS-SRV-001/002/003`（映射表见 §3.2，唯一依据）；目录准入与断言要求见 §3.4。
**错误**：无。

---

## 5. 默认行为汇总（必须与实现一致）

### 5.1 默认帧参数

| 项 | 默认值 | 硬约束 |
| --- | --- | --- |
| 首帧行数 | 1,000 | 固定 |
| 稳态行数 | 4,000（省略 `frame_rows` 且未设 `SPEEDTEAM_FRAME_ROWS` 时） | [500, 4,000] 任意整数，两端含；UI 预设 500/1,000/2,000/4,000 仅为 UI 预设 |
| 单帧未压缩预算 | 256 KB–1 MB | 8 MiB 硬上限不变；估算 >1 MB 按 4,000→2,000→1,000→500 降档；<256 KB 不调整 |
| 环境变量 `SPEEDTEAM_FRAME_ROWS` | 未设置时不参与 | 设置则覆盖会话估算结果，仍受 [500, 4,000] 约束 |
| 心跳 | 10 s | 空闲超时 ≥60 s；空闲超时按连接中断处理（见 §3.2 注），不单列错误码 |
| 预取 / 窗口（SDK 内置） | 常速 2 帧 / 快速 3 帧（>3 屏/s）、当前帧 ±3 | **SDK 内部实现，不对外暴露参数**；零配置生效，不改帧顺序 |
| 分页参数 | `offset` + `frame_rows`（默认 2,000；[500, 4,000]） | 正常响应 = 可选 SCHEMA + 1 DATA + END；越界/空数据 = 可选 SCHEMA + END(complete) |
| 分页并发 | 最多 3 个 `/frames` 请求 | 服务端无状态 |
| 队列深度 | `queue_depth` 默认 4（仅配置项） | 服务端实际容量 2；按 4 运行需服务端改动（§8.8）；SDK 写入端不缓存帧，读取端保留 ±3 帧窗口 |
| 写超时 | 300 s | 服务端 |
| 重试（已定稿） | `/frames` 每帧 1 次、整表 3 次；流式不重开 | 仅 §3.3 五类；切换/abort/首帧超时不占预算；耗尽降级 JSON |

### 5.2 默认 profile

- `codec_profile v3`：只含三项——① 默认 4,000 行/帧（省略 `frame_rows` 且未设 `SPEEDTEAM_FRAME_ROWS` 时）；② Zstd 稳态 **L6**（`STEADY_LEVEL = 6`），`/stream` 与 `/frames` 一致，分级通道（L19）保留但**默认关闭**；③ 字典索引宽度按基数选 Int8 / Int16 / Int32。编码仍是 dictionary / delta / plain，**不含 RLE**；样本 2,000 行；run_ratio 仅展示、不参与决策。
- **分级通道（默认关闭）**：启用时对外称「**带宽受限模式**」，文档须标注**编码 P95 116 ms、并发上限 4**；不做默认路径，也不作为零配置能力宣传。
- **L19 守护线（仅分级通道启用时适用）**：L19 必须走阻塞线程池、不占 async 执行器；指标口径为体积 ≤65%、首屏 P50/P95 ≤600/1,000 ms、滚动 ≥55 FPS、补帧间隔 P95 ≤400 ms；任一不达标即回退 L6 并记录，体积门槛仍是 65%。
- **v4 备选（首期不做）**：跨帧字典复用、Int32 收窄、文本前缀 delta；以及 **40% / 50% 两档体积目标**，触发条件为「有收益的浮点列编码」。均不新增配置项、不预留开关。
- `plain` 与 Zstd 9 仅作对照实验，不作为默认。

### 5.3 默认降级策略

```
流式（5 s 未收首帧 / 流内五类错误 / Content-Type 不符 / 流中断）
  → 分页 /frames（offset + frame_rows；每次 = 可选 SCHEMA + 1 DATA + END；越界/空数据 = 可选 SCHEMA + END(complete)）
  → 整表重试预算耗尽（SCS-FALLBACK-005 / budget-exhausted）
  → JSON v1 分页
  → 统一错误态（SCS-FALLBACK-003）
```

- 业务可用 `fallback: 'none' | 'paged' | 'json'` 收窄；`none` 时不自动恢复。
- Worker 创建失败或崩溃不进入本降级链：切主线程解码并发 `decode-degraded`（`SCS-DECODE-004`），会话继续；主线程解码失败复 `SCS-DECODE-002`，按硬报错处理。
- 内存预算不足（`SCS-DECODE-005`）为硬错误：先释放不可见帧，仍不足即抛错，不重试、不自动降级。
- 取消（abort）不触发降级、不计重试预算；5 s 首帧超时不算重试、直接分页。
- 不做流内重试、不重开流；中断后从最后完整帧的下一行 offset 切 `/frames`，仅一次。
- 重试定稿：`/frames` 每帧 1 次、整表 3 次；耗尽降级 JSON；4xx、`SCS-SCHEMA-003`、`SCS-SCHEMA-004`、`SCS-DECODE-005`、`SCHEMA_HASH_MISMATCH`、`PROTOCOL_*` 不重试。
- 预算耗尽只抛错误码 + 事件；toast/弹窗/占位由业务实现，SDK 不操作 DOM。

### 5.4 默认解码与打包

- Worker：默认独立 chunk，`new Worker(new URL('./decoder.worker.ts', import.meta.url), { type: 'module' })`；`workerUrl` 可覆盖；SSR 不启动。
- 依赖：`apache-arrow` 与 `fzstd` 为直接依赖，锁精确版本，不设 peer 依赖；不暴露 Arrow 对象。
- 主线程解码：Worker 创建失败或崩溃时自动切换，并发 `decode-degraded` 事件（可观测，禁止静默）；`worker: false` 仍仅作显式调试/测试选项，不视为降级、不发事件，且不满足 55 FPS 指标。
- 背压：不引入应用层 ACK；沿用 TCP/HTTP2 流控 + 服务端有界队列（规格 4、实现 2）；客户端预取（常速 2 / 快速 3 帧）与 ±3 帧窗口由 SDK 内部实现，零配置、不对外暴露参数。
- schema_hash：8 B u64 LE，SHA-256 前 8 字节；载荷前缀 4 B 字段为 `uncompressed_len`（`meta()` 为别名）。

---

## 6. 开发者体验的可验收标准（3 条）

| # | 标准 | 测量方法 | 通过线 |
| --- | --- | --- | --- |
| DX-1 | 15 分钟内跑通 Quickstart | 招 6 名未接触过本 SDK 的工程师，从空目录开始，只允许看文档与示例；记录「拿到首屏数据」耗时，中途求助即失败 | ≥5/6 人在 15 min 内完成，中位数 ≤10 min，且用**原生列表**渲染出第一屏（不是组件） |
| DX-2 | 零配置默认可用 | `createStreamClient()` + `open(dataset)` 不传任何配置，在样例服务上跑通 | 必填配置项 = 0；预取（2/3 帧）与 ±3 帧窗口由 SDK 默认提供，业务无需实现；默认值全部在 API Reference 列出；无环境变量依赖；默认路径与协议版本可被覆盖 |
| DX-3 | 每个错误码有原因和处置 | 遍历 `ERROR_CATALOG` 与实际抛错路径，核对错误码文档与断言用例 | 覆盖率 100%；每个码都有触发条件、用户文案、业务处置、是否自动恢复；每个码至少 1 个行为断言用例（仅映射的码断言映射正确，见 §3.4）；CI 断言「枚举值 = 文档条目 = 用例覆盖集合」 |

> 状态说明：DX-1/2/3 是 v1.0 验收门槛；本轮 SDK 未实现，**不可验收**，文档只写方法与目标，不承诺现状。

> DX-1 的「第一屏」定义：首帧 `ColumnView` 到手后，用业务自己的 `<ul>/<table>` 渲染出可视区域行，不要求虚拟滚动。

---

## 7. 版本与兼容策略

### 7.1 版本维度

| 维度 | 取值（首期） | 变更规则 |
| --- | --- | --- |
| 协议/流格式 `protocol_version` | v1 | 变更需架构师评审，端点路径同步升级 |
| 帧格式 `frame_version` | 1 | 帧头 version 字段；类型编号、`frame_index` 起点以 ADR-0001 v1.4 §3.1 为准，`uncompressed_len` 字段以 §3.2 为准；不兼容即 +1 |
| schema `schema_version` | 1 | 破坏性变更由架构师评审并 +1（§9.1） |
| 编码规则 `codec_profile_version` | 3 | 规则表变更即 +1，附迁移说明；v3 只含三项（4,000 行/帧、Zstd 稳态 L6 且分级默认关闭、字典索引宽度自适应） |
| Rust crate / TS 包版本 | 0.x（未发布；接口冻结后首个对外版本号为 **1.0.0**） | 见 7.2 |

### 7.2 0.x 期间规则

1. 破坏性变更只允许发生在 **minor**（0.1 → 0.2）；patch 仅修复与文档。
2. 任何破坏性变更必须在 CHANGELOG 顶部标注 `BREAKING`，附「旧写法 → 新写法」片段与影响范围。
3. `staging` 入口可随时变更，但需在 CHANGELOG 标注 `STAGING`，不视为破坏性。
4. 标记 `0.x 可能破坏` 的入口，删除前至少保留 1 个 minor 的废弃期（可用 `@deprecated` / Rust `#[deprecated]`）。
5. 包版本与 `schema_version` 不绑定：包升级不代表数据契约升级。
6. wire 格式冻结后不做静默变更：`magic` 改为其他值属 wire 破坏性变更，必须等协议 v2；不得借包版本发布顺手修改。
7. 帧类型编号（1=SCHEMA…5=END）、`frame_index` 从 0 开始、`uncompressed_len` 字段名为 ADR-0001 v1.4 冻结口径；SDK 包不得自行改号或改名。

### 7.3 兼容矩阵（草案）

| 包版本 | 支持 protocol | frame_version | schema_version | codec_profile | 说明 |
| --- | --- | --- | --- | --- | --- |
| 0.x（首期） | v1 | 1 | 仅 N（当前 1） | 3 | 草案阶段，入口分级见 §1 |
| 1.0（待冻结） | v1 | 1 | 仅 N（当前 1） | 3 | 冻结条件见 7.4；N-1 对外发布前再评估 |

- 客户端启动时必须声明支持集（`SUPPORTED_SCHEMA_VERSIONS = [N]`，当前 `[1]`），只保留当前版本，不做 N-1 双解析路径。
- 不匹配时抛 `SCS-SCHEMA-003` 并**硬失败**，提示升级；不静默降级、不渲染半截数据。
- 灰度顺序固定为**客户端先发、服务端后升 `schema_version`**；升版前确认最小客户端版本。
- `codec_profile_version` 由服务端下发；客户端不识别时抛 `SCS-SCHEMA-004`（`CODEC_PROFILE_UNSUPPORTED`，客户端本地码），列 `codec_id` 出现未知值同样抛 004，`codec_id` 与 `codec_profile_version` 写入 SDK `ScsError` 对象（由客户端从 SCHEMA 元数据填充，不走 wire `ErrorBody`）。

### 7.4 v1.0 冻结条件与冻结声明（三条已达成）

必须同时满足以下 **3 条**：

1. **fixture 实测**：在 500 万 × 30 列 fixture 上跑体积 / 首屏 / FPS 三项（口径同《需求说明与功能清单》v0.3 §8：体积 **≤基线 65%** 且首屏 ≤1 MB；A 档 P50 ≤600 ms、P95 ≤1,000 ms；60 s 平均 ≥55 FPS、P95 ≤20 ms、长任务 ≤2、掉帧 ≤5%、heap ≤300 MB），并记录环境（服务端 8 vCPU / 16 GB、Ubuntu 24.04；客户端 Chrome 131、8 vCPU / 16 GB、1920×1080、A 档 100 Mbps / 30 ms）。
2. **错误码覆盖**：对外目录内所有码满足 §3.4 覆盖规则——每个码至少 1 个行为断言用例，仅映射的码断言映射正确，目录中无「保留但未实现」的码。
3. **003 / 004 双侧一致**：`SCS-SCHEMA-003` 只表示 `SCHEMA_VERSION_UNSUPPORTED`、`SCS-SCHEMA-004` 只表示 `CODEC_PROFILE_UNSUPPORTED`（含未知 CodecId 与 RLE 保留值 4），Rust 与 TS 的判定条件、SDK `ScsError` 对象字段（`codec_id` / `codec_profile_version`，客户端本地填充）与行为一致。

> 条件 1 的达成证据以 §7.5 留档数据为准（commit `ae82853` / `6246078`）：体积 60.60% ≤65%、首屏 P50/P95 361/384 ms、FPS 57.83–59.84 且 longtask 0、补帧间隔 P95 38.53 ms。该次运行的环境与 §8 基线存在偏差（§7.6），因此**结论按架构师终审成立，基线复测作为对外发布前 gate**，不再是冻结前提。
> 文档评审、DX-1/2/3、P0/P1 缺陷、业务侧接入验证与 wire golden 测试保留为发布前检查清单，不属于冻结条件。

#### v1.0 冻结声明

1. **三项指标在 65% 口径下通过**：体积 1,920,492 B / 基线 3,169,172 B = **60.60%**（≤65%）；首屏 P50/P95 **361 / 384 ms**（≤600 / ≤1,000 ms）；滚动 **FPS 57.83–59.84**、longtask 0（≥55）；补帧间隔 P95 **38.53 ms**（≤400 ms）。数据与口径见 §7.5。
2. **30 个对外错误码全部有行为断言**：`SCS-SCHEMA` 5、`SCS-FRAME` 7、`SCS-DECODE` 5、`SCS-SRV` 3、`SCS-NET` 6、`SCS-FALLBACK` 5，合计 31 行 − 1 个控制路径（`SCS-NET-006` abort）= **30 个**，每个码 ≥1 个行为断言用例，仅映射的码断言映射正确，目录内无「保留但未实现」的码（规则见 §3.4）。
3. **003 / 004 双侧一致**：`SCS-SCHEMA-003` = `SCHEMA_VERSION_UNSUPPORTED`、`SCS-SCHEMA-004` = `CODEC_PROFILE_UNSUPPORTED`（含未知 CodecId 与 RLE 保留值 4），Rust 与 TS 的判定条件、`ScsError` 字段（`codec_id` / `codec_profile_version`，客户端本地填充）与行为一致。

**冻结范围与后续变更**：冻结对象为 wire 协议（36 B 帧头、12 B 载荷前缀、帧类型 1–5、CRC32 范围、`from` / `offset` 参数语义）与公共接口（§2、§4 的 16 个入口及 §3 错误码语义）。冻结后任一项变更必须：
- 升 `schema_version` 或 `protocol_version`（wire 类），或走 minor 破坏性变更流程（接口类，见 §7.2）；
- 经架构师评审并附迁移说明；
- 同步更新本文档、文档骨架、ADR 与兼容矩阵。

仅措辞、示例、排版类修正不触发升版。

**冻结不等于发布**：两个包**未实现、未发布、不可安装即用**；接入文档仅为骨架，DX-1/2/3 尚未验收。冻结点只是「接口不再改变」的承诺起点。

### 7.5 正式留档数据（v1.0 冻结依据）

来源：commit `ae82853` / `6246078`（本轮正式留档）；生成时间以 CI 产物为准，本文只留结论与口径。

**运行配置**

| 项 | 取值 |
| --- | --- |
| 观测窗口 | 41,000 行 = 首帧 1,000 + 10 × 4,000 行 |
| 帧序列 | SCHEMA / DATA / END 全含（不跳过首帧与收尾帧） |
| 基线 | gzip-9 JSON，3,169,172 B（同窗口同数据集） |
| 编码 | 默认全 L6（`STEADY_LEVEL = 6`）；分级档位见下方附注 |
| 并发 | 默认组 8；带宽受限组 4 |
| 阻塞池 | 2 线程（L19 走阻塞池，不占 async 执行器） |
| 采样 | 预热 1 轮丢弃，正式 5 轮取中位 + P95 |

**默认配置（全 L6）结果**

| 指标 | 结果 | 判定（65% 口径） |
| --- | --- | --- |
| 体积 | 1,920,492 B = **60.60%**，**46.84 B/行** | **通过**（≤65%，且 ≤1 MB 首屏预算内） |
| 首屏 P50 / P95 | **361 / 384 ms** | 通过（≤600 / ≤1,000 ms） |
| 滚动 FPS | **57.83–59.84**，longtask **0** | 通过（≥55、长任务 ≤2）；第 1 轮出现一次 33.5 ms 掉帧，其余轮次 59.84 |
| 补帧间隔 P95 | **38.53 ms** | 通过（≤400 ms） |
| 单帧编码 P95 | **7.61 ms** | 参考（无门槛） |

- **历史对照**：前次留档 `eedc963`：首屏 360 / 379 ms、FPS 59.84、补帧间隔 P95 41.02 ms；因 reactor 线程配置调整重跑，**指标未实质变化，不作结论**，仅用于确认可重复性。
- **三档附注**（同一窗口、同 5 轮口径）：

  | 档位 | 体积 | 补帧间隔 P95 | 判定 |
  | --- | --- | --- | --- |
  | l6（默认） | 60.60% | 38.53 ms | 通过，作为默认 |
  | l6 + l19 | 53.32% | 130.3 ms | 带宽受限模式、**未达标、不作默认** |
  | l19 | 51.09% | 133.3 ms | 带宽受限模式、**未达标、不作默认** |

- **风险提示**：FPS 低点 57.83 距门槛 55 余量不宽；§8 基线复测若更差，**先排查滚动帧预算**（帧行数、字节预算、补帧节奏），**不回退 L3**——回退 L3 是用体积换帧率，会把已通过的体积指标重新推到门槛附近。
- 体积门槛 65% 为架构师终审结论：**60.60%（全 L6）判定通过**；分级两档仍标「未达标、不作默认」，不得因数字更低而改称达标或改为默认方案。
- 本表为正式留档，替代 v1.0 及以前的数据；旧值（首屏 371/384 ms、补帧 130.3 ms、5,000 行参考值）作废，不得再引用。
- 回退记录保留（方案、档位、回退时间、指标），不得只写「已回退」。

### 7.6 已知局限与环境偏差

接口冻结成立，但留档运行与 §8 基线存在下列偏差，如实记录，不作为「已满足基线」的依据。

| # | 项 | 基线（§8） | 实际留档环境 | 影响 |
| --- | --- | --- | --- | --- |
| 1 | 浏览器 | Chrome 131 | **Chrome 157** | 解码 / FPS 表现可能不同于验收浏览器 |
| 2 | GPU | 硬件加速开 | **无 GPU** | 滚动与合成开销偏高，FPS 结论偏保守 |
| 3 | 客户端机器 | 8 vCPU / 16 GB | **5 vCPU / 9.8 GiB** | 解码并发与补帧能力弱于基线，结论偏保守 |
| 4 | 网络 | 真 `tc netem` 100 Mbps / 30 ms（A 档） | **CDP 模拟 100 Mbps / 30 ms** | 不含真实丢包与拥塞行为 |
| 5 | FPS 上限 | — | **60 Hz vsync 封顶** | 55 FPS 以上无区分度；区间上端 59.84 不能理解为「接近理论上限」的性能余量，余量应按低点 **57.83** 看 |
| 6 | 数据构成 | 500 万 × 30 列 | 同 fixture，观测窗口 41,000 行；其中 **5 个均匀 Float64 列占压缩后字节 35.5%** 且强制 plain 8 B 定宽 | 体积结论对浮点密集数据偏保守；真实数据评估归 v4 |

**结论**：v1.0 是**接口冻结**，不是性能验收通过。对外发布前须按 §8 基线（Chrome 131 / 8 vCPU / 16 GB / 真 netem / 500 万 × 30 列全量）复测一次体积 / 首屏 / FPS；复测任一指标不达 65% 口径，则回到 §7.4 重新评审，冻结结论暂停适用。若仅滚动帧率变差，按 §7.5 风险提示处理：先排查滚动帧预算，不回退 L3。

---

## 8. 架构结论（原 7 条待评审问题）

以下为架构师结论；重试预算已按 ADR-0001 v1.4 定稿，其余为 ADR-0001 v1.4 冻结口径。

### 8.1 字节序、magic 与帧编号

- 字节序固定小端 LE，所有多字节整数一致，与 Arrow 布局对齐。
- magic 用 4 字节 ASCII `STRM`（ADR §3.1 已冻结），按字节逐位比较，禁止按 u32 读取。
- 帧类型编号：`1=SCHEMA`、`2=DATA`、`3=HEARTBEAT`、`4=ERROR`、`5=END`（ADR-0001 v1.4）。
- `frame_index` 从 0 开始，单次响应内连续递增。
- `SPST` 不采用；magic 变更属 wire 破坏性变更，等协议 v2。
- 帧头 version = 1 不变，36 B 布局不变。

**影响**：Rust `FrameHeader::encode/decode`、`FrameType`；TS 帧解析；ts-rs 生成的信封类型；线格式文档。

### 8.2 schema_hash 算法与长度

- 算法 SHA-256，取前 8 字节（64-bit），u64 LE。
- 只服务端计算，客户端按不透明值比较；TS 侧不引入 BLAKE3、不增加哈希依赖。
- 128-bit 会改动已冻结的 12 B 载荷前缀（8 B hash + 4 B `uncompressed_len`）与全线格式，本期不做；64-bit 够用：schema 总量小，传输损坏由 CRC32 负责，hash 不是安全凭据。
- 输入只覆盖 SCHEMA 载荷的 schema message 段，不含 stats 段；arrow-rs 固定 ≥60.0.0，写 IPC 前排序 metadata，`Cargo.lock` 锁死；升级必须过 golden schema 快照测试，hash 漂移只允许发生在依赖升级窗口并伴随客户端缓存自然失效。

**影响**：Rust `SchemaHandle::schema_hash`、`PayloadPrefix`；TS `loadSchema` / `SchemaCache`；两侧依赖清单。

### 8.3 /frames 响应构成

- 正常响应 = 可选 SCHEMA 帧 + 一个 DATA 帧 + `END` 帧；越界或空数据 = 可选 SCHEMA + `END(complete)`，不返回 DATA。
- 参数统一为 `offset` + `frame_rows`（[500, 4000]），不用 `limit`。
- 单次响应帧数上限：1 个 DATA，控制帧（SCHEMA / HEARTBEAT / ERROR / END）最多各 1 个；允许客户端最多 3 个并发 `/frames` 请求支撑 SDK 内部预取，服务端无状态。
- 理由：与流式帧一一对应，重试粒度最小，部分失败语义简单；分页是降级与跳转通道，不是主路径。后续若要多帧批量，新增 `frames` 参数并升协议版本，不改现有语义。

**影响**：Rust `fetch_frames`；TS 降级与 `session.retry`；`SCS-FALLBACK` / `SCS-NET` 判定。

### 8.4 重试预算与流内重试（已定稿，ADR-0001 v1.4）

**结论**：流式连接不重开，不做流内重放；重试只发生在 `/frames`，降级与重试分开计数。

- **流内五类错误**：HTTP 5xx、连接中断、响应截断、CRC32 失败、解压失败。关闭当前流，从最后完整帧的下一行 `row_offset` 切到 `/frames`，**只切一次**；切换不计预算。
- **`/frames` 每帧 1 次重试**（共 2 次尝试），仅限上述五类；整表会话共享 **3 次**预算，耗尽抛 `SCS-FALLBACK-005`、发 `budget-exhausted`，降级 JSON。
- **不计预算**：流→分页切换、abort、5 s 首帧超时（首帧超时直接走分页）。
- **一律不重试**：4xx（含 `SCS-SCHEMA-003` 的开流前 409 路径）、`SCS-SCHEMA-003`、`SCS-SCHEMA-004`（客户端本地，ADR §3.6）、`SCS-DECODE-005`（内存预算硬错误）、`SCS-SRV-001/002/003`（服务端 ERROR 帧，按现有降级链处理）、`SCHEMA_HASH_MISMATCH`、`PROTOCOL_*`。
- 帧身份为 `schema_hash:row_offset:row_count`。

**影响**：TS `session.retry`；错误码可重试资格与预算；Rust `StreamWriter` 与分页端点。

### 8.5 Worker 分发与依赖

- Worker 默认独立 chunk：`new Worker(new URL('./decoder.worker.ts', import.meta.url), { type: 'module' })`，不用内联 Blob；支持 `workerUrl` 覆盖供业务自托管；SSR 环境判空不启动。
- `apache-arrow` 与 `fzstd` 作为解码包的直接依赖并锁定精确版本，不设 peer 依赖，避免双份 Arrow 与版本漂移。
- SDK 公共 API 不暴露 Arrow 对象，只出 `ColumnView` 与 typed array，跨 Worker 只传 `ArrayBuffer`。
- Worker 创建失败或崩溃时自动切主线程解码，并发 `decode-degraded` 事件（带 004、失败原因、环境信息）；降级必须可观测，禁止静默；主线程解码失败复 `SCS-DECODE-002`。
- `worker: false` 仍仅作显式调试/测试选项，不作为默认能力，文档注明它不满足 55 FPS 指标。

**影响**：TS 包构建与发布产物；`createArrowDecoder`；`session.next/frames` 返回类型；Quickstart 接入步骤。

### 8.6 schema_version 支持范围

- `SUPPORTED_SCHEMA_VERSIONS` 只保留 `[N]`，不做 N-1 双解析路径。
- 理由：列模型是动态的，真正的破坏性变更很少；灰度顺序固定为客户端先发、服务端后升 `schema_version`，升版前确认最小客户端版本。
- 老客户端遇到 `SCS-SCHEMA-003` 直接硬失败并提示升级，不静默降级；首期是内部验证，灰度期老客户端失败可接受，对外发布前再评估 N-1。

**影响**：Rust `SchemaHandle` / `StreamWriter`；TS `loadSchema`；兼容矩阵；`SCS-SCHEMA-003` 默认行为。

### 8.7 应用层 ACK

- v1 沿用 TCP/HTTP2 流控 + 服务端有界队列；客户端预取（2 / 3 帧）与 ±3 帧窗口由 SDK 内部实现并固定默认值，不对外暴露参数。
- 队列规格为 4 帧；`queue_depth` 默认 4 仅作配置项，现有服务端实现容量为 2。
- 代理缓冲用网关配置解决（关 buffering、空闲 60 s、心跳 10 s），不用 ACK 补；只有实测出现代理侧内存堆积才重新评估，且需协议版本升级。

**影响**：Rust `StreamWriter` / `FrameObserver`；SDK 内部预取与窗口；网关配置文档。

### 8.8 待办与风险

| # | 事项 | 现状 | 待办 / 风险 | 影响 |
| --- | --- | --- | --- | --- |
| R1 | 服务端有界队列容量 | 规格 4 帧；现有实现 2 帧 | 按 4 运行需一次服务端改动；未改动前实际背压能力按 2 帧评估 | 吞吐与背压，不改变 wire 协议 |

> R2（流内 ERROR 帧三码的 SCS 落地码）已由 v0.9 关闭：新建 `SCS-SRV-001`～`003`，映射表见 §3.2，wire 与协议版本不变。
> 重试预算不再列为待办：已按 ADR-0001 v1.4 定稿，见 §3.3 / §8.4。

---

## 附：文档骨架

配套《SDK 文档骨架（v1.0.1 · 接口冻结版）》单独成文，逐篇定义目标读者、必须覆盖内容与验收点。

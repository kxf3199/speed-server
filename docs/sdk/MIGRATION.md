# Migration：从 `/api/v1` JSON 分页切到 v2 流式

> **接口冻结 v1.0.1 · 未发布（源码接入）**
> 代码基线 `main` @ `852508e`。本文只覆盖接入方视角的迁移步骤；仓库内还有两份历史材料：`sdk/MIGRATION.md`（SDK 侧错误码口径变更记录）与 `sdk/CONFLICTS.md`（规格 × ADR × 实现差异）。

## 1. 能力对照

| 维度 | `/api/v1` JSON 分页（旧） | `/api/v2` 流式（新） |
| --- | --- | --- |
| 传输 | JSON 数组，一次一页 | 二进制帧（chunked），一帧一次 DATA |
| 分页参数 | `limit` / `page` 等 | `offset` + `frame_rows`（`/frames`）；`from`（`/stream`） |
| 首屏 | 拉一页再解析 | SCHEMA + 首帧（默认 1,000 行）即可渲染 |
| 解码 | `JSON.parse` | zstd 解压 + Arrow IPC / 字典 / delta 还原（SDK + Worker） |
| 错误 | HTTP 状态 + JSON error | `SCS-*` 错误码 + 会话状态（`mode` / `retryState` / `degradeSignal`） |
| 取消 | `AbortController` | `AbortController` 或 `session.abort()`（`SCS-NET-006` 控制路径） |
| 背压 | 无 | TCP / HTTP2 流控 + 服务端有界队列（规格 4、实现 2） |
| 渲染输入 | 对象数组 | `ColumnView`（typed array / utf8 视图） |

## 2. 服务端切换

1. 部署 `/api/v2/datasets/{dataset}/stream` 与 `/frames`（响应头清单见 [INTEGRATION-CHECKLIST](INTEGRATION-CHECKLIST.md) §2）。
2. `Accept` 协商：客户端发 `application/vnd.speedteam.arrow-stream;v=1`；只认 JSON 的旧调用方不受影响。
3. 开关 `table_stream.enabled`（服务端环境变量 `SPEEDTEAM_TABLE_STREAM`）：关闭时两个端点返回 503 `DATASET_UNAVAILABLE`，客户端走 `SCS-NET-002`。
4. 灰度：按 dataset / 用户 hash 放量；首期**只预留、不实现**灰度能力（SDK 不含灰度开关）。
5. 分页参数改名：`limit` → `frame_rows`（`[500, 4000]`），页码 → `offset`。旧参数一律不认。

## 3. 客户端切换

```ts
// 未发布（源码接入）· 旧：自己 fetch JSON 分页
// const page = await fetch(`/api/v1/datasets/sales?page=${n}&limit=${size}`).then((r) => r.json());
// rows.push(...page.rows);

// 新：SDK 负责连接、分帧、解码、重试与降级
import { createStreamClient } from '@speedteam/stream-client';

const client = createStreamClient({ baseUrl: '', fallback: 'auto' });
const session = await client.open('sales');
for await (const frame of session.frames()) {
  rows.push(...frame.columns);   // 渲染层改接 ColumnView
}
```

- `fallback: 'auto'`：流失败 → 分页；分页预算耗尽 → 进入 `mode === 'json'` 状态并发 `onDegrade`。
- **JSON 兜底未实现**：进入 `mode === 'json'` 后 SDK 不请求 `/api/v1`。迁移期如果还需要旧数据通路，请自己保留旧请求并在 `onDegrade` 里手工回退（见 §7 回滚）。
- 渲染层不要再用「JSON 对象 + 字段名」的写法：按 `ColumnView` 取值（`utf8` / typed array / `validity`），见 [QUICKSTART](QUICKSTART.md) §6。

## 4. 数据映射

| 旧 JSON 字段 | 新 `ColumnDescriptor` / `ColumnView` |
| --- | --- |
| 字段名 | `ColumnDescriptor.name`（顺序即线上顺序） |
| 类型（`"number"` / `"string"`） | `logical_type`（`int64 / float64 / utf8 / timestamp / …`） |
| 可空 | `nullable` + `ColumnView.validity`（1 = 有效，0 = null） |
| 字典文本 | `codec: 'dictionary'` + `utf8.offsets/bytes`（已物化，直接读） |
| 缺失列 | 新 schema 里没有该列 → 渲染时跳过；不要用 schema 下标硬取值 |
| 新增列 | 自动出现在 `result.frame.columns`；旧渲染逻辑会忽略 |

## 5. schema 变更

- 只支持 `SUPPORTED_SCHEMA_VERSIONS = [1]`，不做 N-1 双解析。
- 灰度顺序：**客户端先发**（容忍新版本）→ 服务端再升 `schema_version`；老客户端收到开流前 409 或流内硬失败 `SCS-SCHEMA-003`，提示升级。
- 字段改名 / 类型变化 = 破坏性变更，必须升 `schema_version`；不要靠「客户端自己猜」。

## 6. 构建与部署

| 事项 | 做法 |
| --- | --- |
| Worker chunk | 打包器产出独立 chunk（Vite：`?worker&url`），或自托管后用 `workerUrl` 指向 |
| SSR / Node | `typeof Worker === 'undefined'` → 主线程解码（不发降级事件）；显式调试用 `worker: false` |
| 直接依赖 | `apache-arrow`（`stream-client` 锁 `21.2.0`）、`fzstd`（`0.1.1`）；不要引不同大版本 |
| 服务端队列 | 规格 4、实现 2；按 4 运行需要一次服务端改动（`PRODUCER_QUEUE`） |
| 网关 | 关闭 buffering（`X-Accel-Buffering: no`）、空闲 60 s、心跳 10 s |
| 依赖引入 | 未发布：git commit 或本地路径（见 [INTEGRATION-CHECKLIST](INTEGRATION-CHECKLIST.md) §1） |

## 7. 回滚（≤5 分钟）

1. 关掉开关：`SPEEDTEAM_TABLE_STREAM=off` → 两个 v2 端点返回 503；旧 `/api/v1` 不受影响。
2. 客户端把 `createStreamClient` 调用处切回旧请求（或用一个静态开关 `USE_STREAM=false` 分支）。
3. 验证点：页面首屏出现、错误数为 0、`/api/v1` QPS 恢复、v2 端点无流量。
4. 回滚不依赖反向协议：wire 只增不减，旧客户端不需要改。

## 8. 灰度节奏（首期只预留）

`内部 → 10% → 50% → 100%`，每步观察：首屏 P50/P95、FPS、`SCS-*` 错误分布、`onDegrade` 次数、`decodeDegraded` 次数、服务端 5xx。SDK 不提供灰度开关，需要业务自己按用户/数据集分流。

## 9. 帧格式对齐（旧实现必须一次性改对）

| 项 | 必须 |
| --- | --- |
| 帧类型 | `1=SCHEMA 2=DATA 3=HEARTBEAT 4=ERROR 5=END` |
| `frame_index` | 从 **0** 开始，单次响应内连续（`/frames` 每次响应重置为 0） |
| `payload_len` | 含 **12 B 前缀** |
| CRC32 | 覆盖「12 B 前缀 + zstd body」 |
| END | `/frames` 正常响应必须以 END 收尾；越界/空数据回 `SCHEMA + END(complete)` |
| 12 B 前缀 | 8 B `schema_hash`（u64 LE）+ 4 B `uncompressed_len` |

旧编号（如 `1=DATA`）的实现必须一次性对齐，否则客户端报 `SCS-FRAME-001/002/003`。

## 10. 重试与迁移

- 流式**不重开**；流内五类可重试错误（5xx / 连接中断 / 截断 / CRC / 解压失败）切 `/frames` **仅一次**。
- `/frames` 每帧 1 次、整表 3 次；切换、`abort`、5 s 首帧超时**不占**预算。
- 4xx、`SCS-SCHEMA-003/004`、`SCS-DECODE-005`、`SCS-SRV-001/002/003`、`SCHEMA_HASH_MISMATCH`、`PROTOCOL_*` 不重试。
- 预算耗尽：`mode === 'json'` + `onDegrade({ reason: 'retry_budget_exhausted' })`。**没有** `SCS-FALLBACK-005` 这个码。

## 11. UI 边界

迁移文档只描述「SDK 抛什么码 / 发什么信号」与「业务该展示什么」。SDK 不弹 toast、不弹窗、不占位、不操作 DOM；错误文案建议直接取 `ERROR_CATALOG[code].userMessage`。

## 12. 错误码口径变更（接入方需同步埋点与文案）

| 版本 | 变更 | 接入方动作 |
| --- | --- | --- |
| v0.6 | 删除 `SCS-FRAME-008`（空闲超时）→ 统一归 `SCS-NET-005` | 埋点去掉 008，超时按 005 统计 |
| v0.6 | `SCS-SCHEMA-004` 改为 `CODEC_PROFILE_UNSUPPORTED`；原「列描述非法」顺延为 `SCS-SCHEMA-005` | 更新映射表与文案 |
| v0.6 | `SCS-DECODE-004` 由「直接转 JSON」改为「切主线程解码 + `decode-degraded`」 | 不再据此中止会话，改为可观测提示 |
| v0.6 | `SCS-DECODE-005` 变为硬错误并带 `requiredBytes` / `availableBytes` | 埋点补两个字段 |
| v0.7 | `SCS-SCHEMA-004` 是客户端本地错误，不进 wire `ErrorBody` | 曾按「服务端错误帧」处理的逻辑要改为读 SDK 错误对象的 `codecId` / `codecProfileVersion` |
| v0.8 | 错误来源三值化；`SCS-SCHEMA-003` 增加开流前 HTTP 409 路径 | 服务端/网关需支持 `max_schema_version`（SDK 不自动带） |
| v0.9 | 新增 `SCS-SRV-001~003` 承接流内 ERROR 帧三码 | 把「只认 wire_code」改为认 `SCS-SRV-*`，原始 `wireCode` 在 `detail`/`context` |

## 13. 当前不能承诺的三件事

1. **未发布**：不能 `cargo add speed-stream` / `npm i @speedteam/stream-client`；用 git commit 或本地路径。
2. **JSON 兜底未接线**：`mode === 'json'` 只是状态，不会真的去拉 `/api/v1`。
3. **无灰度能力**：发布节奏要业务自己控制。

## 14. 迁移验收清单

- [ ] `/api/v2` 两个端点在预发环境返回 200，`Content-Type` 带 `;v=1`
- [ ] 首屏由 `ColumnView` 渲染（不再出现 `JSON.parse` 的表格路径）
- [ ] 错误提示改为取 `ERROR_CATALOG[code].userMessage`
- [ ] `onDegrade` / `onDecodeDegraded` 已接埋点
- [ ] 回滚开关实测一次，≤5 分钟回到 JSON 分页
- [ ] 网关 buffering 已关闭，首帧 P95 达标（见 [BENCHMARKS](BENCHMARKS.md)）

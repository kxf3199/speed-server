# Error codes

> **接口冻结 v1.0.1 · 未发布（源码接入）**
> 代码基线 `main` @ `f0d6c3f`。唯一真源：`crates/sdk/src/error.rs`（`ErrorCode` 30 个枚举值）与 `web/packages/stream-client/src/errors.ts`（`ERROR_CATALOG` 30 条）。用户文案逐字取自 `user_message()` / `userMessage`。

## 1. 使用方式

```ts
// 未发布（源码接入）
import { SdkError, ERROR_CATALOG, toSdkError } from '@speedteam/stream-client';

try {
  await session.next();
} catch (error) {
  const sdkError = toSdkError(error);
  // 文案与「是否重试」都从目录取，不要在业务里另写一套
  banner.textContent = sdkError.userMessage;
  const meta = ERROR_CATALOG[sdkError.code];
  if (meta.retryable) { /* 交给 session.retry()，或提示用户重试 */ }
  report({ code: sdkError.code, layer: sdkError.layer, context: sdkError.context });
}
```

```rust
// 未发布（源码接入）
match writer.write_batch(&batch).await {
    Err(error) => {
        eprintln!("{} {} retryable={} detail={}", error.code.as_str(), error.user_message(), error.retryable, error.detail);
    }
    Ok(meta) => { /* 已写出 */ }
}
```

**UI 边界**：SDK 只抛码与降级事件，不弹 toast/弹窗、不操作 DOM。上文的 `banner.textContent` 是业务代码。

## 2. 计数口径（必读）

- `ERROR_CATALOG` / `ErrorCode` 条目数 = **30**：`SCS-SCHEMA-001..005`(5) + `SCS-FRAME-001..007`(7) + `SCS-DECODE-001..005`(5) + `SCS-NET-001..006`(6) + `SCS-FALLBACK-001..004`(4) + `SCS-SRV-001..003`(3)。
- 契约 §3.4 的口径是「表内行数 − 控制路径行数」。目录里的 **`SCS-NET-006`（abort）是控制路径**，不计为业务错误码；因此按契约口径业务码是 **29** 个。
- 与契约的成员差异：契约有 **`SCS-FALLBACK-005`**（预算耗尽专用码），实现**没有**这个码，预算耗尽只用会话状态与 `onDegrade` 信号表达；反过来实现把 `SCS-NET-006` 放进了目录。两边总数都是 30，**成员不同**，判定逻辑不要写死数量（见 [VERSIONING](VERSIONING.md) §6 第 4 条）。
- 不设 `SCS-FRAME-008`：空闲超时没有独立码，统一归 `SCS-NET-005`。

## 3. 分层检索

| 层 | 前缀 | 序号范围 | 说明 |
| --- | --- | --- | --- |
| schema | `SCS-SCHEMA` | 001–005 | schema 版本 / hash / codec / 列描述 |
| frame | `SCS-FRAME` | 001–007 | 帧头、CRC、顺序、行数（编号不复用） |
| decode | `SCS-DECODE` | 001–005 | zstd、Arrow、字典、Worker、内存预算 |
| network | `SCS-NET` | 001–006 | 连接、HTTP、Content-Type、超时、中断、abort |
| fallback | `SCS-FALLBACK` | 001–004 | 能力探测、分页兜底、JSON 兜底、禁用兜底 |
| server | `SCS-SRV` | 001–003 | 服务端·流内 ERROR 帧（纯 SDK 目录扩展，wire 与协议版本不变） |

**层 ≠ 来源**：`SCS-NET-002` 属 network 层但来源是服务端开流前 HTTP；`SCS-SRV-*` 才是流内 ERROR 帧。

## 4. 错误对象结构

Rust `SdkError` / TS `SdkError` 共有字段：

| 字段 | 说明 |
| --- | --- |
| `code` | `SCS-*` 码（业务分支只看它） |
| `layer` | `schema / frame / decode / network / fallback / server` |
| `retryable` | 是否可重试（与 §7 矩阵一致；`SCS-NET-002` 还要看 `httpStatus`） |
| `userMessage` / `user_message()` | 目录里的中文文案，业务可直接展示 |
| `context` | `frameIndex / rowOffset / httpStatus / schemaVersion`（Rust 另有 `rowCount`） |
| `codecId`、`codecProfileVersion` | 仅 `SCS-SCHEMA-004`：**客户端从 SCHEMA 元数据填充**，不是 wire `ErrorBody` 字段 |
| `requiredBytes`、`availableBytes` | 仅 `SCS-DECODE-005`：本帧需要 / 释放不可见帧后可用 |
| `wireCode` | 仅 `SCS-SRV-*`：原始 `DATASET_READ_ERROR` / `SERVER_SHUTDOWN` / `INTERNAL_ERROR`（原始 message 在 `detail`） |

## 5. 完整错误码表

来源三值：**客户端本地** / **服务端·开流前 HTTP** / **服务端·流内 ERROR 帧**。

### 5.1 schema 层

| 码 | 来源 | 触发条件 | 用户文案 | 业务处置 | 可重试 |
| --- | --- | --- | --- | --- | --- |
| `SCS-SCHEMA-001` | 客户端本地 | DATA 前缀 `schema_hash` 与缓存 hash 不一致（`SCHEMA_HASH_MISMATCH`） | 数据已更新，正在重新同步 | 清 schema 缓存并 `retry({ fromRow: 当前行 })` 重建会话；不要继续用旧 schema 解释新数据 | 否 |
| `SCS-SCHEMA-002` | 客户端本地 | SCHEMA 帧的 Arrow IPC message 无法解析 | 数据格式无法读取，请刷新页面 | 提示刷新；持续出现则核对服务端 `encode_schema_message` 与 `arrow-rs` 版本 | 否 |
| `SCS-SCHEMA-003` | 客户端本地 + 服务端·开流前 HTTP 409 | `schema_version` 不在 `SUPPORTED_SCHEMA_VERSIONS = [1]`；或开流前服务端用 409 拒绝（请求带 `max_schema_version` 且服务端版本更高） | 当前页面版本过旧，请升级后重试 | 升级客户端；**不要重试**、不做 N-1 双解析 | 否 |
| `SCS-SCHEMA-004` | 客户端本地 | 命中未知 `CodecId`（含保留值 `rle = 4`）或 `codec_profile_version` 不支持；`CODEC_PROFILE_UNSUPPORTED` | 数据编码格式不支持，请升级后重试 | 升级客户端；把 `codecId` / `codecProfileVersion` 上报。**服务端不会下发这个码** | 否 |
| `SCS-SCHEMA-005` | 客户端本地 | 列描述非法：缺 `speedteam.codec` metadata、类型不受支持、列数不匹配 | 数据字段异常，请稍后重试 | 核对服务端物理 schema 与 profile 决策数是否等于列数 | 否 |

### 5.2 frame 层

| 码 | 来源 | 触发条件 | 用户文案 | 业务处置 | 可重试 |
| --- | --- | --- | --- | --- | --- |
| `SCS-FRAME-001` | 客户端本地 | 前 4 B 不是 `STRM`（`FRAME_BAD_MAGIC`） | 数据通道异常，正在切换备用通道 | 检查网关/中间层是否改写了响应体（HTML 错误页、gzip 二次压缩） | 否 |
| `SCS-FRAME-002` | 客户端本地 | 帧 `version != 1`（`PROTOCOL_VERSION_UNSUPPORTED`） | 数据通道异常，正在切换备用通道 | 升级客户端；或对端降回 v1 | 否 |
| `SCS-FRAME-003` | 客户端本地 | `frame_type = 0`（`FRAME_UNKNOWN_TYPE`） | 收到未知数据块，已跳过 | 上报即可；`>= 6` 的保留类型会校验 CRC 后跳过，不报错 | 否 |
| `SCS-FRAME-004` | 客户端本地 | 帧被截断 / 字节不足（`FRAME_INCOMPLETE`） | 数据块不完整，正在重试 | 自动重试；持续出现查代理 buffering、空闲超时、`Content-Length` 截断 | 是 |
| `SCS-FRAME-005` | 客户端本地 | CRC32 与帧头不符（`CHECKSUM_MISMATCH`） | 数据校验失败，正在重试 | 自动重试；持续出现查链路损坏或中间层改写 | 是 |
| `SCS-FRAME-006` | 客户端本地 | 顺序错误：`frame_index` 不连续、重复 SCHEMA、`/frames` 出现多个 DATA 或 `row_count` 与 END 不一致；写端在 `write_schema()` 之前调 `write_batch()` 也报此码 | 数据顺序异常，正在重新同步 | 客户端重建会话；服务端检查帧序与 `frame_index` 从 0 连续 | 否 |
| `SCS-FRAME-007` | 客户端本地 | `row_count = 0` 或超过 `max_rows`；`frame_rows` 不在 `[500, 4000]`；`offset` 为负；`FrameConfig` 非法 | 分帧参数异常，请联系管理员 | 修正参数（`frame_rows` 两端含 500 / 4000） | 否 |

### 5.3 decode 层

| 码 | 来源 | 触发条件 | 用户文案 | 业务处置 | 可重试 |
| --- | --- | --- | --- | --- | --- |
| `SCS-DECODE-001` | 客户端本地 | zstd 解压失败（`DECOMPRESS_ERROR`） | 数据解压失败，正在重试 | 自动重试 | 是 |
| `SCS-DECODE-002` | 客户端本地 | Arrow IPC / 列还原失败；或「Worker 已降级到主线程」后主线程解码再失败 | 数据解析失败，正在切换备用通道 | 切分页或重建会话；上报 `frameIndex` 与服务端 `trace_id` | 否 |
| `SCS-DECODE-003` | 客户端本地 | 字典列缺少字典（`DICTIONARY_MISSING`） | 数据字典缺失，正在重新同步 | 重建会话（重新拉 SCHEMA） | 否 |
| `SCS-DECODE-004` | 客户端本地 | Worker 不可用 / 构造失败 / 崩溃，已切主线程解码 | 后台解码不可用，正在切换备用通道 | 订阅 `onDecodeDegraded` 做可观测提示；会话继续，**不静默** | 否 |
| `SCS-DECODE-005` | 客户端本地 | 帧窗口超出 `frameBudgetBytes`（默认 128 MiB），先释放不可见帧仍不足 | 数据量超出内存预算，已释放历史帧 | 硬错误：降低单次保留行数 / 分页翻页；错误对象带 `requiredBytes` / `availableBytes` | 否 |

### 5.4 network 层

| 码 | 来源 | 触发条件 | 用户文案 | 业务处置 | 可重试 |
| --- | --- | --- | --- | --- | --- |
| `SCS-NET-001` | 客户端本地 | DNS / TCP 连接失败（`fetch` 抛错） | 网络连接失败，请检查网络 | 自动重试（计入预算）；检查 base URL 与网络 | 是 |
| `SCS-NET-002` | 服务端·开流前 HTTP | 响应非 2xx：4xx（含 404 数据集不存在、400 参数非法、409 版本不支持）、5xx | 服务暂时不可用，请稍后重试 | **5xx 可重试、4xx 不重试**；`context.httpStatus` 区分；错误体里的 wire 码会被映射 | 5xx 是 / 4xx 否 |
| `SCS-NET-003` | 服务端·开流前 HTTP | `Content-Type` 不以 `application/vnd.speedteam.arrow-stream` 开头 | 服务返回格式异常，已切换备用通道 | 修服务端 / 网关的 `Content-Type`（必须带 `;v=1`） | 否 |
| `SCS-NET-004` | 客户端本地 | 首帧 5 s 超时（`firstFrameTimeoutMs`） | 加载超时，已切换分页模式 | 自动切 `/frames`（不占预算）；查网关是否 buffering | 否 |
| `SCS-NET-005` | 客户端本地 | 连接中断 / 流被关闭 / 空闲超时（**没有独立码**） | 连接中断，正在恢复 | 自动切 `/frames` 或重试（计入预算） | 是 |
| `SCS-NET-006` | 客户端本地 | `session.abort()` 或 `AbortSignal` 触发（传输层中断时抛出） | 已取消加载 | 控制路径，不是错误：立即结束、不重试、不占预算；`abort()` 之后 `next()` 返回 `null` | 否 |

### 5.5 fallback 层

| 码 | 来源 | 触发条件 | 用户文案 | 业务处置 | 可重试 |
| --- | --- | --- | --- | --- | --- |
| `SCS-FALLBACK-001` | 客户端本地 | 环境能力不足（无 `fetch` / `ReadableStream` / Worker 全不可用） | 当前浏览器不支持流式加载，已切换兼容模式 | 直接走分页；提示升级浏览器 | 否 |
| `SCS-FALLBACK-002` | 客户端本地 | 分页通道失败（降级后的最后一跳） | 分页加载失败，请重试 | 提示用户重试；上报 trace | 否 |
| `SCS-FALLBACK-003` | 客户端本地 | JSON 兜底失败；`toSdkError` 收到未知错误也归到此码 | 加载失败，请稍后重试 | **JSON 兜底当前未实现**（见 §6），此码目前只作为兜底归类 | 否 |
| `SCS-FALLBACK-004` | 客户端本地 | `fallback: 'none'` 且流式不可用 | 流式加载不可用，请联系管理员 | 调整 `fallback` 配置或修流式通道 | 否 |

### 5.6 server 层（流内 ERROR 帧）

| 码 | 来源 | 触发条件 | 用户文案 | 业务处置 | 可重试 |
| --- | --- | --- | --- | --- | --- |
| `SCS-SRV-001` | 服务端·流内 ERROR 帧 | wire `DATASET_READ_ERROR` | 服务端读取数据失败，请稍后重试 | 上报（带 `wireCode` 与服务端 message）；按降级链处理 | 否 |
| `SCS-SRV-002` | 服务端·流内 ERROR 帧 | wire `SERVER_SHUTDOWN` | 服务正在重启，请稍后重试 | 稍后重开；可提示「服务重启中」 | 否 |
| `SCS-SRV-003` | 服务端·流内 ERROR 帧 | wire `INTERNAL_ERROR`；未知 wire 码也归此码 | 服务端内部错误，请稍后重试 | 上报 `wireCode` + 服务端 message | 否 |

### 5.7 wire 码 → SCS 码映射（唯一依据）

| wire `ErrorCode` | SCS 码 |
| --- | --- |
| `DATASET_READ_ERROR` | `SCS-SRV-001` |
| `SERVER_SHUTDOWN` | `SCS-SRV-002` |
| `INTERNAL_ERROR` | `SCS-SRV-003` |

总则：**流内 ERROR 帧只下发这三个 wire 码**，其余一律由客户端检出（本地码），不存在「透出 `wire_code`、暂无 SCS 条目」的临时形态。开流前的 HTTP 错误体（JSON）虽是同一套 wire 码，但走 `SCS-NET-002` + 错误体映射（`INVALID_QUERY` / `DATASET_NOT_FOUND` / `DATASET_UNAVAILABLE` → `SCS-NET-002`，`SCHEMA_VERSION_UNSUPPORTED` → `SCS-SCHEMA-003`）；映射表里没有的码按兜底处理（`HTTP_*` → `SCS-NET-002`，其余 → `SCS-FALLBACK-003`）。

## 6. 降级链路与码的关系

```text
/stream ──SCS-NET-004（5 s 首帧超时）/ SCS-NET-005 / SCS-FRAME-004 / 005 / SCS-DECODE-001 / SCS-NET-001 / 5xx──→ /frames（只切一次，不占预算）
   │
   ├─ 硬失败（不降级、不重试）：SCS-SCHEMA-003、SCS-SCHEMA-004、SCS-DECODE-005、SCS-FRAME-001/002/006/007、SCS-DECODE-002/003、4xx
   └─ /frames 预算耗尽（每帧 1 次 / 整表 3 次）→ session.mode = 'json' + onDegrade({ reason: 'retry_budget_exhausted' })
```

- **预算耗尽没有独立错误码**：契约用 `SCS-FALLBACK-005` + `budget-exhausted` 事件，实现只发状态与信号（`SCS-FALLBACK-005` 不存在）。
- **JSON 兜底未实现**：进入 `mode === 'json'` 后 SDK **不请求** `/api/v1`，也不会自己抛错；要不要自己拉数据由业务决定。
- **Worker 降级不进这条链**：Worker 不可用 → 主线程解码 + `SCS-DECODE-004`（会话继续），只有主线程也解不出来才是 `SCS-DECODE-002`。
- **`SCS-SRV-001..003` 默认不自动恢复**：按现有降级链处理（切分页 / 结束），不做自动重试。

## 7. 帧级重试矩阵（已定稿，无第二口径）

| 场景 | 是否重试 | 计预算 | 结果 |
| --- | --- | --- | --- |
| 流式连接本身 | **不重开** | — | 出现可重试错误即关闭连接 |
| 流内 5xx / 连接中断 / 截断 / CRC / 解压失败 | 切 `/frames` | **否** | 从最后完整帧的 `row_offset + row_count` 续 |
| 切换动作本身 | 只切 **1 次** | 否 | 二次失败直接报错 |
| 5 s 首帧超时 | 切 `/frames` | 否 | `SCS-NET-004` |
| `abort()` / `AbortSignal` | 否 | 否 | `SCS-NET-006`，立即结束 |
| `/frames` 单帧可重试错误 | 每帧 **1 次**（共 2 次尝试） | 是 | 用尽后该帧失败 |
| `/frames` 整表预算 | **3 次**共享 | 是 | 用尽 → `degraded = true` + `onDegrade` |
| 4xx | 否 | — | `SCS-NET-002`（`httpStatus`） |
| `SCS-SCHEMA-003` / `SCS-SCHEMA-004` | 否 | — | 硬失败 |
| `SCS-DECODE-005` | 否 | — | 硬失败（先释放不可见帧） |
| `SCS-SRV-001/002/003` | 否 | — | 按降级链处理 |
| `SCHEMA_HASH_MISMATCH`（`SCS-SCHEMA-001`） | 否 | — | 重建会话 |
| `PROTOCOL_*`（`SCS-FRAME-001/002`） | 否 | — | 硬失败 |

可重试码全集（`retryable === true`，共 6 个）：`SCS-FRAME-004`、`SCS-FRAME-005`、`SCS-DECODE-001`、`SCS-NET-001`、`SCS-NET-002`（仅 5xx）、`SCS-NET-005`。

## 8. Worker 故障处理

| 情形 | 行为 | 可观测 |
| --- | --- | --- |
| 环境无 `Worker` | 主线程解码 | `decodeDegraded.code = 'SCS-DECODE-004'` + `onDecodeDegraded` |
| Worker 构造抛错（CSP / 资源限制） | 主线程解码，会话继续 | 同上，`reason` 带原始异常文案 |
| Worker 运行中崩溃 | 主线程解码，会话继续 | 同上 |
| 主线程解码仍失败 | 会话失败 | 抛 `SCS-DECODE-002` |
| `worker: false`（显式调试） | 直接主线程解码 | **不算降级**、不发事件、不满足 55 FPS |

`DecodeDegradedInfo.environment` 带 `userAgent / hardwareConcurrency / deviceMemory / crossOriginIsolated / workerUrl`，用于上报排查，不含隐私字段。

## 9. 日志与 trace 对照

定位单帧：`trace_id`（服务端日志） + `frameIndex`（单次响应内从 0 连续）+ `rowOffset` + `frameKey`（`{hash:016x}:{offset}:{count}`）。

| 想定位 | 用什么 |
| --- | --- |
| 哪一帧坏了 | `error.context.frameIndex` + `error.context.rowOffset` |
| 哪次请求 | 服务端 `trace_id`（响应头/日志），与本端 `httpStatus`、时间点对齐 |
| 是不是同一份 schema | `schemaHash`（8 B hex）+ `X-Speedteam-Schema-Hash` |
| 预算消耗 | `session.retryState.frameAttempts` / `globalRetries` |

## 10. 变更流程

- 新增码必须同时有：错误码表行、`ErrorCode` 枚举、`ERROR_CATALOG` 条目、行为断言用例、本页条目；缺一项不合入。
- 每个码至少 1 条行为断言用例；只做映射的码（`SCS-SRV-*`）断言「wire `ErrorCode` → `SCS-*`」映射正确即可。
- 废弃码在 [MIGRATION](MIGRATION.md) 里写明替代码与生效版本；目录内**不留**「保留但未实现」的码。
- `SCS-*` 只存在于 SDK 目录，**不写入任何帧**；wire 侧沿用 `SCREAMING_SNAKE_CASE`。

## 11. 业务展示建议（示例，非 SDK 行为）

| 码 | 建议展示 | 建议控件 |
| --- | --- | --- |
| `SCS-NET-004` | 「加载较慢，已切换分页模式」 | 「继续等待」/「重试」 |
| `SCS-SCHEMA-003` | 目录文案「当前页面版本过旧，请升级后重试」 | 「刷新页面」（无重试按钮） |
| `SCS-SRV-002` | 「服务正在重启」 | 「稍后重试」 |
| `SCS-DECODE-004` | 顶部细条提示「后台解码不可用，已降级」 | 可选「上报问题」 |

以上都由业务实现；SDK 不弹任何提示。

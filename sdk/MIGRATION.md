# Migration：SDK 错误目录 v0.5 → v1.0

本文件记录对外错误码目录的**破坏性变更**与迁移方式。wire 层（帧格式、`ErrorBody.code` 枚举值）**未变更**。

## 1. 删除 `SCS-FRAME-008`（空闲超时）

| 项 | 内容 |
| --- | --- |
| 变更 | `ERROR_CATALOG` / Rust `ErrorCode` 移除 `SCS-FRAME-008`；目录从 27 个降到 26 个 |
| 原因 | v1.0 不再由 SDK 维持「空闲超时」定时器：心跳间隔由服务端 `HEARTBEAT_INTERVAL` 决定，长时间无数据由首帧超时（`SCS-NET-004`）与连接中断（`SCS-NET-005`、`SCS-FRAME-004`）覆盖，避免同一现象两个码 |
| 迁移 | 业务侧 `switch (code)` 里的 `SCS-FRAME-008` 分支可删除；原先处理「长时间无响应」的逻辑改挂 `SCS-NET-004`（首帧）与 `SCS-NET-005`（流关闭） |
| wire | 无变化，服务端不会发送 008 对应的新枚举 |

## 2. `SCS-SCHEMA-003` / `SCS-SCHEMA-004` / `SCS-SCHEMA-005` 收口（v0.6）

| 码 | 含义 | 触发 |
| --- | --- | --- |
| `SCS-SCHEMA-003` | 仅 `SCHEMA_VERSION_UNSUPPORTED` | schema 版本（IPC metadata `speedteam.schema_version`）不支持 |
| `SCS-SCHEMA-004` | `CODEC_PROFILE_UNSUPPORTED` | 未知 CodecId、RLE 保留值 4、`codec_profile_version` 不支持 |
| `SCS-SCHEMA-005` | 列描述非法 | 列定义/逻辑类型不在白名单、profile 与列数不一致等（v0.6 由 004 顺延） |

- 已确认 `ErrorBody.code` 枚举里**已有** `CODEC_PROFILE_UNSUPPORTED`，因此只改 SDK 映射层，不动 wire 枚举值。
- `codec_id` / `codec_profile_version` 以 `detail` 文本携带（如 `unsupported column codec: rle`、
  `unsupported codec_profile_version: 3`），SDK 解析后放进 `SdkError.context.codecId` /
  `SdkError.context.codecProfileVersion`；Worker 内部事件同时带结构化字段（进程内协议，不是 wire）。
- **待架构师确认**：如果希望 `ErrorBody` 增加 `codec_id` / `codec_profile_version` 两个结构化字段，
  那是一次 wire 变更（新增可选字段），本版没有做，需要走 §7.1 版本维度评审。
- **v0.6 收口**：`SCS-SCHEMA-004` 固定表示 `CODEC_PROFILE_UNSUPPORTED`；原先占用 004 的「列描述非法」
  顺延为 `SCS-SCHEMA-005`，**号码不复用**（004 不会被改回列语义）。
- 迁移：原先把 `CODEC_PROFILE_UNSUPPORTED` 当 003 处理的代码改为 004；003 只用于 schema 版本；
  原先判断 004 = 列描述非法的业务分支改为 005。

## 3. `SCS-DECODE-004` 从「保留」变为「已实现 + 可观测」

- 触发：Worker 创建失败（CSP 拦截、资源限制、环境无 `Worker`）。
- 行为：自动降级到主线程解码，**会话继续**；构造 `StreamSession` 时同步发出 `decode-degraded`
  事件（`ClientConfig.onDecodeDegraded`），并可从 `session.decodeDegraded` 读取：

```ts
{
  code: 'SCS-DECODE-004',
  reason: string,
  environment: { userAgent, hardwareConcurrency, deviceMemory, crossOriginIsolated, workerUrl }
}
```

- 主线程解码也失败时，错误收敛为 `SCS-DECODE-002`（不再报 Worker 侧 wire 码）。
- 迁移：业务不需要额外配置；建议把 `onDecodeDegraded` 接到埋点，避免「静默变慢」。

## 4. `SCS-DECODE-005` 从「保留」变为「已实现」

- 触发：单帧解码后体积超过窗口预算（`ClientConfig.frameBudgetBytes`，默认 128 MiB）。
- 行为：先按 ±3 帧淘汰不可见帧，再逐个释放最远的保留帧；仍放不下才抛 005。
- 错误体：`SdkError.context.requiredBytes` / `SdkError.context.availableBytes`（释放后仍可用的字节数）。
- 迁移：默认阈值对 30 列 × 2000 行一帧（约 5–15 MB）足够；内存紧张的业务可下调
  `frameBudgetBytes`，并在 005 时提示用户「列太多/行太多」。

## 5. `SCS-SRV-001/002/003`：流内 ERROR 帧的唯一对外表现（v0.9）

| 码 | wire | 说明 |
| --- | --- | --- |
| `SCS-SRV-001` | `DATASET_READ_ERROR` | 服务端读数据集失败 |
| `SCS-SRV-002` | `SERVER_SHUTDOWN` | 服务端优雅关闭 |
| `SCS-SRV-003` | `INTERNAL_ERROR` | 服务端内部错误 |

- `ErrorLayer` 增加 `Server`（前缀 `SCS-SRV`）；三个码 `retryable = false`、`recovery = none`。
- 错误对象带 `wire_code` 与服务端 message：`SdkError.context.wireCode` + detail 文本（`WIRE: message`）。
- **ERROR 帧只下发这三个码**；`SCS-NET-005`（连接中断）与 `SCS-FALLBACK-002`（分页失败）保留，
  因为它们还有独立触发源（写端连接错误、分页拉取失败），但**不再承接 ERROR 帧路径**。
- `CODEC_PROFILE_UNSUPPORTED` 改为客户端本地检出：服务端不发送该码，服务端自身 profile 异常走
  开流前 500 `INTERNAL_ERROR` 或流内 `INTERNAL_ERROR`；SDK 的 `SdkError` 增加
  `codecId` / `codecProfileVersion`（至少一个必填），值从 SCHEMA 元数据在客户端检出时填。
- 目录数：27 → **30**（未删除任何码）。

## 6. 覆盖规则（v1.0）

对外目录里的每个码至少 1 条行为断言；只有 wire 映射的码，必须有「服务端 ERROR 帧 → 对外码 + detail」
的回放断言。补齐后仍无法触发的码直接删除（本版只有 008），不保留「保留但未实现」。

逐码状态见 [ERROR-COVERAGE.md](ERROR-COVERAGE.md)。

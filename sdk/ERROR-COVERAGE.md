# SDK 错误码分支覆盖（v1.0 冻结材料）

- 生成日期：2026-12-20（规格 v0.5 基线）
- 范围：`@speedteam/stream-client` 对外错误目录 27 个 `SCS-*`，以及 wire 上 15 个 `ErrorCode`。
- 代码位置：[errors.ts](../web/packages/stream-client/src/errors.ts)；Rust 对应目录：[error.rs](../crates/sdk/src/error.rs)。

## 判定口径

| 状态 | 含义 |
| --- | --- |
| **有行为断言** | 测试触发真实分支（构造流/HTTP/解码错误）并断言最终错误码或降级状态 |
| **仅映射无断言** | 码只在目录或映射表中出现；测试最多断言映射结果，未触发真实分支 |
| **未覆盖** | 除目录成员断言外没有任何测试引用；部分分支客户端尚未构造 |

> 目录测试（27 码齐全、层级前缀、可重试集合）本身不计入单码覆盖，只作为目录完整性保障：
> `web/packages/stream-client/test/errors.test.ts::ERROR_CATALOG 覆盖契约 §3.2 的 27 个码`、
> `crates/sdk/src/error.rs::catalog_codes_are_unique_and_layers_match_prefix`。

## 一、SCS-* 27 个码（10 有行为断言 / 6 仅映射 / 11 未覆盖）

| 码 | 层 | 可重试 | 状态 | 测试用例（文件::用例名）与断言 |
| --- | --- | --- | --- | --- |
| SCS-SCHEMA-001 | schema | 否 | 有行为断言 | `crates/sdk/src/frames.rs::detects_cached_hash_mismatch`（缓存 hash 与 DATA 前缀不符 → 该码） |
| SCS-SCHEMA-002 | schema | 否 | 有行为断言 | `web/packages/stream-client/test/schema.test.ts::无法解析的 schema 载荷报 SCS-SCHEMA-002` |
| SCS-SCHEMA-003 | schema | 否 | 有行为断言 | `schema.test.ts::未知 schema_version 硬失败 SCS-SCHEMA-003`；`crates/sdk/src/schema.rs::rejects_ipc_without_codec_profile` |
| SCS-SCHEMA-004 | schema | 否 | 有行为断言 | `crates/sdk/src/codec.rs::rejects_rle_and_unknown_numeric_codec_ids`（4/0/5/255 均断言该码） |
| SCS-FRAME-001 | frame | 否 | 仅映射无断言 | 映射：`crates/sdk/src/error.rs::protocol_errors_map_to_stable_codes`（BadMagic）、`errors.test.ts::wire 15 个错误码逐一映射`（PROTOCOL_ERROR）；无端到端分支断言 |
| SCS-FRAME-002 | frame | 否 | 仅映射无断言 | 仅 `errors.test.ts::wire 15 个错误码逐一映射`（PROTOCOL_VERSION_UNSUPPORTED） |
| SCS-FRAME-003 | frame | 否 | 未覆盖 | 仅目录成员；未知帧类型当前被跳过，不构造该码 |
| SCS-FRAME-004 | frame | 是 | 仅映射无断言 | `retry.test.ts::流中断只切一次` 触发截断但只断言切分页/预算，不断言码；映射见 wire 15 码测试（FRAME_TOO_LARGE） |
| SCS-FRAME-005 | frame | 是 | 有行为断言 | `crates/sdk/src/error.rs::protocol_errors_map_to_stable_codes`（CrcMismatch）；`retry.test.ts::CRC 失败计数` 触发真实 CRC 失败并断言重试记账 |
| SCS-FRAME-006 | frame | 否 | 有行为断言 | `web/packages/stream-client/test/frameStream.test.ts::响应内 frameIndex 跳号报 SCS-FRAME-006` |
| SCS-FRAME-007 | frame | 否 | 有行为断言 | `crates/sdk/src/frames.rs::url_and_frame_rows_are_validated`（frame_rows=4001 → 该码） |
| SCS-FRAME-008 | frame | 否 | 未覆盖 | 客户端未实现空闲超时定时器，分支不存在 |
| SCS-DECODE-001 | decode | 是 | 仅映射无断言 | 仅 `errors.test.ts::wire 15 个错误码逐一映射`（DECOMPRESS_ERROR）；无真实解压失败用例 |
| SCS-DECODE-002 | decode | 否 | 未覆盖 | TS 侧未构造；Rust `from_protocol` Arrow 错误映射到该码但无测试 |
| SCS-DECODE-003 | decode | 否 | 未覆盖 | `crates/sdk/src/frames.rs` 有 `DecodeDictionaryMissing` 分支（约 L400），无单测 |
| SCS-DECODE-004 | decode | 否 | 未覆盖 | 未构造（Worker 创建失败当前直接抛原始异常） |
| SCS-DECODE-005 | decode | 否 | 未覆盖 | 内存预算未实现 |
| SCS-NET-001 | network | 是 | 未覆盖 | `fetch` 抛错映射到该码，但无「网络失败」单测 |
| SCS-NET-002 | network | 是 | 有行为断言 | `crates/sdk/src/frames.rs::retrier_does_not_retry_4xx`（HTTP 404 → 该码且不重试）；映射见 wire 15 码测试 |
| SCS-NET-003 | network | 否 | 未覆盖 | `client.ts` 有 content-type 校验分支，无测试 |
| SCS-NET-004 | network | 否 | 未覆盖 | 有首帧超时分支，但超时被内部标记吞掉，未构造该码，也无断言 |
| SCS-NET-005 | network | 是 | 仅映射无断言 | `crates/sdk/src/error.rs::wire_error_codes_map_without_changing_them`（SERVER_SHUTDOWN）；无真实断连码断言 |
| SCS-NET-006 | network | 否 | 有行为断言 | `client.test.ts::abort 打开中的会话：SCS-NET-006`；`retry.test.ts::abort 不计数` |
| SCS-FALLBACK-001 | fallback | 否 | 未覆盖 | `client.ts` 有 `response.body === null` 分支，无测试 |
| SCS-FALLBACK-002 | fallback | 否 | 仅映射无断言 | 映射：DATASET_READ_ERROR / INTERNAL_ERROR（wire 15 码测试）；无分页失败端到端断言 |
| SCS-FALLBACK-003 | fallback | 否 | 有行为断言 | `errors.test.ts::toSdkError 保留 SdkError 与 AbortError 语义`（未知异常 → 该码 + 用户文案） |
| SCS-FALLBACK-004 | fallback | 否 | 未覆盖 | `client.ts` 有 `fallback: 'none'` 分支，无测试 |

## 二、wire 15 个码（5 有行为断言 / 10 仅映射 / 0 未覆盖）

| wire 码 | 映射到 | 状态 | 测试用例 |
| --- | --- | --- | --- |
| PROTOCOL_VERSION_UNSUPPORTED | SCS-FRAME-002 | 仅映射无断言 | `errors.test.ts::wire 15 个错误码逐一映射` |
| CODEC_PROFILE_UNSUPPORTED | SCS-SCHEMA-003 | 有行为断言 | `web/packages/decode-worker/test/schema.test.ts::列 codec：仅 plain/dictionary/delta，rle 与未知值硬报错` |
| SCHEMA_VERSION_UNSUPPORTED | SCS-SCHEMA-003 | 仅映射无断言 | `errors.test.ts::wire 错误码映射到 SCS 目录` |
| SCHEMA_HASH_MISMATCH | SCS-SCHEMA-001 | 有行为断言 | `decode-worker/test/stream.test.ts::DATA 前缀 hash 与缓存不符判 SCHEMA_HASH_MISMATCH` |
| FRAME_TOO_LARGE | SCS-FRAME-004 | 仅映射无断言 | `errors.test.ts::wire 15 个错误码逐一映射` |
| CHECKSUM_MISMATCH | SCS-FRAME-005 | 有行为断言 | `decode-worker/test/stream.test.ts::CRC 不符判 CHECKSUM_MISMATCH` |
| FRAME_ORDER_VIOLATION | SCS-FRAME-006 | 有行为断言 | `web/apps/web/test/frameStream.test.ts::DATA frameIndex 不连续判 FRAME_ORDER_VIOLATION` |
| DECOMPRESS_ERROR | SCS-DECODE-001 | 仅映射无断言 | `errors.test.ts::wire 15 个错误码逐一映射` |
| PROTOCOL_ERROR | SCS-FRAME-001 | 有行为断言 | `decode-worker/test/delta.test.ts::64 位 delta 超过 2^53 判 PROTOCOL_ERROR` |
| DATASET_READ_ERROR | SCS-FALLBACK-002 | 仅映射无断言 | `errors.test.ts::wire 15 个错误码逐一映射` |
| SERVER_SHUTDOWN | SCS-NET-005 | 仅映射无断言 | `errors.test.ts::wire 错误码映射到 SCS 目录` |
| INTERNAL_ERROR | SCS-FALLBACK-002 | 仅映射无断言 | `errors.test.ts::wire 15 个错误码逐一映射` |
| INVALID_QUERY | SCS-NET-002 | 仅映射无断言 | `errors.test.ts::wire 15 个错误码逐一映射` |
| DATASET_NOT_FOUND | SCS-NET-002 | 仅映射无断言 | `errors.test.ts::wire 15 个错误码逐一映射` |
| DATASET_UNAVAILABLE | SCS-NET-002 | 仅映射无断言 | `errors.test.ts::wire 15 个错误码逐一映射` |

## 三、v1.0 前需决策 / 补测

1. **TS/Rust codec 错误码不一致**：TS 的 rle/未知 codec 走 `CODEC_PROFILE_UNSUPPORTED`，当前映射为 `SCS-SCHEMA-003`；Rust 已改为 `SCS-SCHEMA-004`。v0.4 期望 004。建议 v1.0 前拆分 wire 码或允许错误体附带 `codec_id`，否则 TS 无法区分「profile 版本不支持」与「未知 CodecId」。
2. **高优补测（有分支无断言）**：`SCS-NET-001`（fetch reject）、`SCS-NET-003`（content-type）、`SCS-NET-004`（首帧超时码）、`SCS-FALLBACK-001`（body 为空）、`SCS-FALLBACK-004`（fallback=none）。
3. **未实现分支**：`SCS-FRAME-008`（空闲超时）、`SCS-DECODE-004`（Worker 不可用）、`SCS-DECODE-005`（内存预算）。v1.0 若保留这些码，需要实现或从对外目录移除。
4. **仅映射可接受**：`SCS-FRAME-001/002`、`SCS-NET-005`、`SCS-FALLBACK-002` 等主要来自服务端 ERROR 帧，当前离线单测以映射断言为主；联调阶段建议补一条真实 ERROR 帧回放用例。
5. `SCS-DECODE-003`（字典缺失）Rust 有分支无测试，可用损坏的自包含 DATA 帧补一条。

## 四、复跑命令

```bash
cd web && pnpm test          # TS：errors/schema/frameStream/retry/decode-worker/apps-web
cd .. && cargo test -p speed-stream -p speedteam-protocol
```

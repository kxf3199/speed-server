# SDK 错误码分支覆盖清单（v0.9 冻结材料）

- 目录版本：v0.9，**30 个对外码**（契约 v1.0 冻结为 31 行 / 对外 30 个，本表按实际实现计数）
- 契约：`SDK需求与接口契约_v1.0.md`（已冻结；错误码语义属 §7.4 冻结范围）
- 变更记录见 [MIGRATION.md](MIGRATION.md)；wire 协议版本仍为 1，`ErrorBody` 结构未变
- 来源三值：**客户端本地** / **服务端·开流前 HTTP** / **服务端·流内 ERROR 帧**
- 状态三值：**有行为断言** / **仅映射无断言** / **未覆盖**

## 一、总则（v0.9）

1. **ERROR 帧只承载三个码**：`DATASET_READ_ERROR`、`SERVER_SHUTDOWN`、`INTERNAL_ERROR`，
   对外唯一表现是 `SCS-SRV-001/002/003`。
2. 其余码一律**客户端本地检出**（含 `SCS-SCHEMA-001/003`、`SCS-FRAME-001/002/003/005`）。
3. `CODEC_PROFILE_UNSUPPORTED` 是客户端本地错误，服务端不得下发；服务端自身 profile 异常走开流前
   500 `INTERNAL_ERROR` 或流内 `INTERNAL_ERROR`。
4. 没有新增删除项：泛化码 `SCS-NET-005`（连接中断）、`SCS-FALLBACK-002`（分页失败）仍有独立触发源
   （写端连接错误、分页拉取失败），**保留但不再承接 ERROR 帧路径**。

## 二、目录（30）

| 码 | 含义 | 来源 | 状态 | 断言 |
| --- | --- | --- | --- | --- |
| SCS-SCHEMA-001 | 帧内 hash 与当前 schema 不一致 | 客户端本地 | 有行为断言 | `frames::detects_cached_hash_mismatch`；`schema.test.ts` |
| SCS-SCHEMA-002 | schema 解析失败 | 客户端本地 | 有行为断言 | `schema.rs` 单测；`schema.test.ts` |
| SCS-SCHEMA-003 | schema 版本不支持（另有开流前 HTTP 409） | 客户端本地 / 服务端·开流前 HTTP | 有行为断言 | `schema.rs::rejects_absent_schema_version`；`schema.test.ts`；协议协商 409 用例 |
| SCS-SCHEMA-004 | codec profile / CodecId 不支持（客户端本地，带 `codecId`/`codecProfileVersion`） | 客户端本地 | 有行为断言 | `error.rs::codec_profile_unsupported_is_scs_schema_004`（含 `codecProfileVersion=Some(3)`、`codec_id=Some(4)`）；`codec.rs::rejects_rle_and_unknown_numeric_codec_ids`；`errors.test.ts` 字段断言 |
| SCS-SCHEMA-005 | 列描述非法（v0.6 由 004 顺延） | 客户端本地 | 有行为断言 | `error.rs::invalid_column_description_is_scs_schema_005`；`writer.rs` profile/列数不一致 |
| SCS-FRAME-001 | frame version 不符（magic/版本） | 客户端本地 | 有行为断言 | `frame.rs::magic_is_compared_bytewise`；`frame.rs` 版本用例 |
| SCS-FRAME-002 | 帧协议版本不支持 | 客户端本地 | 有行为断言 | `frame.rs` 版本用例；`from_protocol(UnsupportedVersion)` |
| SCS-FRAME-003 | type=0 / 未知保留类型 | 客户端本地 | 有行为断言 | `error.rs::unknown_frame_type_from_protocol_is_scs_frame_003` |
| SCS-FRAME-004 | 帧/响应截断 | 客户端本地 | 有行为断言 | `errorBranches.test.ts::流在 END 之前截断` |
| SCS-FRAME-005 | CRC32 失败 | 客户端本地 | 有行为断言 | `retry.test.ts`（破坏 CRC 后重试）；`frame.rs` CRC 单测 |
| SCS-FRAME-006 | 帧顺序/缺口 | 客户端本地 | 有行为断言 | `client.test.ts`（乱序 `frame_index`） |
| SCS-FRAME-007 | 分帧参数非法 | 客户端本地 | 有行为断言 | `client.test.ts`（`frame_rows` 越界等） |
| SCS-DECODE-001 | Zstd 解压失败 | 客户端本地 | 有行为断言 | `retry.test.ts`（坏压缩正文，CRC 重算） |
| SCS-DECODE-002 | Arrow/IPC 解码失败 | 客户端本地 | 有行为断言 | `errorBranches.test.ts::降级后主线程解码失败` |
| SCS-DECODE-003 | 字典/SCHEMA 缺失 | 客户端本地 | 有行为断言 | `frames::missing_schema_without_cache_is_dictionary_missing` |
| SCS-DECODE-004 | Worker 不可用（自动降级主线程） | 客户端本地 | 有行为断言 | `errorBranches.test.ts::Worker 不可用`（含 `decode-degraded`） |
| SCS-DECODE-005 | 单帧超出内存预算 | 客户端本地 | 有行为断言 | `errorBranches.test.ts::单帧超出内存预算`（required/available） |
| SCS-NET-001 | 连接失败 | 客户端本地 | 有行为断言 | `errorBranches.test.ts::连接失败` |
| SCS-NET-002 | HTTP 状态非 2xx | 服务端·开流前 HTTP | 有行为断言 | `retry.test.ts`（4xx 不重试 / 5xx 重试）；`errorBranches.test.ts`（`INVALID_QUERY`/`DATASET_*` 帧回放） |
| SCS-NET-003 | content-type 不符 | 客户端本地 | 有行为断言 | `errorBranches.test.ts::content-type 不符` |
| SCS-NET-004 | 首帧超时 | 客户端本地 | 有行为断言 | `errorBranches.test.ts::首帧超时` |
| SCS-NET-005 | 连接中断（**不再承接 ERROR 帧**） | 客户端本地 | 有行为断言 | `writer.rs` 写失败；`frames.rs` connection reset |
| SCS-NET-006 | 调用方 abort | 客户端本地 | 有行为断言 | `client.test.ts`（AbortController） |
| SCS-FALLBACK-001 | 响应体缺失 | 客户端本地 | 有行为断言 | `errorBranches.test.ts::response.body 为空` |
| SCS-FALLBACK-002 | 分页降级失败（**不再承接 ERROR 帧**） | 客户端本地 | 有行为断言 | `client.test.ts` 分页失败路径 |
| SCS-FALLBACK-003 | JSON 降级失败 | 客户端本地 | 有行为断言 | `errors.test.ts::toSdkError`；`client.test.ts` |
| SCS-FALLBACK-004 | 降级被禁用 | 客户端本地 | 有行为断言 | `errorBranches.test.ts::fallback none` |
| **SCS-SRV-001** | `DATASET_READ_ERROR`（服务端读数据失败） | 服务端·流内 ERROR 帧 | 有行为断言 | `errorBranches.test.ts` ERROR 帧回放；`error.rs::wire_error_codes_map_without_changing_them`（wire_code + message 进 detail，不可重试） |
| **SCS-SRV-002** | `SERVER_SHUTDOWN`（服务端优雅关闭） | 服务端·流内 ERROR 帧 | 有行为断言 | 同上（`SERVER_SHUTDOWN` 回放 + detail 断言） |
| **SCS-SRV-003** | `INTERNAL_ERROR`（服务端内部错误） | 服务端·流内 ERROR 帧 | 有行为断言 | 同上（`INTERNAL_ERROR` 回放） |

汇总：**30 / 30 有行为断言，0 仅映射，0 未覆盖**。
来源分布：客户端本地 26、服务端·开流前 HTTP 1（`SCS-NET-002`；`SCS-SCHEMA-003` 双来源）、
服务端·流内 ERROR 帧 3。

## 三、wire 码（15）与对外码

| wire 码 | 对外码 | 来源 | 状态 |
| --- | --- | --- | --- |
| `PROTOCOL_VERSION_UNSUPPORTED` | SCS-FRAME-002 | 客户端本地 | 有行为断言（Rust 解析器） |
| `CODEC_PROFILE_UNSUPPORTED` | SCS-SCHEMA-004 | 客户端本地（服务端不下发） | 有行为断言 |
| `SCHEMA_VERSION_UNSUPPORTED` | SCS-SCHEMA-003 | 客户端本地 / 开流前 HTTP 409 | 有行为断言 |
| `SCHEMA_HASH_MISMATCH` | SCS-SCHEMA-001 | 客户端本地 | 有行为断言 |
| `FRAME_TOO_LARGE` | SCS-FRAME-004 | 客户端本地 | 有行为断言（帧回放→`switchReason`） |
| `CHECKSUM_MISMATCH` | SCS-FRAME-005 | 客户端本地 | 有行为断言 |
| `FRAME_ORDER_VIOLATION` | SCS-FRAME-006 | 客户端本地 | 有行为断言 |
| `DECOMPRESS_ERROR` | SCS-DECODE-001 | 客户端本地 | 有行为断言 |
| `PROTOCOL_ERROR` | SCS-FRAME-001 | 客户端本地 | 有行为断言（Rust 解析器） |
| `DATASET_READ_ERROR` | **SCS-SRV-001** | 服务端·流内 ERROR 帧 | 有行为断言 |
| `SERVER_SHUTDOWN` | **SCS-SRV-002** | 服务端·流内 ERROR 帧 | 有行为断言 |
| `INTERNAL_ERROR` | **SCS-SRV-003** | 服务端·流内 ERROR 帧 | 有行为断言 |
| `INVALID_QUERY` | SCS-NET-002 | 服务端·开流前 HTTP | 有行为断言 |
| `DATASET_NOT_FOUND` | SCS-NET-002 | 服务端·开流前 HTTP | 有行为断言（ERROR 帧回放） |
| `DATASET_UNAVAILABLE` | SCS-NET-002 | 服务端·开流前 HTTP | 有行为断言（ERROR 帧回放） |

## 四、待办

1. `ErrorBody` 是否增加结构化 `codec_id` / `codec_profile_version`：**不做**（wire 不变），
   现状是客户端本地检出 + `SdkError.codecId` / `.codecProfileVersion`，服务端 detail 不再拼 codec 文本。
2. `SCS-NET-005` / `SCS-FALLBACK-002` 已无 ERROR 帧路径，若产品要求彻底删除，需要同时改
   `writer.rs` / 分页失败路径的对外码，属于破坏性变更，等 v1.0 冻结结论。

# SDK 错误码分支覆盖清单（v1.0 冻结材料）

- 目录版本：v0.6（27 个 `SCS-*`，wire 15 个码），变更见 [MIGRATION.md](MIGRATION.md)
- 判定口径：**有行为断言** = 有用例真正触发该分支并断言码（含 detail/context）；**仅映射无断言** = 只验证
  `wire → SCS` 字符串映射，没有驱动真实分支；**未覆盖** = 无任何断言。
- v1.0 规则：目录内每个码至少 1 条行为断言；只有映射的码必须有「服务端 ERROR 帧 → 对外码 + detail」回放断言。

## 一、SDK 对外错误码（27）

| 码 | 含义 | 状态 | 断言位置 / 行为 |
| --- | --- | --- | --- |
| SCS-SCHEMA-001 | 缓存 schema hash 不匹配 | 有行为断言 | `frames::tests::detects_cached_hash_mismatch`（Rust）；`schema.test.ts`；ERROR 帧 `SCHEMA_HASH_MISMATCH` |
| SCS-SCHEMA-002 | schema 解析失败 | 有行为断言 | `schema.rs` 单测（IPC 截断/非法 metadata）；`schema.test.ts` |
| SCS-SCHEMA-003 | **仅** schema 版本不支持 | 有行为断言 | `schema.rs::rejects_absent_schema_version`；`schema.test.ts`（version 不支持）；ERROR 帧 `SCHEMA_VERSION_UNSUPPORTED` |
| SCS-SCHEMA-004 | codec profile / CodecId 不支持 | 有行为断言 | `error.rs::codec_profile_unsupported_is_scs_schema_004`（Rust）；`errors.test.ts::CODEC_PROFILE_UNSUPPORTED 映射 004 并带 codec_id / codec_profile_version`；`decode-worker/schema.test.ts`（rle / 未知 codec） |
| SCS-SCHEMA-005 | 列描述非法（v0.6 由 004 顺延，号码不复用） | 有行为断言 | `error.rs::invalid_column_description_is_scs_schema_005`（`UnsupportedLogicalType` → 005）；`writer.rs`（profile 决策数与列数不一致 → 005）；`errors.test.ts::v0.6：004 固定为 codec profile，005 为列描述非法` |
| SCS-FRAME-001 | 帧 magic 非法 | 有行为断言 | `frame.rs::magic_is_compared_bytewise`（Rust）；`errorBranches.test.ts::服务端 ERROR 帧 → 硬失败码`（`PROTOCOL_ERROR`） |
| SCS-FRAME-002 | 帧协议版本不支持 | 有行为断言 | `errorBranches.test.ts`（`PROTOCOL_VERSION_UNSUPPORTED` 帧回放） |
| SCS-FRAME-003 | 未知/保留帧类型 | 有行为断言 | `error.rs::unknown_frame_type_from_protocol_is_scs_frame_003`（协议层 `InvalidFrameType(9)` → 003） |
| SCS-FRAME-004 | 帧/响应截断 | 有行为断言 | `errorBranches.test.ts::流在 END 之前截断 → SCS-FRAME-004` |
| SCS-FRAME-005 | CRC 校验失败 | 有行为断言 | `retry.test.ts`（CRC 破坏 → 帧级重试后 `FALLBACK-002`，`switchReason`/预算可见）；`frame.rs` CRC 单测 |
| SCS-FRAME-006 | 帧顺序违规 | 有行为断言 | `client.test.ts`（乱序 `frame_index` → 006） |
| SCS-FRAME-007 | 帧行数/参数非法 | 有行为断言 | `client.test.ts`（`frame_rows` 越界、`firstFrameTimeoutMs <= 0` → 007） |
| SCS-DECODE-001 | Zstd 解压失败 | 有行为断言 | `errorBranches.test.ts`（`DECOMPRESS_ERROR` 帧回放） |
| SCS-DECODE-002 | Arrow/IPC 解码失败 | 有行为断言 | `errorBranches.test.ts::降级后主线程解码失败 → SCS-DECODE-002` |
| SCS-DECODE-003 | 字典/SCHEMA 缺失 | 有行为断言 | `frames::tests::missing_schema_without_cache_is_dictionary_missing`（Rust） |
| SCS-DECODE-004 | Worker 不可用（已自动降级） | 有行为断言 | `errorBranches.test.ts::Worker 不可用：SCS-DECODE-004 降级主线程解码，会话继续` |
| SCS-DECODE-005 | 单帧超出内存预算 | 有行为断言 | `errorBranches.test.ts::单帧超出内存预算 → SCS-DECODE-005 带 required/available` |
| SCS-NET-001 | 连接失败 | 有行为断言 | `errorBranches.test.ts::连接失败 → 降级分页且记录 SCS-NET-001` |
| SCS-NET-002 | HTTP 状态非 2xx | 有行为断言 | `retry.test.ts`（4xx 不重试、5xx 重试）；`errorBranches.test.ts`（`INVALID_QUERY` 帧回放） |
| SCS-NET-003 | content-type 不符 | 有行为断言 | `errorBranches.test.ts::content-type 不符 → SCS-NET-003` |
| SCS-NET-004 | 首帧超时 | 有行为断言 | `errorBranches.test.ts::首帧超时 → 降级分页且记录 SCS-NET-004`（`switchReason`） |
| SCS-NET-005 | 流异常关闭 | 有行为断言 | `errorBranches.test.ts`（`SERVER_SHUTDOWN` 帧回放） |
| SCS-NET-006 | 调用方 abort | 有行为断言 | `client.test.ts`（`AbortController` → 006） |
| SCS-FALLBACK-001 | 响应体缺失 | 有行为断言 | `errorBranches.test.ts::response.body 为空 → SCS-FALLBACK-001` |
| SCS-FALLBACK-002 | 分页降级失败 | 有行为断言 | `errorBranches.test.ts`（`DATASET_READ_ERROR` / `INTERNAL_ERROR` 帧回放） |
| SCS-FALLBACK-003 | JSON 降级失败 | 有行为断言 | `errors.test.ts::toSdkError 保留 SdkError 与 AbortError 语义`；`client.test.ts` 未知错误 |
| SCS-FALLBACK-004 | 降级被禁用 | 有行为断言 | `errorBranches.test.ts::fallback none + 连接失败 → SCS-FALLBACK-004` |

汇总：**27 / 27 有行为断言，0 仅映射，0 未覆盖**。

已移除：`SCS-FRAME-008`（空闲超时），见 [MIGRATION.md §1](MIGRATION.md)。

## 二、wire 错误码（15）

| wire 码 | 对外码 | 状态 | 断言位置 |
| --- | --- | --- | --- |
| `PROTOCOL_VERSION_UNSUPPORTED` | SCS-FRAME-002 | 有行为断言 | `errorBranches.test.ts` ERROR 帧回放 |
| `CODEC_PROFILE_UNSUPPORTED` | **SCS-SCHEMA-004** | 有行为断言 | `decode-worker/schema.test.ts`（rle / 未知 codec / profile 版本）；`errors.test.ts` 映射 + context |
| `SCHEMA_VERSION_UNSUPPORTED` | SCS-SCHEMA-003 | 有行为断言 | `schema.rs` 单测；`schema.test.ts` |
| `SCHEMA_HASH_MISMATCH` | SCS-SCHEMA-001 | 有行为断言 | `frames::detects_cached_hash_mismatch`；`schema.test.ts` |
| `FRAME_TOO_LARGE` | SCS-FRAME-004 | 有行为断言 | `errorBranches.test.ts` ERROR 帧回放（`FRAME_TOO_LARGE` → `switchReason`） |
| `CHECKSUM_MISMATCH` | SCS-FRAME-005 | 有行为断言 | `retry.test.ts`（CRC 破坏） |
| `FRAME_ORDER_VIOLATION` | SCS-FRAME-006 | 有行为断言 | `client.test.ts`（乱序帧） |
| `DECOMPRESS_ERROR` | SCS-DECODE-001 | 有行为断言 | `errorBranches.test.ts` ERROR 帧回放 |
| `PROTOCOL_ERROR` | SCS-FRAME-001 | 有行为断言 | `errorBranches.test.ts` ERROR 帧回放 |
| `DATASET_READ_ERROR` | SCS-FALLBACK-002 | 有行为断言 | `errorBranches.test.ts` ERROR 帧回放 |
| `SERVER_SHUTDOWN` | SCS-NET-005 | 有行为断言 | `errorBranches.test.ts` ERROR 帧回放 |
| `INTERNAL_ERROR` | SCS-FALLBACK-002 | 有行为断言 | `errorBranches.test.ts` ERROR 帧回放 |
| `INVALID_QUERY` | SCS-NET-002 | 有行为断言 | `errorBranches.test.ts` ERROR 帧回放 |
| `DATASET_NOT_FOUND` | SCS-NET-002 | 有行为断言 | `errorBranches.test.ts` ERROR 帧回放 |
| `DATASET_UNAVAILABLE` | SCS-NET-002 | 有行为断言 | `errorBranches.test.ts` ERROR 帧回放 |

汇总：**15 / 15 有行为断言，0 仅映射，0 未覆盖**。

运维态三码（`FRAME_TOO_LARGE`、`DATASET_NOT_FOUND`、`DATASET_UNAVAILABLE`）已用注入式 ERROR 帧 mock
补齐回放断言，不再有「仅映射无断言」。

## 三、v1.0 待办

1. `ErrorBody` 是否增加结构化 `codec_id` / `codec_profile_version` 字段——需要架构师按 §7.1 评审；
   当前以 `detail` 文本 + `SdkError.context` 承载，未改 wire。
2. 上述 3 个运维态码的行为断言（若冻结要求 100%）。
3. 无 GPU 机型上的 `SCS-DECODE-005` 阈值（默认 128 MiB）仍需在 §8 验收环境复核一次。

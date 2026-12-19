# Speedteam 首期 SDK（协议与数据层）

首期交付只覆盖**协议与数据层**：Rust crate `speed-stream` + TS 包 `@speedteam/stream-client`。
不包含任何 UI 组件（`web/packages/table` 与 `apps/web` 的 `.vue` 不在 SDK 范围内）。

冻结基线：ADR-0001 v1.3.1（只读）。规格差异与处理见 [CONFLICTS.md](./CONFLICTS.md)。

## 1. 包结构

```
speedteam/
├── crates/sdk/                          # Rust crate: speed-stream
│   ├── src/
│   │   ├── lib.rs                       # 公共出口与稳定级别
│   │   ├── error.rs                     # SCS-* 错误码 + ADR wire 错误码映射
│   │   ├── frame.rs                     # 36 B 帧头 / 12 B 前缀 / 帧类型
│   │   ├── schema.rs                    # SchemaHandle + ColumnDescriptor
│   │   ├── codec.rs                     # codec 枚举 / profile v2 / FrameConfig
│   │   ├── writer.rs                    # StreamWriter（SCHEMA/DATA/HEARTBEAT/END）
│   │   ├── frames.rs                    # /frames 分页通道 + 注入式 HTTP 传输
│   │   └── observer.rs                  # FrameObserver（staging）
│   ├── tests/golden.rs                  # 帧头字节 + 跨语言 golden 快照
│   └── examples/
│       ├── e2e_roundtrip.rs             # 编码→线格式→解码 闭环
│       └── gen_fixtures.rs              # 生成 TS 侧 golden fixtures
│
├── web/packages/stream-client/          # TS 包: @speedteam/stream-client
│   ├── src/
│   │   ├── index.ts                     # 公共出口
│   │   ├── client.ts                    # createStreamClient / session / 重试预算
│   │   ├── frameStream.ts               # 增量帧解析（半包/粘包/MAGIC 对齐）
│   │   ├── schema.ts                    # loadSchema / LRU 缓存 / 版本硬校验
│   │   ├── decoder.ts                   # Worker 解码器工厂（workerUrl 覆盖）
│   │   ├── decoder.worker.ts            # SDK 独立 Worker chunk
│   │   ├── frames.ts                    # /frames 分页请求（并发 ≤ 3）
│   │   ├── errors.ts                    # ERROR_CATALOG（v0.6：27 个 SCS-* 码）
│   │   └── generated.ts                 # 静态信封类型再导出
│   ├── test/                            # 18 个单测 + golden fixtures
│   └── examples/e2e.mjs                 # 对真实服务跑 /stream 与 /frames
│
└── sdk/
    ├── README.md                        # 本文
    └── CONFLICTS.md                     # 规格 × ADR × 实现的差异清单
```

## 2. 覆盖的契约接口

契约版本：**v1.0（已冻结）**，文件 `SDK需求与接口契约_v1.0.md`（原 `_草案v0.12`）。
§7.4 冻结 36 B 帧头、12 B 前缀、帧类型 1–5、CRC 范围、`from`/`offset`、16 个入口与错误码语义；
§7.5 正式留档引用 [BENCH-PROFILE-V3.md](BENCH-PROFILE-V3.md)（提交 `ae82853` / `6246078`）；§7.6 环境偏差见该文件 §八。


| 契约 §2（Rust） | 实现 | 契约 §4（TS） | 实现 |
| --- | --- | --- | --- |
| `SchemaHandle` | `speed_stream::SchemaHandle` | `createStreamClient` | `createStreamClient` |
| `FrameHeader` | `speed_stream::FrameHeader` | `open` | `client.open(dataset, opts)` |
| `CodecProfile` | `speed_stream::CodecProfile` | `next` / `frames` | `session.next()` / `session.frames()` |
| `FrameConfig` | `speed_stream::FrameConfig` | `abort` / `retry` | `session.abort()` / `session.retry()` |
| `StreamWriter` | `speed_stream::StreamWriter` | `createArrowDecoder` | `createArrowDecoder({worker, workerUrl})` |
| `fetch_frames` | `speed_stream::fetch_frames`（注入传输） | `loadSchema` / `getSchemaCache` | `schema.ts` |
| `SdkError` | `speed_stream::SdkError` | `toSdkError` | `errors.ts` |
| `FrameObserver` | `speed_stream::FrameObserver` | `generated` | `./generated` 子路径 |

## 3. 快速开始

### 3.1 Rust：编码一帧流

```rust
use speed_stream::{CodecProfile, SchemaHandle, StreamConfig, StreamWriter};

let profile = CodecProfile::v2().plan_record_batch(&sample_batch)?;
let physical = speedteam_protocol::build_codec_schema(&logical_schema, 1, &profile)?;
let schema = SchemaHandle::from_schema(physical)?;

let mut writer = StreamWriter::new(sink, schema, StreamConfig::default(), profile).await?;
writer.write_schema().await?;
writer.write_batch(&batch).await?;
writer.finish().await?;
```

`StreamWriter` 只接受 `AsyncWrite + Unpin`，背压由写入 await 施加（ADR §2.3），内部不再缓存整帧。

### 3.2 TS：流式读取 + 分页降级

```ts
import { createStreamClient } from '@speedteam/stream-client';

const client = createStreamClient({
  baseUrl: 'http://127.0.0.1:18088',
  firstFrameTimeoutMs: 5_000,
  retry: { perFrame: 1, total: 3 },
  decoder: { worker: true }, // 默认；可用 workerUrl 指向自托管 chunk
});

const session = await client.open('sales', { offset: 0 });
for await (const frame of session.frames()) {
  render(frame.columns); // 只做数据消费，不含 UI
}
session.close();
```

- **流式连接不重开**：流内可重试错误关闭连接，从最后完整帧的
  `row_offset + row_count` 切到 `/frames`，整会话只切一次，切换不计预算。
- `/frames` 每帧最多 1 次重试（共 2 次尝试）；整表共享 3 次预算。
- 仅连接失败 / 5xx / 中断 / 截断 / CRC / 解压失败可重试；
  4xx、`SCHEMA_VERSION_UNSUPPORTED`、`SCHEMA_HASH_MISMATCH`、`PROTOCOL_*` 不重试。
- 5 s 首帧超时直接走 `/frames`，不计预算；`abort()` 立即结束，不重试、不计预算。
- 预算耗尽进入 JSON 降级状态：`session.mode === 'json'`、`session.degraded === true`，
  并通过 `onDegrade` 回调发出 `{ reason, state, lastError }` 信号；
  服务端 `/api/v1` 尚未接线，客户端**不请求该端点**。
- 重试状态为 `session.retryState`：按 `frameKey` 的 `frameAttempts` + `globalRetries`。
- **零配置预取与窗口（SDK 内部）**：常速预取 2 帧、快速滚动（>3 屏/s，按消费帧
  行距/耗时估算）预取 3 帧；内存保留当前帧 ±3 帧（最多 7 帧），帧交出后窗口外立即释放。
  不对外暴露任何窗口/预取参数，调用方无需配置。
- 未知 `CodecId`（非 1/2/3，含保留值 4）在 Rust 与 TS 两侧均硬报错，不静默按 plain 解释。
- SDK 只在连接层做上述策略；不修改已有 `apps/web` 的演示重连逻辑。

### 3.3 TS：单独使用 `/frames`

```ts
import { fetchFramesPage } from '@speedteam/stream-client';

const page = await fetchFramesPage({
  baseUrl, dataset: 'sales', offset: 2_000, frameRows: 2_000,
});
```

参数固定 `offset` + `frame_rows`（`[500, 4000]`），客户端并发上限 3；响应恒为
`SCHEMA（可选）+ 1 个 DATA + END`，越界/空数据无 DATA。

### 3.4 Rust：`/frames` 重试（与 TS 同口径）

```rust
use speed_stream::{FramesRequest, FramesRetrier, RetryPolicy};

let mut retrier = FramesRetrier::new(RetryPolicy::default()); // 每帧 1 次、整表 3 次
let stream = retrier
    .fetch(&FramesRequest::new(base_url, "sales", 2_000), |http| async move {
        // 调用方注入 HTTP 客户端，返回 FramesHttpResponse { status, body }
        transport(http).await
    })
    .await?; // Err(FramesFetchError) 时看 degraded 判断是否应进入 JSON 降级状态
```

`FramesRetrier` 跨页复用同一个账本；`fetch_frames_with_retry` 是单页便捷入口。

## 4. 稳定级别

对齐契约 §1，**标为「0.x 可能破坏」的不要对外承诺稳定**：

| 级别 | 入口 |
| --- | --- |
| 计划稳定（计划进入 v1） | `FrameHeader`、`PayloadPrefix`、帧类型 / 错误码 / END 原因等静态信封、`SUPPORTED_SCHEMA_VERSIONS`、`./generated` |
| 0.x 可能破坏 | `SchemaHandle`、`CodecProfile`、`FrameConfig`、`SdkError`、`ERROR_CATALOG`、`createStreamClient`、`loadSchema` / `getSchemaCache` |
| staging（实验，随时改） | `StreamWriter`、`FrameObserver`、`fetch_frames` / `FramesRetrier`、`createArrowDecoder`、`retryState` / `onDegrade`、`PrefetchController` / `FrameWindow`（供 table 复用） |

wire 口径（magic、小端、36 B 头、crc32 范围、12 B 前缀、codec 集合、`/frames` 语义）
不属于可变 API，任何改动必须先改 ADR。

## 5. 测试结果（本轮实测）

Rust（`cargo test -p speed-stream`）：

```
unittests src/lib.rs  30 passed
tests/golden.rs        4 passed
合计                  34 passed
```

回归（本轮未改动的协议/数据集）：

```
speedteam-protocol  80 passed
speedteam-dataset   22 passed
```

TS（`pnpm test`，Node 22.23 + type stripping）：

```
protocol-ts      5 passed
decode-worker   15 passed
table           13 passed
apps/web         4 passed
stream-client   29 passed
合计            66 passed
```

其它：

- `pnpm typecheck`：5 个包全绿（含 `web/packages/stream-client`）。
- `pnpm build`：Vite 构建通过。
- `speedteam-server` 本轮未改代码；本沙箱无法重编该 crate（缓存里的 `async-stream`
  产物由另一 rustc 构建），因此沿用 M2/M3 的 server 测试结果，服务端行为由下方 E2E 实测覆盖。

golden 快照覆盖：

- 36 B 帧头逐字节（magic/version/type/frame_index/row_offset/row_count/payload_len/crc32）；
- `frame_index` 从 0 起（规格草案写 1 起，按 ADR 冻结）；
- 12 B 前缀 = 8 B hash + 4 B `uncompressed_len`；
- SCHEMA/DATA/END 三帧完整字节（Rust 生成，TS 解析同一份 fixture）；
- `stats_len = 0` 仍可解析；
- **payload_len 含 12 B 前缀**：`header.payload_len == payload.len()`，且
  `PAYLOAD_PREFIX_LEN + 压缩体长度 == payload_len`；
- **CRC32 覆盖前缀 + 压缩体**：Rust `crc32(payload)` 与 TS
  `crc32Parts(payloadPrefixBytes(hash, uncompressedLen), compressed)` 均等于帧头 `crc32`；
- **参数映射**：`/stream` 请求写 `from`，`/frames` 写 `offset`（均在客户端 URL 测试中断言）。

## 6. E2E 运行方式

先启动后端（fixture 数据在 `fixtures/`）：

```bash
SPEEDTEAM_DATA_ROOT=$PWD/fixtures SPEEDTEAM_BIND=0.0.0.0:18088 \
  cargo run -p speedteam-server
```

TS 端到端（真实 `/stream` + `/frames`）：

```bash
BASE_URL=http://127.0.0.1:18088 DATASET=sales \
  node web/packages/stream-client/examples/e2e.mjs
```

本轮实测输出：

```
stream: mode=stream hash=81e94ef2f08c383e offset=0 rows=1000 bytes=3420 columns=[id:int64, name:utf8, region:utf8]
paged: mode=paged hash=81e94ef2f08c383e offset=0 rows=2000 bytes=6731 columns=[id:int64, name:utf8, region:utf8]
e2e ok
```

Rust 闭环（编码 → 线格式 → 解帧 → 解码）：

```bash
cargo run -p speed-stream --example e2e_roundtrip
# e2e ok: wire_bytes=991 frames=2 rows=1200 schema_hash=b909bd0d41a5b0a0 end_reason=Complete
```

重新生成跨语言 golden（会写入 `web/packages/stream-client/test/fixtures/`，需随代码提交）：

```bash
cargo run -p speed-stream --example gen_fixtures
```

## 7. 未完成边界

1. **JSON v1 兜底未实现**：降级链止步 `/frames`。预算耗尽只进入 JSON 降级**状态**并发信号，
   服务端 `/api/v1` 布线后由业务侧接入；SDK 不请求不存在的端点。
2. **服务端队列容量仍为 2**：规格写 4，ADR 无数字；SDK 的 `queue_depth` 默认 4 仅是配置值，未改服务端。
3. **重试口径已按 ADR v1.4 对齐**：流不重开、单帧 1 次、整表 3 次、耗尽转 JSON 降级；
   Rust 侧 `FramesRetrier` 与 TS 侧共享同一语义（见 CONFLICTS §1.5）。
4. **Rust 侧不内置 HTTP 客户端**：`fetch_frames` 通过注入 future 调用方自带的 HTTP 栈，避免给 SDK 引入重依赖。
5. **分页行数固定 2000**：`session` 尚未暴露 `frame_rows` 配置；预取 2/3 帧、±3 窗口属 UI 侧，SDK 只提供顺序帧与背压。
6. **未发布 npm 包**：TS 包以 `workspace:*` 与源码入口交付，`decoder.worker.ts` 需由消费方打包器产出独立 chunk（`workerUrl` 可覆盖）；正式发布前需补库构建与 peer 约束。
7. **只支持 `schema_version = 1`**：不匹配直接 `SCS-SCHEMA-003` 硬失败，不做 N-1 双解析。
8. **未接入鉴权 / 多数据集并发配额 / 写入回写**。
9. **性能与 DX 指标未验收**：55 FPS、6 人 15 分钟接入等指标本轮不承诺。
10. **服务端未切换到 SDK 的 `StreamWriter`**：继续复用 `crates/protocol` 的现有实现，避免影响已交付的 `/stream`。
11. **`FrameConfig` 算法与 ADR 规划器并存**：SDK 按规格实现「超预算对半 / 低于 128 KB 翻倍」；服务端仍以 ADR §3.7 的列宽估算 + 预设吸附为准。
12. **预取/窗口与 v0.4 文本冲突**：v0.4 §4.1/§4.3/§10 明确写「预取帧数与 ±3 帧窗口由业务/UI 侧实现，SDK 不内置」；
    本轮按产品指令收进 SDK 内部（不暴露参数，零配置）。规格未改，建议产品在下一版修订该条，避免实现与文档相反。

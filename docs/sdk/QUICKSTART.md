# Quickstart：15 分钟渲染出第一屏

> **接口冻结 v1.0.1 · 未发布（源码接入）**
> 代码基线 `main` @ `f0d6c3f`。本文所有命令与片段都在 `examples/sdk-minimal` 里实跑过；包未发布，依赖只能按源码 / git commit / 本地路径接入。

## 0. 前置条件

| 依赖 | 版本 | 说明 |
| --- | --- | --- |
| Rust | `1.81+`（实测 1.100.1） | 服务端示例与 `speed-stream` |
| Node.js | `22+`（实测 22.23.4） | 页面构建；`pnpm` 10.x |
| 浏览器 | 支持 `Worker`（module）+ `ReadableStream` | 否则 SDK 自动切主线程解码并发 `SCS-DECODE-004` |

先拉代码并确认基线：

```bash
git clone https://github.com/kxf3199/speed-server.git
cd speed-server
git rev-parse HEAD   # 本文对应 f0d6c3f6aceb7e52800b3af156f5813393eb492e（文档提交在其之上）
```

依赖引入（当前未发布，两种写法与限制见 [INTEGRATION-CHECKLIST](INTEGRATION-CHECKLIST.md) §1）：

```toml
# Cargo.toml —— 二选一
# 1) 按 commit 引用（推荐，可复现）
speed-stream = { git = "https://github.com/kxf3199/speed-server", rev = "f0d6c3f6aceb7e52800b3af156f5813393eb492e" }
# 2) 本地路径（改 SDK 源码调试时用）
# speed-stream = { path = "../speed-server/crates/sdk" }
```

```jsonc
// package.json —— TS 包未发布，且内部依赖是 workspace:*，
// 远程 npm/git 引用当前不可用；必须在 pnpm workspace 内用 workspace:*（示例即此方式）
"dependencies": { "@speedteam/stream-client": "workspace:*" }
```

## 1. 启动最小服务端

示例服务端用合成数据（20,000 行 × 5 列）实现 `/stream` 与 `/frames`，并托管页面。

```bash
cargo run -p sdk-minimal-server
# sdk-minimal-server: rows=20000 schema_hash=... codec_profile=v3
#   stream : http://127.0.0.1:18090/api/v2/datasets/sales/stream?from=0
#   frames : http://127.0.0.1:18090/api/v2/datasets/sales/frames?offset=0&frame_rows=2000
#   page   : http://127.0.0.1:18090/
```

换端口：`EXAMPLE_BIND=0.0.0.0:18091 cargo run -p sdk-minimal-server`。

先确认两个端点真的在出帧（`curl -sI` 看响应头，`--output` 存二进制）：

```bash
curl -sI 'http://127.0.0.1:18090/api/v2/datasets/sales/frames?offset=0&frame_rows=2000' \
  | grep -i 'content-type\|x-speedteam'
# content-type: application/vnd.speedteam.arrow-stream;v=1
# x-speedteam-codec-profile: v3
# x-speedteam-rows-total: 20000
# x-speedteam-schema-hash: ...
```

## 2. 构建并打开页面

```bash
# 仓库根装一次依赖即可（示例页面已是 pnpm workspace 成员）
pnpm install
pnpm --filter @speedteam-example/sdk-minimal-web build

# 服务端仍在运行，直接打开
open http://127.0.0.1:18090/     # Linux: xdg-open，Windows: start
```

开发模式（热更新，`/api` 由 Vite 代理到 `127.0.0.1:18090`）：

```bash
pnpm --filter @speedteam-example/sdk-minimal-web dev   # http://127.0.0.1:5174
```

## 3. 预期结果

- 页面出现 5 列表格：`id / region / channel / amount / ts`，首屏先出 1,000 行，后续按帧追加，最多 3,000 行。
- 页面顶部状态变为 `完成：mode=stream 帧数=2 渲染行数=3000`（实测值；帧数取决于你渲染到第几帧）。
- 控制台第一行形如：

```text
[sdk] mode=stream schema_hash=15ee340501875dd frame_index=0 rows=1000 compressed_bytes=2953
```

`schema_hash` 为 8 B 十六进制的非补零写法（不透明比较，别解析）、`frame_index` 从 0、`compressed_bytes` 是含 12 B 前缀的压缩载荷长度。响应头里的 `x-speedteam-schema-hash` 是补零到 16 位的同一数值，两种写法都可用于 `X-Speedteam-Schema-Hash` 请求头。

## 4. 最小服务端片段（写端）

真实实现见 [`examples/sdk-minimal/server/src/main.rs`](../../examples/sdk-minimal/server/src/main.rs)。关键四步：

```rust
// 未发布（源码接入）· 摘自 examples/sdk-minimal/server/src/main.rs
use speed_stream::{FrameConfig, SchemaHandle, StreamConfig, StreamWriter};
use speedteam_protocol::{build_codec_schema, plan_profile, ProfileConfig};

// 1) 用样本行规划 codec profile（规则表需要 NDV / 单调比例）
let sample = batch.slice(0, 2_000);
let profile = plan_profile(&sample, &ProfileConfig::default());

// 2) 把 profile 写进物理 schema 的 metadata，得到 SDK 的 SchemaHandle
let physical = build_codec_schema(&logical_schema, 1, &profile)?;
let schema = SchemaHandle::from_schema(physical)?;

// 3) 任意 AsyncWrite + Unpin 都能当出口（这里直接写内存）
let mut writer =
    StreamWriter::new(&mut body, schema, StreamConfig::default(), profile.clone()).await?;

// 4) SCHEMA → DATA… → END(complete)
writer.write_schema().await?;
writer.write_batch(&batch.slice(0, 1_000)).await?;
writer.finish().await?;
```

分页端点用 `offset` + `frame_rows`（`[500, 4000]`），**不使用** `limit`；响应恒为「SCHEMA（可选）+ 1 个 DATA + END」：

```rust
// 未发布（源码接入）· examples/sdk-minimal/server/src/main.rs#frames
let mut body: Vec<u8> = Vec::new();
let mut writer =
    StreamWriter::new(&mut body, schema.clone(), StreamConfig::default(), profile.clone()).await?;
writer.write_schema().await?;                       // hash 命中时再从 body 头部裁掉这帧
if offset < rows_total {
    let rows = (frame_rows as u64).min(rows_total - offset) as usize;
    writer.write_batch(&dataset.slice(offset as usize, rows)).await?;
}
writer.finish().await?;
```

流式端点把 `AsyncWrite` 换成「通道写端」，写到通道阻塞就是背压，不需要应用层 ACK：

```rust
// 未发布（源码接入）· 生产者在独立任务里写 duplex，读端转发成响应体
let (sink, mut reader) = tokio::io::duplex(64 * 1024);
tokio::spawn(async move { produce_stream(dataset, from, steady_rows, true, sink).await });
```

## 5. 最小客户端片段（读端）

```ts
// 未发布（源码接入）· examples/sdk-minimal/web/src/main.ts
import { createStreamClient } from '@speedteam/stream-client';

const client = createStreamClient({
  baseUrl: '',            // 同源；分域部署时填 'http://127.0.0.1:18090'
  firstFrameTimeoutMs: 5_000,
  retry: { perFrame: 1, total: 3 },
  onDegrade: (signal) => console.warn('进入 JSON 降级状态', signal.reason, signal.lastError.code),
  onDecodeDegraded: (info) => console.warn('已切主线程解码', info.code, info.reason),
});

const session = await client.open('sales');
const first = await session.next();
if (first === null) {
  throw new Error('没有收到帧');
}
console.log(session.schema.schemaHash, first.frame.frameIndex, first.meta.compressedBytes);
session.close();
```

`session.next()` 返回 `FrameResult | null`；`null` 表示本次响应已结束（END 帧到达）。数据只在 `result.frame.columns` 里，**不会**给你 Arrow 对象。

## 6. 用原生列表渲染前 N 行

不提供表格组件，也不允许引入 UI 框架；下面就是示例页面的完整渲染逻辑（节选）：

```ts
// 未发布（源码接入）
import type { DecodedFrame, FrameResult } from '@speedteam/stream-client';

// ColumnView 由 @speedteam/protocol-ts 定义；不想多引一个包就从 DecodedFrame 取别名
type ColumnView = DecodedFrame['columns'][number];

const textDecoder = new TextDecoder();

function cellText(column: ColumnView, row: number): string {
  if (column.validity && column.validity[row] === 0) return '∅';        // null
  if (column.utf8) {                                                    // utf8 / dictionary<utf8>
    const { offsets, bytes } = column.utf8;
    return textDecoder.decode(bytes.subarray(offsets[row], offsets[row + 1]));
  }
  if (column.values === null) return '';
  if (Array.isArray(column.values)) return `${column.values[row].byteLength} B`; // binary 未展开
  const value = (column.values as unknown as ArrayLike<number | bigint>)[row];
  return typeof value === 'bigint' ? value.toString() : String(value);
}

function appendRows(result: FrameResult, budget: number): number {
  const rows = Math.min(result.frame.rowCount, budget);
  const fragment = document.createDocumentFragment();
  for (let row = 0; row < rows; row += 1) {
    const tr = document.createElement('tr');
    for (const column of result.frame.columns) {
      const td = document.createElement('td');
      td.textContent = cellText(column, row);
      tr.appendChild(td);
    }
    fragment.appendChild(tr);
  }
  document.querySelector('#rows')!.appendChild(fragment);
  return rows;
}
```

## 7. Worker chunk 与 `workerUrl`

SDK 默认用 `new URL('./decoder.worker.ts', import.meta.url)` 起独立 Worker；打包器不一定能猜出这个路径，推荐显式产出 chunk 并覆盖：

```ts
// 未发布（源码接入）· examples/sdk-minimal/web/src/main.ts
import decoderWorkerUrl from './decoder.worker.ts?worker&url';   // Vite：独立 chunk
import { startDecodeWorker } from '@speedteam/decode-worker';    // 该 chunk 的内容

const client = createStreamClient({ decoder: { workerUrl: decoderWorkerUrl } });
```

- 自托管：把产出的 chunk 放到自己的静态目录，`workerUrl` 指向最终 URL（含 hash 文件名）。
- SSR / Node：`typeof Worker === 'undefined'` 时 SDK 自动用主线程解码，不发降级事件；显式调试可用 `decoder: { worker: false }`（**不满足 55 FPS 指标**）。
- Worker 构造失败或崩溃：自动切主线程解码并发 `decode-degraded`（`SCS-DECODE-004`），会话继续，**不允许静默**。

## 8. 常见失败与排查

| 现象 | 错误码 | 一条排查命令 / 关键字 |
| --- | --- | --- |
| 5 s 没等到首帧，`session.mode` 变 `paged` | `SCS-NET-004` | `curl -sN -o /dev/null -w '%{time_starttransfer}\n' '<base>/api/v2/datasets/sales/stream?from=0'`；关键字 `first frame timeout` |
| 请求 200 但直接报格式错误 | `SCS-NET-003` | `curl -sI '<base>/api/v2/datasets/sales/stream?from=0' \| grep -i content-type`，必须是 `application/vnd.speedteam.arrow-stream;v=1` |
| 数据不出、控制台有降级提示 | `SCS-DECODE-004` | 面板 Network 里看 worker chunk 是否 404；关键字 `decode-degraded` |
| 404 | `SCS-NET-002`（`httpStatus=404`） | `curl -s '<base>/api/v2/datasets/sales/frames?offset=0&frame_rows=2000' \| head -c 200`，看 `dataset not found` |
| 409 | `SCS-SCHEMA-003` | 服务端 `schema_version` 高于客户端支持集 `[1]`，升级客户端，不要重试 |

每个错误码的处置见 [ERROR-CODES](ERROR-CODES.md)。

## 9. 本次实跑记录（可复现）

| 检查 | 命令 | 实测 |
| --- | --- | --- |
| `/frames` 正常页 | `curl -s -o /tmp/f -w '%{http_code} %{size_download}\n' '<base>/api/v2/datasets/sales/frames?offset=0&frame_rows=2000'` | `200 5666`，响应头含 `x-speedteam-rows-total: 20000` |
| hash 命中省略 SCHEMA | 带 `X-Speedteam-Schema-Hash` 再请求同一页 | 体积 `2348 → 1917`（少一个 SCHEMA 帧） |
| 越界 offset | `frame_rows=2000&offset=99999` | `200`，仅 `SCHEMA + END(complete)`，538 B |
| 非法 `frame_rows` | `frame_rows=499` | `400`，`{"code":"INVALID_QUERY", ...}` |
| 未知数据集 | `datasets/nope/frames` | `404`，`{"code":"DATASET_NOT_FOUND", ...}` |
| `/stream` 全量 | `curl -s -o /tmp/s -w '%{http_code} %{size_download}\n' '<base>/api/v2/datasets/sales/stream?from=0'` | `200 56026` |
| 真实 SDK 解析 | `BASE_URL=<base> DATASET=sales node web/packages/stream-client/examples/e2e.mjs` | `stream: mode=stream ... rows=1000` / `paged: ... rows=2000` / `e2e ok` |
| 页面渲染 | headless Chrome 打开 `<base>/` | `mode=stream`，`#rows tr` 计 3000 行，表头 `id,region,channel,amount,ts` |

## 10. 下一步

- 想弄清 schema / 帧 / codec / 背压为什么这样设计：[CONCEPTS](CONCEPTS.md)
- 要接真实页面（无限滚动、跳行、取消、错误态）：[RECIPES](RECIPES.md)
- 要上线前逐项自查：[INTEGRATION-CHECKLIST](INTEGRATION-CHECKLIST.md)

# sdk-minimal：最小可运行示例

> **接口冻结 v1.0.1 · 未发布（源码接入）** · 代码基线 `main` @ `852508e`

一个能跑通的最小闭环：Rust 服务端（合成 20,000 行数据）+ 原生 DOM 页面（无框架）。目的是让第一次接入的人**在 15 分钟内看到数据**，而不是演示功能完整度。

```text
examples/sdk-minimal/
├── server/                 # axum 服务端：/stream、/frames、静态托管 web/dist
│   ├── Cargo.toml
│   └── src/main.rs
└── web/                    # Vite + TS + 原生 DOM
    ├── index.html
    ├── src/main.ts         # createStreamClient → open → next → 渲染 <table>
    ├── src/decoder.worker.ts  # SDK 的独立 Worker chunk（?worker&url）
    ├── vite.config.ts
    └── package.json
```

## 1. 从零启动

```bash
# 0) 前置：Rust 1.81+、Node 22+、pnpm 10.x
cd speed-server

# 1) 装依赖（仓库根一次即可；示例页面是 pnpm workspace 成员）
pnpm install

# 2) 先构建 protocol-ts（其他包依赖它的 dist）
pnpm --filter @speedteam/protocol-ts build

# 3) 构建示例页面 → examples/sdk-minimal/web/dist
pnpm --filter @speedteam-example/sdk-minimal-web build

# 4) 起服务端（默认 127.0.0.1:18090）
cargo run -p sdk-minimal-server

# 5) 打开页面
xdg-open http://127.0.0.1:18090/     # macOS: open，Windows: start
```

控制台应打印：

```text
sdk-minimal-server: rows=20000 schema_hash=<hex> codec_profile=v3
  stream : http://127.0.0.1:18090/api/v2/datasets/sales/stream?from=0
  frames : http://127.0.0.1:18090/api/v2/datasets/sales/frames?offset=0&frame_rows=2000
  page   : http://127.0.0.1:18090/
```

页面应显示 5 列表格（`id / region / channel / amount / ts`），状态行 `完成：mode=stream 帧数=2 渲染行数=3000`，浏览器控制台第一行：

```text
[sdk] mode=stream schema_hash=15ee340501875dd frame_index=0 rows=1000 compressed_bytes=2953
```

## 2. 开发模式（可选）

```bash
# 另开一个终端，保留服务端在跑
pnpm --filter @speedteam-example/sdk-minimal-web dev    # http://127.0.0.1:5174
```

Vite 已把 `/api` 代理到 `http://127.0.0.1:18090`，页面里 `baseUrl` 留空即可（同源）。

## 3. 服务端实现要点

| 端点 | 实现位置 | 说明 |
| --- | --- | --- |
| `GET /api/v2/datasets/{dataset}/stream` | `server/src/main.rs` 的 `stream` / `produce_stream` | 用 `StreamWriter` 写 SCHEMA → DATA… → END；写进 `tokio::io::duplex`，读端转发成响应体，写阻塞即背压 |
| `GET /api/v2/datasets/{dataset}/frames` | `frames` | 单帧响应；`X-Speedteam-Schema-Hash` 命中时把 SCHEMA 帧从响应体头部裁掉 |
| `GET /`、`/assets/*` | `static_file` | 托管 `web/dist`；目录不存在时返回提示文案 |
| 其它 `/api/*` | — | 未实现；示例只服务 `sales` 一个数据集 |

关键点：

- 只允许 `sales` 一个数据集，其余返回 `404 DATASET_NOT_FOUND`。
- `offset` / `from` / `frame_rows` 非法返回 `400 INVALID_QUERY`；`frame_rows` 合法区间 `[500, 4000]`。
- 响应头固定包含 `content-type: application/vnd.speedteam.arrow-stream;v=1`、`x-speedteam-schema-hash`、`x-speedteam-schema-version`、`x-speedteam-codec-profile: v3`、`x-speedteam-rows-total`、`x-accel-buffering: no`。
- 每帧之间 `sleep 20 ms` 只是为了让流式过程肉眼可见，生产实现不要照抄。
- `END` 帧的 `rows_total` 由 `StreamWriter` 填为**本次写出行数**；数据集总行数请以 `x-speedteam-rows-total` 响应头为准。

## 4. 页面实现要点

- 只用 `createStreamClient` + `open` + `next`，渲染走原生 `<table>`；不含 Vue / 组件库 / 状态管理。
- `decoder.workerUrl` 由 `import decoderWorkerUrl from './decoder.worker.ts?worker&url'` 提供，避免打包器猜路径。
- `onDegrade` / `onDecodeDegraded` 只改状态文案，不做 toast/弹窗。
- 最多渲染 3,000 行；不做虚拟滚动。

## 5. 自定义

| 需求 | 做法 |
| --- | --- |
| 换端口 | `EXAMPLE_BIND=0.0.0.0:18091 cargo run -p sdk-minimal-server` |
| 换数据量 | 改 `server/src/main.rs` 的 `ROWS` |
| 换帧大小 | `/stream?frame_rows=4000`（`[500, 4000]`）；`/frames?frame_rows=500` |
| 从某行开始 | `/stream?from=10000`、`/frames?offset=10000` |

## 6. 已知限制

1. 合成数据，不读 parquet / 不接数据集注册表。
2. 无鉴权、无 CORS（页面必须由本服务托管，或自己在 Vite 里配代理）。
3. 无心跳（数据量小、20 ms/帧，不会触发空闲）；生产实现应每 10 s 发 `HEARTBEAT`。
4. `END` 的 `rows_total` 是本次写出行数，不是数据集总行数（见 §3）。
5. 示例不演示 `/frames` 的客户端并发（SDK 内部限流 3）。

## 7. 相关文档

- [Quickstart](../docs/sdk/QUICKSTART.md)
- [Concepts](../docs/sdk/CONCEPTS.md)
- [API Reference](../docs/sdk/API-REFERENCE.md)
- [Integration checklist](../docs/sdk/INTEGRATION-CHECKLIST.md)

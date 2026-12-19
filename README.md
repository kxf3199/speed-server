# Speedteam 表格流式浏览工程

ADR-0001 v1.3.1（已冻结）的 Rust + pnpm 落地。当前完成 **M1（协议冻结）与 M2 后端**
（`/stream`、`/frames`、帧写出器、会话级帧行数与优雅停机）；前端解码与表格渲染属 M3。

## 目录

```
speedteam/
├── Cargo.toml                      # Rust workspace（protocol / dataset / server / bench）
├── rust-toolchain.toml             # 固定 1.100.1 + rustfmt + clippy
├── package.json / pnpm-workspace.yaml
├── crates/
│   ├── protocol/                   # 协议真源：帧、载荷、SCHEMA、codec、错误码、TS 生成
│   ├── dataset/                    # ParquetSource / DatasetRegistry / 会话级帧规划
│   ├── server/                     # 健康检查、/stream、/frames、帧写出器
│   └── bench/                      # 帧层微基准骨架
├── web/packages/protocol-ts/       # 生成类型 + 手写 wire/view 类型 + 常量一致性测试
├── scripts/                        # gen-protocol.sh、netem.sh
├── deploy/                         # Nginx / systemd / 环境变量示例
└── .github/workflows/ci.yml        # fmt / clippy / test / 生成物零 diff / typecheck / TS test
```

## 环境要求

- Rust：按 `rust-toolchain.toml` 自动安装（1.100.1，含 rustfmt/clippy）
- arrow-rs / parquet：`60.2.0`（Cargo.lock 锁定；ADR 要求 >= 60.0.0）
- Node.js 22 + pnpm 10.12.4
- C 链接器（`build-essential`）与常用 libc 开发包

## 快速开始

```bash
pnpm install
bash scripts/gen-protocol.sh
git diff --exit-code -- web/packages/protocol-ts/src/generated

cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

pnpm -r --if-present typecheck
pnpm -r --if-present test
pnpm -r --if-present build
```

运行服务与部署：

```bash
cargo run -p speedteam-dataset --example write-fixture -- fixtures/sales.parquet 5000
SPEEDTEAM_DATA_ROOT=$PWD/fixtures SPEEDTEAM_BIND=127.0.0.1:8088 cargo run -p speedteam-server

curl -s localhost:8088/healthz
curl -s localhost:8088/readyz
```

```bash
cargo build --release -p speedteam-server
sudo install -m 0644 deploy/systemd/speedteam-server.service /etc/systemd/system/
sudo install -m 0644 deploy/speedteam.env.example /etc/speedteam/server.env
sudo cp deploy/nginx/speedteam.conf /etc/nginx/conf.d/speedteam.conf
```

网络条件：`sudo scripts/netem.sh apply a eth0`（100 Mbps/30 ms）、
`sudo scripts/netem.sh apply b eth0`（10 Mbps/100 ms）、`sudo scripts/netem.sh clear eth0`。

## 已实现（M1 + M2 后端）

| 能力 | 位置 | 关键点 |
| --- | --- | --- |
| 帧头 / 帧边界 | `protocol::frame` | 36 B 小端；MAGIC 逐字节；`frame_type` 原始 u16（0 非法、>=6 保留可跳过）；粘包/半包/1 字节切片；8 MiB 上限 |
| 载荷前缀 / Zstd / CRC | `protocol::payload` | `[8B schema_hash][4B uncompressed_len]`；Zstd level 3；CRC32 覆盖前缀 + 压缩正文 |
| SCHEMA payload | `protocol::schema` | `[4B len][schema message][4B stats_len][stats]`；hash 只取 schema message 段 SHA-256 前 8 B（u64 LE）；stats 不入 hash；metadata 确定性排序 |
| DATA payload | `codec::profile` | `[DictionaryBatch...][RecordBatch]` 自包含；每帧新建 tracker；字典全量、id 顺序稳定 |
| codec | `codec::{plain,dictionary,delta}` | profile v2；r1/r2/r3/r4 规则；delta 32/64 位约束用 i128 严格小于；编码期越界报错 |
| ERROR / END / HEARTBEAT | `protocol::frame_body` | 统一 `encode_frame_body` / `decode_frame_body`；END reason 四值；HEARTBEAT 36 B 全零 |
| 错误码三通道 | `protocol::error` | 客户端本地 / ERROR 帧（仅三码）/ HTTP 400·404·409·503·500 |
| TS 类型 | `web/packages/protocol-ts` | FrameType/CodecId 数值联合 + 运行时常量；Error/End 由 ts-rs 生成；`wire/` 与 `view.ts` |
| `/stream` | `server::routes::stream` + `server::stream` | chunked；首帧 1,000；会话级固定帧行数；`frame_index` 连续、`row_offset` 首尾相接；容量 2 通道背压 |
| `/frames` | `server::routes::frames` | SCHEMA 可选 + 单 DATA + END；hash 命中省 SCHEMA；越界/空集只发 END |
| 响应头 | `server::routes::error` | `X-Speedteam-{Schema-Hash,Schema-Version,Codec-Profile,Rows-Total,Row-Offset}`、`X-Accel-Buffering: no`、`Cache-Control: no-store` |
| 会话规划 | `dataset::planner` | 请求值 > `SPEEDTEAM_FRAME_ROWS` > 按列宽估算；估算优先吸附 500/1000/2000/4000，夹在 [500, 4000] |
| 心跳 / 停机 | `server::stream::heartbeat` + `main` | 10 s 无 DATA 发 HEARTBEAT（best-effort）；SIGTERM 置 watch 信号，活跃流 END(`server_shutdown`) |
| 流内错误 | `server::stream` | 读失败 → `DATASET_READ_ERROR`；编码断言失败 → `INTERNAL_ERROR`；ERROR 后关闭，不发 END |

> schema message 段 = 单条 Arrow IPC schema message（含 IPC continuation + metadata length），
> 不含 SCHEMA 载荷外层的 4 B `schema_msg_len`。

### 接口

```text
GET /api/v2/datasets/{dataset}/stream?from=0[&frame_rows=500..4000][&max_schema_version=1]
GET /api/v2/datasets/{dataset}/frames?offset=0[&frame_rows=500..4000]
```

- `/stream` 首个 DATA 固定 1,000 行，其后使用会话帧行数；`from >= rows_total` 只发 END。
- `/frames` 默认 2,000 行，响应体为「SCHEMA（可选）+ 1 DATA + END」。
- 两个端点都接受 `X-Speedteam-Schema-Hash`：匹配则省略 SCHEMA 帧。
- 开流前错误：400 `INVALID_QUERY`、404 `DATASET_NOT_FOUND`、409 `SCHEMA_VERSION_UNSUPPORTED`、
  503 `DATASET_UNAVAILABLE`、500 `INTERNAL_ERROR`。

### 协议常量

- 信封版本 1，codec profile 版本 2，stats_version 1。
- 帧类型：`1 SCHEMA / 2 DATA / 3 HEARTBEAT / 4 ERROR / 5 END`。
- CodecId：`1 plain / 2 dictionary / 3 delta / 4 rle（保留禁用）`。
- 结束原因：`complete / row_limit / server_shutdown / error`。

## 测试

```bash
cargo test --workspace     # 132 项（含 11 项 M2 端到端）
pnpm -r --if-present test  # 3 项（生成常量）
```

M2 端到端覆盖：整段流的 SCHEMA/DATA/END 顺序、`frameIndex` 连续、`rowOffset` 首尾相接、
首帧 1,000、请求帧行数会话内固定、默认 `/frames` 2,000、hash 命中省略 SCHEMA、越界偏移只发 END、
空数据集、400/404/409/503、编码失败 ERROR 帧、SIGTERM 时 END(`server_shutdown`)。

## 边界与已知偏差

1. **DictionaryBatch id**：arrow-rs 60 起由 IPC writer 按「字典列出现顺序」分配，无法写绝对列序号；
   本实现把同一序号写进 `Field.dict_id`，schema 声明与消息一致。
2. **delta 规划输入**：`plan_profile` 仅基于样本（默认 2,000 行），Parquet footer 列统计未接入；
   编码期仍按 §3.5.1 严格断言。
3. **写超时**：`SPEEDTEAM_STREAM_WRITE_TIMEOUT` 已解析，但 chunked body 的 socket 写阻塞未做
   300 s 主动超时（依赖客户端断开与 hyper 背压）；慢消费者指标留待 M4。
4. **MAX_PAYLOAD_BYTES**：协议固定 8 MiB，`SPEEDTEAM_MAX_PAYLOAD_BYTES` 尚未做成运行时配置。
5. **前端未做**：decode-worker（`frameCodec.ts` / `recordBatch.ts`）、`packages/table`、`apps/web`
   与「连续渲染 20 屏」的浏览器验收属 M3；当前 M2 验收以服务端帧序列与 HTTP 契约替代。
6. **codec 范围**：M2 最低要求仅 plain，本实现按 profile v2 输出 dictionary/delta（M3 能力提前落地）。
7. **bench**：仅覆盖帧头/前缀/CRC/整帧拼装；payload 与 codec 吞吐属 M4。

## 数据与部署

- 数据集为只读 Parquet，启动时扫描 `SPEEDTEAM_DATA_ROOT` 下 `*.parquet`。
- `/healthz` 只看进程存活；`/readyz` 要求至少一个数据集且全部 `row_count > 0`。
- Nginx 配置关闭 buffering/gzip、chunked 直通、300s 超时；systemd 以只读数据目录运行。

# Speedteam 表格流式浏览工程骨架

ADR-0001 的 Rust + pnpm 落地基线。本仓库只实现 **不依赖 ADR v1.1 未定稿部分** 的基础骨架：
帧头与帧边界、静态信封类型与 TS 生成链路、只读 Parquet 数据访问、会话级固定分帧、
健康检查与部署配置。

> 口径以架构师确认的 v1.1 定稿摘要为准，优先于仓库内 ADR 现状文档。

## 目录

```
speedteam/
├── Cargo.toml                      # Rust workspace（protocol / dataset / server / bench）
├── rust-toolchain.toml             # 固定 1.100.1 + rustfmt + clippy
├── package.json / pnpm-workspace.yaml
├── crates/
│   ├── protocol/                   # 协议真源：帧头、错误码、codec 声明、TS 生成
│   ├── dataset/                    # ParquetSource / DatasetRegistry / FramePlanner
│   ├── server/                     # /healthz、/readyz 与开流前校验骨架
│   └── bench/                      # 帧层微基准骨架
├── web/packages/protocol-ts/       # 生成的 TS 类型 + 手写帧头解析
├── scripts/                        # gen-protocol.sh、netem.sh
├── deploy/                         # Nginx / systemd / 环境变量示例
└── .github/workflows/ci.yml        # fmt / clippy / test / 生成物零 diff / typecheck
```

## 环境要求

- Rust：按 `rust-toolchain.toml` 自动安装（1.100.1，含 rustfmt/clippy）
- Node.js 22 + pnpm 10.12.4
- 本地需有 C 链接器（`build-essential`）与常见的 OpenSSL 运行库

## 快速开始

```bash
# 1. 安装前端依赖并生成/校验协议类型
pnpm install
bash scripts/gen-protocol.sh
git diff --exit-code -- web/packages/protocol-ts/src/generated

# 2. Rust 质量门禁（与 CI 一致）
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# 3. 前端类型检查与构建
pnpm -r typecheck
pnpm -r build
```

## 运行服务

```bash
# 生成一个本地夹具（零依赖，纯 Parquet 写盘）
cargo run -p speedteam-dataset --example write-fixture -- fixtures/sales.parquet 5000

SPEEDTEAM_DATA_ROOT=$PWD/fixtures SPEEDTEAM_BIND=127.0.0.1:8088 \
  cargo run -p speedteam-server
```

```bash
curl -s localhost:8088/healthz   # {"status":"ok"}
curl -s localhost:8088/readyz    # 200：datasets/total_rows；无数据集或存在零行数据集时 503
```

服务日志为结构化 JSON（stdout），SIGTERM/SIGINT 触发优雅停机。

## 测试覆盖

| 模块 | 覆盖点 |
| --- | --- |
| `protocol::frame` | 36B 帧头小端字段布局、往返、MAGIC 按字节比较、版本/类型/载荷上限、心跳无载荷、12B 前缀往返与上限、CRC32 标准向量、粘包、半包（逐偏移切分）、1 字节切片、损坏 MAGIC、超长载荷声明 |
| `protocol::error` | 三通道错误码归属、400/404/409/503 映射、ERROR 帧只允许三个服务端码、ErrorBody/EndBody 序列化 |
| `protocol::schema` | SHA-256 前 8B 的 `schema_hash` 已知向量、codec 声明覆盖后的 hash 变化、`speedteam.codec` 读取与错误分支 |
| `dataset::planner` | 帧行数边界 [500,4000]、首帧固定 1,000、其余会话级固定、分帧无空洞/无重叠、尾帧截断、缓存键 `${offset}:${count}` |
| `dataset::parquet_source` | 元数据读取、首帧读取、跨 row group 读取、尾帧截断、越界空批、sample 默认实现 |
| `dataset::registry` | 目录非法、空目录不 ready、按 key 排序加载、零行数据集阻塞 ready、损坏文件报错 |
| `server` | /healthz 200、/readyz 200/503 分支、配置默认值与非法值、Accept 协商、参数校验、响应头常量 |

## 协议要点（已固化）

- 帧头固定 36 字节小端；`MAGIC` 按字节比较（`STRM`）。
- 载荷前置区 12 字节 `[8B schema_hash][4B uncompressed_len]`；HEARTBEAT 无前缀、无载荷。
- `payload_len` / `uncompressed_len` 上限 8 MiB。
- `schema_hash` = SHA-256(SCHEMA payload) 前 8 字节；codec 声明位于 `Field.custom_metadata["speedteam.codec"]`，因此天然被覆盖。
- 帧大小**会话级固定**，仅 `/stream` 首帧固定 1,000 行；缓存键 `${row_offset}:${row_count}`。
- 错误码三通道：HTTP（400/404/409/503）、ERROR 帧（仅 `DATASET_READ_ERROR` / `SERVER_SHUTDOWN` / `INTERNAL_ERROR`）、客户端本地（含 `CODEC_PROFILE_UNSUPPORTED`）。
- `/frames`：`offset` + `frame_rows`（500–4,000）；两接口统一 `X-Speedteam-*` 响应头，`rows_total` 走响应头。
- TS 生成物（5 个）：`CodecId.ts`、`ErrorCode.ts`、`ErrorBody.ts`、`EndReason.ts`、`EndBody.ts`；
  手写部分只有 `wire/header.ts`（帧头 + 12B 前缀 + `FrameType` 数值常量）。

## 部署

```bash
# 二进制与静态资源
cargo build --release -p speedteam-server
install -m 0755 target/release/speedteam-server /srv/speedteam/bin/speedteam-server

# systemd
sudo install -m 0644 deploy/systemd/speedteam-server.service /etc/systemd/system/
sudo install -m 0644 deploy/speedteam.env.example /etc/speedteam/server.env
sudo systemctl daemon-reload && sudo systemctl enable --now speedteam-server

# Nginx（含 chunked 直通、gzip off、300s 超时）
sudo cp deploy/nginx/speedteam.conf /etc/nginx/conf.d/speedteam.conf
sudo nginx -t && sudo systemctl reload nginx
```

网络条件注入：`sudo scripts/netem.sh apply a eth0`（A 档 100 Mbps/30 ms）、
`sudo scripts/netem.sh apply b eth0`（B 档 10 Mbps/100 ms）、`sudo scripts/netem.sh clear eth0`。

## 已完成 / 未完成边界

**已完成**

1. Rust workspace（protocol / dataset / server / bench）、pnpm 骨架、固定工具链、CI。
2. `frame.rs`：36B 帧头小端编解码、MAGIC 按字节比较、12B 前缀、CRC32、粘包/半包/1 字节切片单测。
3. `ErrorBody` / `EndBody` / `ErrorCode` / `EndReason` / `CodecId` 与 ts-rs 生成链路；
   生成物入库并由 CI `git diff --exit-code` 校验。`FrameType` 线上是 `u16`，ts-rs 只会生成
   字符串联合，故在 `wire/header.ts` 手写数值常量，避免类型语义与线上不一致。
4. `crates/dataset`：`ParquetSource`、`DatasetRegistry`、`FramePlanner`（会话级固定帧、首帧 1,000 行）。
5. Nginx / systemd / env 示例、`netem.sh`、`bench` 骨架、`/healthz` 与 `/readyz`。

**未完成（等 ADR v1.1 定稿）**

- SCHEMA payload 的编码/解析（Arrow IPC 序列化、`speedteam.*` 元数据写入、schema 帧组装）。
- `encode_frame_body` / `decode_frame_body` 与 dictionary / delta / rle / plain 的具体列级编码器。
- `/api/v2/datasets/{dataset}/stream`、`/frames` 的帧体写出与 HEARTBEAT/ERROR/END 写入器。
- decode-worker 的 `frameCodec.ts` / `recordBatch.ts`、`packages/table`、`apps/web`。
- 基准脚本（JSON 基线、CDP 采集）与 bench 报告落档；当前 `bench` 仅覆盖帧层。

## 待架构师确认的假设

1. **409 语义**：定稿只给「开流前 400/404/409/503」。当前把 409 定义为
   `STREAM_CONFLICT`（同一数据集已有活跃流，对应单连接原则）。若 409 实际表示其他冲突
   （如 schema/profile 冲突），只需改 `ErrorCode` 与映射，不影响其他层。
2. **Accept 不匹配**：v1.1 摘要未保留 406，当前按 `INVALID_REQUEST`(400) 处理。
3. **`/readyz`**：沿用 ADR 口径「至少一个数据集且全部 `row_count > 0`」。
4. **bench 骨架**：未引入 criterion，先用自计时二进制输出 JSON，待 M4 再替换并接入报告留档。

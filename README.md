# Speedteam 表格流式浏览工程

ADR-0001 v1.3.1（已冻结）的 Rust + pnpm 落地。当前完成 **M1：协议冻结与骨架**，
M2/M3 的流式服务与前端解码仍待实现。

## 目录

```
speedteam/
├── Cargo.toml                      # Rust workspace（protocol / dataset / server / bench）
├── rust-toolchain.toml             # 固定 1.100.1 + rustfmt + clippy
├── package.json / pnpm-workspace.yaml
├── crates/
│   ├── protocol/                   # 协议真源：帧、载荷、SCHEMA、codec、错误码、TS 生成
│   ├── dataset/                    # ParquetSource / DatasetRegistry / FramePlanner（M2 待改）
│   ├── server/                     # /healthz、/readyz 与开流前校验骨架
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

## M1 已实现

| 能力 | 位置 | 关键点 |
| --- | --- | --- |
| 帧头 / 帧边界 | `protocol::frame` | 36 B 小端；MAGIC 逐字节；`frame_type` 原始 u16（0 非法、>=6 保留可跳过）；粘包/半包/1 字节切片；8 MiB 上限 |
| 载荷前缀 / Zstd / CRC | `protocol::payload` | `[8B schema_hash][4B uncompressed_len]`；Zstd level 3；CRC32 覆盖前缀 + 压缩正文 |
| SCHEMA payload | `protocol::schema` | `[4B len][schema message][4B stats_len][stats]`；hash 只取 schema message 段 SHA-256 前 8 B（u64 LE）；stats 不入 hash；metadata 确定性排序 || DATA payload | `codec::profile` | `[DictionaryBatch...][RecordBatch]` 自包含；每帧新建 tracker；字典全量、id 顺序稳定 |
| codec | `codec::{plain,dictionary,delta}` | profile v2；r1/r2/r3/r4 规则；delta 32/64 位约束用 i128 严格小于；编码期越界直接报错，不静默降级 |
| ERROR / END / HEARTBEAT | `protocol::frame_body` | 统一 `encode_frame_body` / `decode_frame_body`；END reason 四值；HEARTBEAT 36 B 全零 |
| 错误码三通道 | `protocol::error` | 客户端本地 / ERROR 帧（仅三码）/ HTTP 400·404·409·503·500；TS 自动生成 |
| TS 类型 | `web/packages/protocol-ts` | FrameType/CodecId 数值联合 + 运行时常量；Error/End 由 ts-rs 生成；`wire/` 帧头与前缀；`view.ts` 逻辑类型、frameKey、schema-ready 列 |
| 常量一致性 | `tests/envelope_constants.rs` / `test/generated.constants.test.ts` | Rust 与 TS 双侧断言编号 |

> schema message 段 = 单条 Arrow IPC schema message（含 IPC continuation + metadata length），
> 不含 SCHEMA 载荷外层的 4 B `schema_msg_len`；客户端与服务端对同一段字节取 hash。

### 协议常量

- 信封版本 1，codec profile 版本 2，stats_version 1。
- 帧类型：`1 SCHEMA / 2 DATA / 3 HEARTBEAT / 4 ERROR / 5 END`。
- CodecId：`1 plain / 2 dictionary / 3 delta / 4 rle（保留禁用）`。
- 错误码：`PROTOCOL_VERSION_UNSUPPORTED`、`CODEC_PROFILE_UNSUPPORTED`、`SCHEMA_VERSION_UNSUPPORTED`、
  `SCHEMA_HASH_MISMATCH`、`FRAME_TOO_LARGE`、`CHECKSUM_MISMATCH`、`FRAME_ORDER_VIOLATION`、
  `DECOMPRESS_ERROR`、`PROTOCOL_ERROR`、`DATASET_READ_ERROR`、`SERVER_SHUTDOWN`、`INTERNAL_ERROR`、
  `INVALID_QUERY`、`DATASET_NOT_FOUND`、`DATASET_UNAVAILABLE`。
- 结束原因：`complete / row_limit / server_shutdown / error`。

## 测试

```bash
cargo test --workspace     # 114 项
pnpm -r --if-present test  # 3 项（生成常量）
```

覆盖重点：帧头布局与非法字段、粘包/半包/1 字节切片、前缀与压缩上限、CRC、SCHEMA 布局与
hash 快照、stats 快照、ERROR/END/HEARTBEAT 往返、plain/dictionary/delta 往返与边界
（i32 极差、2^53 上下界、全 null）、跨 row group 读取、健康检查、配置校验、Accept 协商。

`tests/golden_snapshot.rs` 中的 schema hash 快照与 arrow-rs 版本绑定，升级 arrow 需评审并更新。

## M1 边界与已知偏差

1. **DictionaryBatch id**：arrow-rs 60 起 `DictionaryBatch.id` 由 IPC writer 按「字典列出现顺序」
   分配，无法写入绝对列序号；本实现把同一序号写进 `Field.dict_id`，schema 声明与消息一致。
   若 ADR 的「dict_id = 列序号」被解释为绝对列号，需要架构师确认（当前两者在「全部列均为
   dictionary」时等价，混合表由 schema 顺序权威映射）。
2. **delta 规划输入**：`plan_profile` 仅基于样本（默认 2,000 行）；Parquet footer 列统计参与
   规划属数据层增强，尚未接入。编码期仍会按 §3.5.1 严格断言，越界报错而不是回落。
3. **bench**：仅覆盖帧头/前缀/CRC/整帧拼装；payload 与 codec 吞吐等 M4 基准留待补。
4. **dataset / server 的帧规划**仍是 M1 前的固定帧逻辑（首帧 1,000、会话固定），
   v1.3.1 的「按行数估算 + 环境变量覆盖」在 M2 实现；因此当前不声明满足 M2 验收。
5. 流式接口 `/api/v2/datasets/{dataset}/stream`、`/frames` 与前端 decode-worker（`frameCodec.ts` /
   `recordBatch.ts`）、`packages/table`、`apps/web` 均未实现（M2/M3）。

## 数据与部署

- 数据集为只读 Parquet，启动时扫描 `SPEEDTEAM_DATA_ROOT` 下 `*.parquet`。
- `/healthz` 只看进程存活；`/readyz` 要求至少一个数据集且全部 `row_count > 0`。
- Nginx 配置关闭 buffering/gzip、chunked 直通、300s 超时；systemd 以只读数据目录运行。

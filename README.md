# Speedteam 表格流式浏览工程

ADR-0001 v1.6 与 `SDK需求与接口契约_v1.0.md`（已冻结）的 Rust + pnpm 落地。当前完成 **M1（协议冻结）、M2 后端**
（`/stream`、`/frames`、帧写出器、会话级帧行数与优雅停机）与 **M3 前端**
（decode-worker、虚拟滚动表格、只读 codec 面板、`/frames` 跳转与降级）。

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
├── web/packages/decode-worker/     # CRC32 / Zstd / Arrow IPC / 字典与 delta 还原
├── web/packages/table/             # frameStore（±3 帧）、虚拟滚动、预取、DataTableGrid
├── web/apps/web/                   # Vue 3 + Vite：/stream 客户端、/frames 降级、只读 stats 面板
├── scripts/                        # gen-protocol.sh、netem.sh
├── deploy/                         # Nginx / systemd / 环境变量示例
└── .github/workflows/ci.yml        # fmt / clippy / test / 生成物零 diff / typecheck / TS test
```

## 契约冻结（v1.0 §7.4）

以下内容已随契约 v1.0 冻结，改动需版本升级 + 架构师评审，不得随功能迭代顺手修改：

- 36 B 帧头布局与 12 B 载荷前缀（8 B schema_hash + 4 B uncompressed_len）
- 帧类型 1–5、CRC32 覆盖范围（前缀 + 压缩正文）
- `from` / `offset` 语义、16 个 SDK 入口
- 错误码语义（三通道来源、ERROR 帧只承载三码）

实现与冻结项的逐条对应见 [sdk/ERROR-COVERAGE.md](sdk/ERROR-COVERAGE.md) 与
[sdk/BENCH-PROFILE-V3.md](sdk/BENCH-PROFILE-V3.md)。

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

pnpm --filter @speedteam/protocol-ts build   # 前端其它包按 dist 解析协议类型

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

前端（Vite 代理 `/api` 到后端，避免 CORS）：

```bash
# 开发
pnpm --filter @speedteam/web dev        # http://localhost:5173

# 构建 + 预览（生产静态产物）
pnpm --filter @speedteam/web build
pnpm --filter @speedteam/web preview    # http://localhost:18089
```

`web/apps/web/vite.config.ts` 中 `server.proxy` / `preview.proxy` 默认指向
`http://127.0.0.1:18088`；改后端端口时同步修改。

```bash
cargo build --release -p speedteam-server
sudo install -m 0644 deploy/systemd/speedteam-server.service /etc/systemd/system/
sudo install -m 0644 deploy/speedteam.env.example /etc/speedteam/server.env
sudo cp deploy/nginx/speedteam.conf /etc/nginx/conf.d/speedteam.conf
```

网络条件：`sudo scripts/netem.sh apply a eth0`（100 Mbps/30 ms）、
`sudo scripts/netem.sh apply b eth0`（10 Mbps/100 ms）、`sudo scripts/netem.sh clear eth0`。

## 用户注册与账号管理（speedteam-account，首期 P0）

独立 crate `crates/account` + 独立前端 `web/apps/account`，**不修改** `crates/sdk` / `protocol` / `dataset`
的公共 API 与 stream 契约。技术基线：Rust（axum + sqlx）+ PostgreSQL 16、Vue 3、单实例、无 Redis。

### 目录

```
crates/account/
├── migrations/                     # 0001 用户/令牌/会话/风控；0002 审计月分区；0003 锚点
├── src/
│   ├── lib.rs                      # AppState、Origin 校验、会话提取器、路由
│   ├── config.rs                   # 环境变量与生产 outbox 启动失败
│   ├── security.rs                 # Argon2id(32MiB,t=3,p=1)、32B 令牌、密码规则
│   ├── mail.rs                     # Mailer 抽象（outbox / SMTP / 白名单）
│   ├── audit.rs                    # 哈希链、Merkle 根、HMAC、verify
│   ├── export.rs                   # 同步临时文件 + 流式 CSV（≤5 万行 / 30s）
│   ├── seed.rs                     # 演示账号与 mock 用户
│   ├── routes/                     # auth / me / admin / dev
│   └── bin/audit_cli.rs            # `audit-cli verify|anchor`
└── tests/                          # 真实 Postgres 验收测试
web/apps/account/                   # 注册站点 + 管理后台（Vue 3 + Vite，哈希路由）
deploy/account/                     # PG16 compose、环境变量、受限数据库角色
scripts/account-{db-init,dev,test,seed}.sh
```

### 一键启动

```bash
./scripts/account-dev.sh
# 无 docker 时（本机已安装 PostgreSQL）：
USE_DOCKER=0 DATABASE_URL=postgres://speedteam:speedteam@127.0.0.1:5432/speedteam ./scripts/account-dev.sh
```

会依次：起 PG16（或复用本机库）→ 建开发/测试库 → 迁移 → 种子 → 后端 `127.0.0.1:18090`
→ 前端 `http://localhost:5174/`。仅迁移+种子：`./scripts/account-seed.sh`。

演示账号（密码区分大小写）：

| 账号 | 密码 | 角色 / 状态 |
| --- | --- | --- |
| `admin@speedteam.dev` | `Admin@2024` | 管理员 / 正常 |
| `ops@speedteam.dev` | `Ops@2024` | 运营（只读）/ 正常 |
| `demo@speedteam.dev` | `Speed@2024` | 普通用户 / 正常 |
| `pending@speedteam.dev` | `Speed@2024` | 普通用户 / 待激活 |
| `disabled@speedteam.dev` | `Speed@2024` | 普通用户 / 已停用 |

未配置 SMTP 时使用 outbox：邮件写入 `var/mail-outbox/*.eml`，注册/忘记密码页的「开发模式」面板
（`GET /api/_dev/outbox`，仅非生产 + outbox 模式）可直接打开激活/重置链接。

### 测试

```bash
./scripts/account-test.sh                # 有 docker：PG16 @55432
USE_DOCKER=0 ./scripts/account-test.sh   # 复用本机 PostgreSQL @5432
# 等价于：
TEST_DATABASE_URL=postgres://speedteam:speedteam@127.0.0.1:55432/speedteam_test \
  cargo test -p speedteam-account -- --test-threads=1
pnpm --filter @speedteam/account-web typecheck
pnpm --filter @speedteam/account-web build
```

测试覆盖：outbox 取信激活、锁定后正确密码仍被拒（含不存在邮箱同文案）、重置后旧会话失效、
运营写操作 403、最后管理员保护、会话上限/空闲、Origin、Argon2 参数、审计哈希链与
`audit-cli verify`、导出 BOM/50k 上限、忘记密码双维度限流。

### 审计校验 CLI

```bash
DATABASE_URL=postgres://speedteam:speedteam@127.0.0.1:55432/speedteam \
AUDIT_HMAC_KEY=dev-only-audit-hmac-key-change-me \
cargo run -p speedteam-account --bin audit-cli -- verify

# 生成某个 UTC 日期的 Merkle 根 + HMAC 锚点（默认昨天）
cargo run -p speedteam-account --bin audit-cli -- anchor --date 2026-12-26
```

审计表按 `occurred_at` 月分区，应用账号对 `audit_log` 仅 `INSERT/SELECT`（见
`deploy/account/00-roles.sql`）；`audit_chain_head` 负责 `FOR UPDATE` 分配 seq。

### 关键环境变量

| 变量 | 默认 / 说明 |
| --- | --- |
| `DATABASE_URL` | 必填 |
| `ACCOUNT_BIND` | `127.0.0.1:18090` |
| `PUBLIC_BASE_URL` | `http://localhost:5174`，邮件链接前缀 |
| `APP_ORIGINS` | 写操作 Origin 白名单，逗号分隔 |
| `AUDIT_HMAC_KEY` | 生产必填；开发缺省时使用内置开发键并告警 |
| `MAIL_MODE` | `outbox`（非生产默认）/ `whitelist` / `smtp`；生产 outbox 启动失败 |
| `MAIL_OUTBOX_DIR` / `EXPORT_DIR` | `var/mail-outbox` / `var/exports` |
| `APP_ENV=production` | 必须 `MAIL_MODE=smtp` 且配置 SMTP |

## 已实现（M1 + M2 + M3）


| 能力 | 位置 | 关键点 |
| --- | --- | --- |
| 帧头 / 帧边界 | `protocol::frame` | 36 B 小端；MAGIC 逐字节；`frame_type` 原始 u16（0 非法、>=6 保留可跳过）；粘包/半包/1 字节切片；8 MiB 上限 |
| 载荷前缀 / Zstd / CRC | `protocol::payload` | `[8B schema_hash][4B uncompressed_len]`；profile v3 分级：`/stream` 前 3 帧 L6、其后 L19，`/frames` 固定 L6（级别可被 §8.2 环境变量覆盖，默认已回退 L6）；CRC32 覆盖前缀 + 压缩正文 |
| SCHEMA payload | `protocol::schema` | `[4B len][schema message][4B stats_len][stats]`；hash 只取 schema message 段 SHA-256 前 8 B（u64 LE）；stats 不入 hash；metadata 确定性排序 |
| DATA payload | `codec::profile` | `[DictionaryBatch...][RecordBatch]` 自包含；每帧新建 tracker；字典全量、id 顺序稳定 |
| codec | `codec::{plain,dictionary,delta}` | profile v3；r1/r2/r3/r4 规则；字典键宽按样本基数选 Int8/Int16/Int32（原生 Arrow，每帧自包含）；delta 32/64 位约束用 i128 严格小于；编码期越界报错 |
| ERROR / END / HEARTBEAT | `protocol::frame_body` | 统一 `encode_frame_body` / `decode_frame_body`；END reason 四值；HEARTBEAT 36 B 全零 |
| 错误码三通道 | `protocol::error` | 客户端本地 / ERROR 帧（仅三码）/ HTTP 400·404·409·503·500 |
| TS 类型 | `web/packages/protocol-ts` | FrameType/CodecId 数值联合 + 运行时常量；Error/End 由 ts-rs 生成；`wire/` 与 `view.ts` |
| `/stream` | `server::routes::stream` + `server::stream` | chunked；首帧 1,000；会话级固定帧行数；`frame_index` 连续、`row_offset` 首尾相接；容量 2 通道背压；编码在阻塞池（`SPEEDTEAM_BLOCKING_THREADS`，默认 2）；并发上限 `SPEEDTEAM_MAX_CONCURRENT_STREAMS`（默认 8，排队超 5 s 回 503） |
| `/frames` | `server::routes::frames` | SCHEMA 可选 + 单 DATA + END；hash 命中省 SCHEMA；越界/空集只发 END |
| 响应头 | `server::routes::error` | `X-Speedteam-{Schema-Hash,Schema-Version,Codec-Profile,Rows-Total,Row-Offset}`、`X-Accel-Buffering: no`、`Cache-Control: no-store` |
| 会话规划 | `dataset::planner` | 请求值 > `SPEEDTEAM_FRAME_ROWS` > 按**物理**列宽估算：默认 4,000 起算，估算 > 1 MB 才按 4,000→2,000→1,000→500 下调，夹在 [500, 4,000]；首帧固定 1,000；`/frames` 默认 2,000 |
| 心跳 / 停机 | `server::stream::heartbeat` + `main` | 10 s 无 DATA 发 HEARTBEAT（best-effort）；SIGTERM 置 watch 信号，活跃流 END(`server_shutdown`) |
| 流内错误 | `server::stream` | 读失败 → `DATASET_READ_ERROR`；编码断言失败 → `INTERNAL_ERROR`；ERROR 后关闭，不发 END |
| decode-worker | `web/packages/decode-worker` | 主线程只解 36 B 头 + 12 B 前缀；Worker 内 CRC32 → fzstd → Arrow IPC；字典立即物化为 `utf8`；delta 前缀和还原为 `Float64Array`；`schema-ready` 携带 codec/rule/stats |
| 帧缓存 | `web/packages/table/src/frameStore.ts` | `frameKey = hash:rowOffset:rowCount`；`frameAtRow` 强制 hash 前缀过滤；窗口 ±3 帧、最多 7 帧；`retainedBytes` 可观测 |
| 虚拟滚动 | `web/packages/table` | `DataTableGrid.vue` + `virtualScroll.ts`；只渲染窗口行；行号/列类型表头；`rowProvider` 由父级按帧取值 |
| 流客户端 | `web/apps/web/src/api` | 单请求 chunked；增量解帧与 MAGIC 重对齐；单响应内 `frameIndex` 连续；首帧 5 s 超时；断流保留 schema 重开一次；`/frames` 跳转与降级 |
| 只读面板 | `web/apps/web/src/components/TableViewSettings.vue` | codec/rule/ndv/monotonic/run/sample_rows 全部来自 SCHEMA stats；`stats_len=0` 显示「未采样」；展示 schema_hash 前 8 位与会话帧行数 |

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
pnpm -r --if-present test  # 34 项（协议常量 3 + decode-worker 14 + table 13 + 流解析 4）
```

M2 端到端覆盖：整段流的 SCHEMA/DATA/END 顺序、`frameIndex` 连续、`rowOffset` 首尾相接、
首帧 1,000、请求帧行数会话内固定、默认 `/frames` 2,000、hash 命中省略 SCHEMA、越界偏移只发 END、
空数据集、400/404/409/503、编码失败 ERROR 帧、SIGTERM 时 END(`server_shutdown`)。

M3 覆盖：CRC32 标准向量与分段一致、12 B 前缀布局、delta 32/64 位还原（null 与 2^53 边界）、
SCHEMA + stats 解析（`stats_len=0` 与 codec/rule 映射）、真实 5,000 行 golden 帧流端到端解码
（SCHEMA → 2 DATA → END、delta/plain/dictionary 三列取值）、CRC/前缀 hash/保留帧三类错误、
帧缓存 hash 前缀过滤与 ±3 帧淘汰、虚拟窗口裁剪、单元格格式化、1 字节切片与 MAGIC 重对齐、
单响应 `frameIndex` 连续性。

## 边界与已知偏差

1. **DictionaryBatch id**：arrow-rs 60 起由 IPC writer 按「字典列出现顺序」分配，无法写绝对列序号；
   本实现把同一序号写进 `Field.dict_id`，schema 声明与消息一致。
2. **delta 规划输入**：`plan_profile` 仅基于样本（默认 2,000 行），Parquet footer 列统计未接入；
   编码期仍按 §3.5.1 严格断言。
3. **写超时**：`SPEEDTEAM_STREAM_WRITE_TIMEOUT` 已解析，但 chunked body 的 socket 写阻塞未做
   300 s 主动超时（依赖客户端断开与 hyper 背压）；慢消费者指标留待 M4。
4. **MAX_PAYLOAD_BYTES**：协议固定 8 MiB，`SPEEDTEAM_MAX_PAYLOAD_BYTES` 尚未做成运行时配置。
5. **Zstd 分级默认关闭**：生产默认 L6（体积 60.60%，门槛 65%，已冻结）；L19 分级保留为
   「带宽受限模式」（`SPEEDTEAM_ZSTD_STEADY_LEVEL=19`，体积 53.32%，编码 P95 112~116 ms）。
   50% 目标转 v4 备选，触发条件见 `sdk/BENCH-PROFILE-V3.md` §七。
6. **前端范围**：`/api/v1` JSON 最终兜底未接线（M5）；页面固定数据集 `sales`，无数据集切换 UI；
   数字字典列展开为 `Float64Array`，`LargeUtf8`/`Binary`/`Decimal`/`Float16` 只保留 `raw` 缓冲渲染；
   未做 WASM 解码对照（M4）。
7. **codec 范围**：M2 最低要求仅 plain，本实现按 profile v3 输出 dictionary/delta；
   前端三条 codec 解码路径均已覆盖（字典键宽 Int8/Int16/Int32 均可物化），`rle` 仍为保留值。
8. **bench**：仅覆盖帧头/前缀/CRC/整帧拼装；payload 与 codec 吞吐属 M4。

## 数据与部署

- 数据集为只读 Parquet，启动时扫描 `SPEEDTEAM_DATA_ROOT` 下 `*.parquet`。
- `/healthz` 只看进程存活；`/readyz` 要求至少一个数据集且全部 `row_count > 0`。
- 前端产物在 `web/apps/web/dist`，由静态服务器托管并把 `/api` 反向代理到后端；
  生产环境用 Nginx 同时托管静态文件与 `/api/v2/datasets/`（配置见 `deploy/nginx/speedteam.conf`）。
- Nginx 配置关闭 buffering/gzip、chunked 直通、300s 超时；systemd 以只读数据目录运行。

## 首期 SDK（协议与数据层）

- Rust crate：`crates/sdk`（包名 `speed-stream`）— schema/帧/codec/流写入端/`/frames` 分页。
- TS 包：`web/packages/stream-client`（`@speedteam/stream-client`）— chunked 流客户端、
  Worker 解码、首帧超时降级、帧级重试预算。
- 包结构、稳定级别、测试与 E2E 运行方式见 `sdk/README.md`；
  规格与 ADR 的差异清单见 `sdk/CONFLICTS.md`。
- 不含 UI：`web/packages/table` 与 `apps/web` 的 `.vue` 不进入 SDK。

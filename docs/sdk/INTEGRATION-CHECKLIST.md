# 集成清单（外部接入逐项自查）

> **接口冻结 v1.0.1 · 未发布（源码接入）**
> 代码基线 `main` @ `852508e`。本文是上线前的勾选清单：每条都写清「必须做到什么 / 做不到会怎样 / 当前限制」。界面实现与业务文案不在此清单内。

## 1. 依赖引入方式（当前未发布）

### 1.1 Rust：`speed-stream`

```toml
# 写法 A：按 commit 引用（推荐，可复现；不要用分支名）
[dependencies]
speed-stream = { git = "https://github.com/kxf3199/speed-server", rev = "852508ea5a85d77e2bd48c8338edbc6e401fe1de" }

# 写法 B：本地路径（改 SDK 源码调试时用）
# speed-stream = { path = "../speed-server/crates/sdk" }
```

| 项 | 说明 |
| --- | --- |
| 可复现性 | `rev` 固定 commit；用分支名会导致构建漂移 |
| 传递依赖 | `speed-stream` 内部依赖 `speedteam-protocol`（同仓 `path`），git 引用会一起拉取；无需手工声明 |
| 限制 | 未发 crates.io，`cargo add speed-stream` 无效；`cargo vendor` / 私有 registry 均可，但需固定 commit |
| 版本上限 | Rust `1.81+`；`arrow = 60`（ADR 要求 ≥ 60.0.0） |
| 请不要 | 复制 `crates/sdk/src` 到业务仓库（`schema_hash` 依赖 metadata 排序行为，容易静默偏移） |

### 1.2 TS：`@speedteam/stream-client`

```jsonc
// 写法 A（推荐）：与 SDK 同仓的 pnpm workspace 内引用
"dependencies": {
  "@speedteam/stream-client": "workspace:*",
  "@speedteam/decode-worker": "workspace:*"
}
```

```jsonc
// 写法 B：本地目录（pnpm 的 link:；npm 用 file: 亦可但更脆弱）
"dependencies": {
  "@speedteam/stream-client": "link:../../speed-server/web/packages/stream-client",
  "@speedteam/decode-worker": "link:../../speed-server/web/packages/decode-worker",
  "@speedteam/protocol-ts": "link:../../speed-server/web/packages/protocol-ts",
  "apache-arrow": "21.2.0",
  "fzstd": "0.1.1"
}
```

| 项 | 说明 |
| --- | --- |
| 为什么不能远程引用 | 未发 npm；包内依赖是 `workspace:*`，`npm i git+https://…` 无法解析这些 specifier |
| `link:` / `file:` 的限制 | 必须**同时**链接三个包（`stream-client` 依赖 `protocol-ts` 与 `decode-worker`），并自行安装 `apache-arrow@21.2.0`、`fzstd@0.1.1`；`protocol-ts` 需要先 `build`（产出 `dist`） |
| 构建顺序 | `protocol-ts`（tsc 产出 dist）→ 业务应用（Vite/Rollup 打包，含 Worker chunk） |
| Worker | 必须产出独立 chunk；示例见 [QUICKSTART](QUICKSTART.md) §7 |
| 限制 | 未发 npm，不能 `npm i @speedteam/stream-client`；发版路径见 [VERSIONING](VERSIONING.md) §7 |

### 1.3 依赖勾选

- [ ] Rust 侧用 `rev = <commit>`，并把 commit 写进部署记录
- [ ] TS 侧三个包都解析成功（`pnpm why @speedteam/protocol-ts` 有输出）
- [ ] `apache-arrow` 无第二份副本（`pnpm why apache-arrow` 只有一条链）
- [ ] `protocol-ts` 已 `build`（存在 `dist/index.js`）

## 2. 服务端必须实现的端点与行为

### 2.1 `GET /api/v2/datasets/{dataset}/stream`

| 项 | 必须 |
| --- | --- |
| 查询参数 | `from`（缺省 0，非负整数）、`frame_rows`（可选，`[500, 4000]`）、`max_schema_version`（可选，用于开流前 409 协商） |
| 响应状态 | `200` 才开始写帧；参数非法 `400`、数据集不存在 `404`、版本不支持 `409`、过载 `503` |
| `Content-Type` | `application/vnd.speedteam.arrow-stream;v=1`（客户端以它为判定，缺了就是 `SCS-NET-003`） |
| 响应头 | `x-speedteam-schema-hash`（16 位 hex）、`x-speedteam-schema-version`、`x-speedteam-codec-profile: v3`、`x-speedteam-rows-total`、`cache-control: no-store`、`x-accel-buffering: no` |
| 帧顺序 | `SCHEMA`（可选，hash 命中可省）→ `DATA` × N（`frame_index` 从 0 连续、`row_offset` 绝对行号）→ `END` |
| 心跳 | 空闲 10 s 发 `HEARTBEAT`；网关空闲超时要 > 心跳周期 |
| 收尾 | 正常结束 `END(complete)`；优雅停机 `END(server_shutdown)`；读数据失败 `ERROR(DATASET_READ_ERROR)` |
| 背压 | 有界队列（规格 4、实现 2）+ 写阻塞；不要无限缓冲整表 |

### 2.2 `GET /api/v2/datasets/{dataset}/frames`

| 项 | 必须 |
| --- | --- |
| 查询参数 | `offset`（缺省 0）、`frame_rows`（缺省 **2000**，`[500, 4000]`，越界 `400`） |
| 请求头 | `X-Speedteam-Schema-Hash`（可选）：命中则**省略** SCHEMA 帧 |
| 响应构成 | `SCHEMA`（可选）+ **1 个** `DATA` + `END`；越界/空数据 = `SCHEMA`（可选）+ `END(complete)`，**没有** DATA |
| `frame_index` | 每次响应从 **0** 开始 |
| 响应头 | 同上，另加 `x-speedteam-row-offset` |
| 幂等 | 无状态，可被并发拉取；客户端并发上限 3 |

### 2.3 两个端点共同的硬约束

- [ ] 36 B 帧头、magic `STRM`、多字节整数小端
- [ ] 12 B 载荷前缀（8 B `schema_hash` + 4 B `uncompressed_len`），`payload_len` 含前缀
- [ ] CRC32 覆盖「12 B 前缀 + zstd body」
- [ ] 帧类型 `1=SCHEMA 2=DATA 3=HEARTBEAT 4=ERROR 5=END`
- [ ] `schema_version = 1`，`codec_profile = 3`，codec 只出现 `plain/dictionary/delta`
- [ ] 流内 `ERROR` 帧只下发 `DATASET_READ_ERROR / SERVER_SHUTDOWN / INTERNAL_ERROR` 三个码
- [ ] `schema_hash` 与 SCHEMA 帧内容一致（否则客户端 `SCS-SCHEMA-001`）
- [ ] 网关关闭 buffering、`Content-Encoding` 不要二次压缩

最小可跑实现：`examples/sdk-minimal/server/src/main.rs`（约 430 行，含上述全部头与错误分支）。

## 3. 客户端配置（只有这几项可配）

```ts
// 未发布（源码接入）
const client = createStreamClient({
  baseUrl: '',                       // 同源；分域部署填绝对地址并处理 CORS
  firstFrameTimeoutMs: 5_000,        // 超时切分页，不占预算
  fallback: 'auto',                  // 'auto' | 'paged' | 'json' | 'none'
  retry: { perFrame: 1, total: 3 },  // 已定稿，不建议改
  decoder: { worker: true, workerUrl }, // workerUrl：自托管 chunk
  frameBudgetBytes: 128 * 1024 * 1024,  // 帧窗口内存预算
  onDegrade: (signal) => {},         // 预算耗尽信号
  onDecodeDegraded: (info) => {},    // Worker → 主线程降级信号
});
```

| 项 | 口径 | 能不能改 |
| --- | --- | --- |
| `workerUrl` | Worker 独立 chunk 的 URL；缺省用 `new URL('./decoder.worker.ts', import.meta.url)` | 可以（推荐显式给） |
| `/frames` 并发 | **≤ 3**，SDK 模块级限流 | **不可以**，不对外暴露 |
| 预取 | 常速 2 帧、快速滚动（>3 屏/s）3 帧 | **不可以**，SDK 内部常量 |
| 内存窗口 | 当前帧 ±3（最多 7 帧），帧交出后窗口外立即释放 | 半径不可配；只有 `frameBudgetBytes`（总字节预算）可配 |
| 重试预算 | 每帧 1 次、整表 3 次 | 技术上可改，**不建议**（改了就与文档/验收口径不一致） |
| 首帧超时 | 5 s | 可以，但低于 1 s 易误降级 |
| 帧行数（会话内分页） | 固定 2,000 | **不可以**（会话未暴露 `frame_rows`）；单独用 `fetchFramesPage` 可传 |

> 预取与窗口是 SDK 内部默认行为，接入方**零配置**；业务只需要管「DOM 保留多少行」。

- [ ] `workerUrl` 已显式指定或确认打包器能解析默认路径
- [ ] `onDegrade` 与 `onDecodeDegraded` 都接了埋点（不允许静默降级）
- [ ] 没有自行实现预取 / 帧缓存 / 分页并发

## 4. 错误码处理与重试预算

| 要做的事 | 具体动作 |
| --- | --- |
| 展示文案 | 取 `ERROR_CATALOG[code].userMessage`，不要自造 |
| 是否需要重试 | 取 `ERROR_CATALOG[code].retryable`（仅 6 个码为 `true`） |
| 重试入口 | `session.retry({ fromRow?, mode? })`；不要自己重开 `/stream` |
| 硬失败 | `SCS-SCHEMA-003` / `004`、`SCS-DECODE-005`、`SCS-NET-006`：不重试 |
| 预算耗尽 | `onDegrade` 里决定：提示用户 / 自己拉旧 JSON 通路（SDK 不请求 `/api/v1`） |
| 可观测 | `SCS-SRV-*` 上报 `wireCode` + 服务端 message；`SCS-SCHEMA-004` 上报 `codecId` / `codecProfileVersion`；`SCS-DECODE-005` 上报两个字节数 |

- [ ] 埋点里有 `code / layer / frameIndex / rowOffset / httpStatus`
- [ ] 值班手册能按 [ERROR-CODES](ERROR-CODES.md) 的处置列在 5 分钟内给出动作
- [ ] 没有把 `SCS-NET-006`（abort）当故障统计
- [ ] 没有依赖 `SCS-FALLBACK-005`（该码不存在）

## 5. 体积与性能门槛的适用范围

| 门槛 | 适用对象 | 条件 | 不适用于 |
| --- | --- | --- | --- |
| 体积 ≤ 基线 gzip JSON 的 **65%** | 5 M 行 × 30 列数据集、41,000 行窗口、全 L6 | 同数据集 / 同窗口 / 5 轮中位 + P95 | 换数据集、换窗口、L19 档、单帧抽样 |
| 首屏 P50/P95 ≤ **600/1,000 ms** | A 档 100 Mbps / 30 ms | 冷启动、requestStart → 首帧渲染完成 | B 档、移动网络、CDN 冷缓存 |
| 滚动 FPS ≥ **55**、补帧间隔 P95 ≤ **400 ms** | 60 s 连续滚动、Chrome 131 / 8 vCPU | 真机 netem、144 Hz | 无 GPU 软渲染环境、`worker: false` |
| 单帧编码 P95 ≤ 7.61 ms（留档值） | 服务端 release、全 L6、并发 8、阻塞池 2 | 同硬件 | debug 构建、L19 档 |

留档证据：`sdk/BENCH-PROFILE-V3.md`（2026-12-20）。**环境偏差**（Chrome 157 / 无 GPU / 5 vCPU / CDP 模拟网络 / 60 Hz）已在 [BENCHMARKS](BENCHMARKS.md) §8 列出；对外发布前必须按契约 §8 基线复测。

- [ ] 你的验收环境与上表条件一致，或已写明偏差
- [ ] 没有把留档数据当成本环境的承诺值
- [ ] `worker: false` 的调试构建没有进生产（否则 FPS 不达标）

## 6. 上线前总勾选

**依赖**
- [ ] Rust `rev` 固定 commit，TS 三包解析成功
- [ ] `protocol-ts` 已构建，Worker chunk 有产出

**服务端**
- [ ] `/stream`、`/frames` 均 200 且 `Content-Type` 带 `;v=1`
- [ ] 36 B 帧头 / 12 B 前缀 / CRC 范围 / 帧类型 1–5 全部对齐
- [ ] `frame_index` 从 0 连续；`/frames` 以 END 收尾
- [ ] `frame_rows` 越界返回 400；未知 dataset 返回 404
- [ ] 心跳 10 s + 网关 buffering 关闭

**客户端**
- [ ] `workerUrl` 生效（Network 里 worker chunk 200）
- [ ] 首屏由 `ColumnView` 渲染，无 Arrow 对象泄漏到业务
- [ ] `onDegrade` / `onDecodeDegraded` 已埋点
- [ ] `abort` / `close` 在路由切换时调用

**验收**
- [ ] 五项指标按 [BENCHMARKS](BENCHMARKS.md) 口径测过，并记录环境
- [ ] 回滚到 JSON 分页演练一次（≤5 分钟）
- [ ] 值班同学按 [ERROR-CODES](ERROR-CODES.md) 抽 5 个码演练处置

**已知限制（确认接受）**
- [ ] 包未发布，依赖走 git commit / 本地路径
- [ ] JSON 兜底未实现，预算耗尽后由业务自己决定数据来源
- [ ] 服务端队列实现 2（规格 4）
- [ ] `StreamWriter` 前 3 帧 L6、之后 L19，与留档的全 L6 口径不完全一致

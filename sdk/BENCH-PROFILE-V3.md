# profile v3 正式留档（L6 默认，阈值 65%，ADR v1.6）

- 日期：2026-12-20
- 口径：**ADR-0001 v1.6** §3.5.3 / §3.7 / §7.5 / §8.2；**体积门槛 65%**（50% 转 v4 备选）
- 契约：`SDK需求与接口契约_v1.0.md`（已冻结，§7.5 正式留档引用本文件，§7.6 环境偏差见 §八）
- 默认配置：全 **L6**（`SPEEDTEAM_ZSTD_STEADY_LEVEL=6`，分级默认关闭）、**并发 8**（`SPEEDTEAM_MAX_CONCURRENT_STREAMS=8`）、
  **阻塞池 2**（`SPEEDTEAM_BLOCKING_THREADS=2`）
- 原始数据：[bench-stream-v3-l6-final.json](bench-stream-v3-l6-final.json)（正式留档）、
  [bench-net-v3.json](bench-net-v3.json)（首屏/FPS）、[opt-report-v3.json](opt-report-v3.json)（编码耗时）、
  分级对照 [bench-stream-v3.json](bench-stream-v3.json) 与 [bench-stream-v3-fallback-l6.json](bench-stream-v3-fallback-l6.json)
- 复现：`scripts/bench-stream-volume.mjs`、`scripts/bench-5m-net.mjs`、`crates/bench/src/bin/opt_report.rs`

## 一、结论：按 65% 门槛通过（非基线下实测，有保留）

| 指标 | 门槛 | 实测（5 轮） | 判定 |
| --- | --- | --- | --- |
| 体积（41,000 行窗口） | ≤65% | 1,920,492 B = **60.60%**（P95 同值） | **通过** |
| 首屏 P50 / P95 | ≤600 / ≤1,000 ms | **361 / 384 ms** | 通过 |
| 滚动 FPS | ≥55 | **57.83 ~ 59.84**（P50 59.84） | 通过 |
| longtask | 记录项 | **0 个 / 0 ms**（5 轮） | — |
| 补帧间隔 P95 | ≤400 ms | **38.53 ms**（5 轮最大） | 通过 |
| 单帧编码 P95（L6） | 记录项 | **7.61 ms**（P50 7.45） | — |

历史（仅记录，不作结论、不与上表并列）：前次留档 `eedc963` 为 360/379 ms、59.84、41.02 ms，
因 reactor 线程配置调整为固定 2 线程后重跑，指标未实质变化。
FPS 低点 57.83 如实保留；若 §8 真机复测更差，排查顺序是先查滚动帧预算，**不回退 L3**。

50% 目标本期不追：分级（前 3 帧 L6 + L19）实测 53.32%，纯 L19 也只有 51.09%，
缺口在浮点列编码，转 v4 备选（见 §七）。

**保留意见（§7.6 环境偏差）**：以上数值来自本机小规格环境（Chrome 157、无 GPU、5 vCPU、
CDP 模拟限速而非真 netem、60 Hz 封顶），**不等于 §8 验收基线的结果**；
对外发布前必须在 8 vCPU / 16 GB + Chrome 131 + 真 GPU 的 §8 环境重跑本文件 §九 的三条命令。
「通过」仅指在本机口径下达到 65% 门槛，不代表全环境无保留达标。

## 二、正式留档数据（L6 默认，5 轮）

### 体积

| 轮次 | 1 | 2 | 3 | 4 | 5 | 中位 / P95 |
| --- | --- | --- | --- | --- | --- | --- |
| 字节 | 1,920,492 | 1,920,492 | 1,920,492 | 1,920,492 | 1,920,492 | 1,920,492 / 1,920,492 |
| 占 gzip | 60.60% | 60.60% | 60.60% | 60.60% | 60.60% | **60.60%** |

- 窗口：41,000 行 = 首帧 1,000 + 10×4,000；11 个 DATA 帧 + END + SCHEMA（累计传输字节含 36 B 帧头 + 12 B 前缀 + Zstd 体）。
- gzip 基线：同 41,000 行 JSON 22,509,439 B → `gzip -9` **3,169,172 B**；每行压缩 46.84 B。
- 5 轮完全一致（确定性编码），P95 无统计含义，按要求给出。
- 本轮为 **reactor 固定 2 线程** 后重跑（与交付二进制一致）；体积与上轮完全相同，首屏/FPS 在噪声区间内。

### 首屏（A 档 100 Mbps / 30 ms）

| 轮次 | 1 | 2 | 3 | 4 | 5 | P50 | P95 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 首屏 ms | 361 | 351 | 384 | 353 | 368 | **361** | **384** |

### 滚动 FPS / 帧预算（20 屏，60 Hz、无 GPU）

| 轮次 | 1 | 2 | 3 | 4 | 5 |
| --- | --- | --- | --- | --- | --- |
| 平均 FPS | 57.83 | 59.84 | 59.84 | 59.84 | 59.84 |
| rAF p95 | 16.8 | 16.8 | 16.8 | 16.8 | 16.8 |
| rAF max | 33.5 | 16.8 | 16.8 | 16.8 | 16.8 |
| longtask | 0 | 0 | 0 | 0 | 0 |

第 1 轮出现 1 次 33.5 ms（= 2 个 vsync 周期，掉一帧）并拉低该轮均值到 57.83；其余 4 轮 59.84。
无 >50 ms、无 longtask；fps 下限 57.83 仍高于 55 门槛。

### 补帧间隔 P95（`/stream` 稳态 DATA 帧到达间隔）

| 轮次 | 1 | 2 | 3 | 4 | 5 | 最大 |
| --- | --- | --- | --- | --- | --- | --- |
| P95 ms | 33.52 | 33.63 | 37.13 | 38.53 | 34.81 | **38.53** |

### 单帧编码耗时（4,000 行 × 30 列，5 vCPU，离线同链路）

| 级别 | P50 | P95 | 字节（4 万行 10 帧） | 用途 |
| --- | --- | --- | --- | --- |
| L3 | 4.02 ms | 4.20 ms | 1,954,709 | v2 口径对照 |
| **L6（默认）** | **7.48 ms** | **7.61 ms** | 1,863,297 | 生产默认 |
| L9 | 10.36 ms | 17.11 ms | 1,834,176 | — |
| L19 | 96.84 ms | 111.56 ms | 1,579,687 | 带宽受限模式 |

同机多轮测得 L6 P95 7.47~12.53 ms、L19 P95 110.73~115.94 ms（负载抖动）；本表为 v1.6 留档轮。

> **附注：三档体积（仅对照，不作默认）**
>
> | 档位 | 配置 | 字节（41,000 行） | 占 gzip | 补帧间隔 P95 | 原始数据 |
> | --- | --- | --- | --- | --- | --- |
> | **l6（默认，主表口径）** | bootstrap=6、steady=6 | 1,920,492 | **60.60%** | 38.53 ms | `bench-stream-v3-l6-final.json` |
> | l6+l19（带宽受限模式） | bootstrap=6、steady=19 | 1,689,804 | 53.32% | 130.3 ms | `bench-stream-v3.json` |
> | l19（纯，带宽受限模式） | bootstrap=19、steady=19 | 1,619,256 | 51.09% | 133.3 ms | `bench-stream-v3-l19.json` |
>
> 三档各 5 轮、字节 5 轮完全相同，gzip 基线同为 3,169,172 B。后两档为带宽受限模式：
> **均未达到原 50% 目标、不作默认**；l19 纯档连前 3 帧也走 L19，首屏会受影响，仅作体积上限参考。

## 三、口径与环境

| 项 | 值 |
| --- | --- |
| 体积 | 压缩帧累计（36 B 头 + 12 B 前缀 + Zstd 体，SCHEMA/DATA/END 全算）；41,000 行、30 列；对比同数据 JSON `gzip -9` |
| 首屏 | 请求发出 → 首个可渲染单元格；CDP `Network.emulateNetworkConditions` 100 Mbps / 30 ms |
| FPS | 20 屏（14,000 px）线性滚动 2 s；rAF 间隔 p50/p95/p99/max、平均 FPS、longtask |
| 浏览器 | Chrome 157.0.8103.38（系统 `/opt/google/chrome`） |
| GPU | 无，SwiftShader（Vulkan 1.3 Subzero） |
| 刷新率 | 60 Hz（rAF 中位 16.7 ms） |
| CPU / 内存 | 5 vCPU（Xeon 8582C）/ 9.8 GiB |
| 服务 | `target/release/speedteam-server`，`SPEEDTEAM_DATA_ROOT=fixtures`，v1.6 默认配置（steady=L6、并发 8、阻塞池 2） |
| 前端 | `@speedteam/web` + `vite preview`（18089，`/api` → 18088） |
| 数据 | `sales` = 5,000,000 行 × 30 列 |

非 §8 验收环境（Chrome 131、8 vCPU/16 GB、真 GPU、144 Hz），本留档为本机实测，未冒充基线。

## 四、v3 实现范围（已冻结）

| 项 | 实现 |
| --- | --- |
| 帧行数 | `/stream` 会话默认 4,000（起算值兼上限）；按物理列宽估算，> 1 MB 才 4,000→2,000→1,000→500 下调；硬界 [500, 4,000]；**首帧固定 1,000** |
| `/frames` | 请求默认 2,000，Zstd 固定 L6 |
| Zstd | `/stream` 前 3 帧 L6、第 4 帧起 `STEADY_LEVEL`；**默认 6，分级关闭**；`SPEEDTEAM_ZSTD_{BOOTSTRAP,STEADY}_LEVEL` 覆盖 |
| 字典键宽 | 样本基数 ≤127 → Int8、≤32,767 → Int16、其余 Int32；原生 Arrow `Dictionary<K,T>`，每帧自包含（`isDelta=false`）；声明宽度与帧承载同源，超基数报 INTERNAL_ERROR |
| async reactor | **固定 2 线程**（`worker_threads(2)`）；压缩一律在 `spawn_blocking` 执行，不在 reactor 内同步跑 |
| 阻塞池 | 编码在 `spawn_blocking`；`max_blocking_threads = SPEEDTEAM_BLOCKING_THREADS`（**默认 2**） |
| 并发上限 | `SPEEDTEAM_MAX_CONCURRENT_STREAMS`（**默认 8**），许可随响应体释放，排队超 5 s 回 503 |
| 带宽模式联动 | `STEADY_LEVEL=19` 时自动改为阻塞池 4、并发 4；显式配置冲突时启动告警并覆盖（单测覆盖） |
| 版本 | `CODEC_PROFILE_VERSION=3`、`x-speedteam-codec-profile: v3`、golden 与 worker fixture 重生成 |
| 未做 | 跨帧字典复用、Int32 收窄、文本前缀 delta（v4 备选，无配置项/开关/代码） |

## 五、与 v2 的对比（同 4 万行 10 帧，离线同链路）

| 配置 | 字节 | 占 40k gzip | 说明 |
| --- | --- | --- | --- |
| v2（L3 + Int32 键 + 2000 行档） | 2,070,074 | 66.95% | 旧基线 |
| v3 结构 @L3 | 1,954,709 | 63.22% | 窄键收益 −115,365 B（−5.6%） |
| **v3 结构 @L6（默认）** | 1,863,297 | **60.27%** | 生产配置 |
| v3 结构 @L19 | 1,579,687 | 51.09% | 带宽模式，仍 >50% |

## 六、带宽受限模式（L19，默认关闭）

| 项 | 值 |
| --- | --- |
| 开启方式 | `SPEEDTEAM_ZSTD_STEADY_LEVEL=19`（前 3 帧仍 L6，保首屏）；启动自动配 4 并发 / 4 阻塞线程 |
| 体积 | 1,689,804 B / 41,000 行 = 53.32%（比默认省 230,688 B，−12.0%） |
| 编码 P95 | **110.7 ~ 115.9 ms/帧**（4,000 行），吞吐约 34k 行/s |
| 补帧间隔 P95 | 130.3 ms（默认 38.5 ms） |
| 并发 / 阻塞池 | 自动联动为 **4 / 4**（不再与默认 8 / 2 混用）；显式设成别的值会告警并被覆盖 |
| 首屏 | 与默认一致（前 3 帧同为 L6）：P50/P95 360/379 ms |
| 适用 | 带宽受限、可接受单帧 100+ ms 编码与更低并发上限的场景；**不作生产默认** |

## 七、50% 目标转 v4 备选（触发条件）

本期不做自定义浮点 codec。转 v4 的触发条件（全部满足才评估）：

1. 浮点列编码（Gorilla/XOR 或 float dictionary）在**代表性真实数据**上实测收益 ≥ 8 个百分点（以 60.60% 为起点）；
2. 收益可归因到浮点列本身（逐列字节对照），不是改变基线数据分布带来的；
3. 客户端解码复杂度与内存预算可控（Gorilla 需随机访问支持，否则破坏虚拟滚动）。

现状证据：本 fixture 的 5 个浮点列占压缩后 35.5%，r1 强制 plain + 8 B 定宽；
即使全程 L19 也只有 51.09%，仅靠 Zstd 级别补不上 11 个点。

同时列入 v4 备选（本轮均未实现）：跨帧字典复用（可回收 57 KB/10 帧@L6）、字典键宽进一步收窄（已做）、
Int32→Int16 收窄、文本前缀 delta。

## 八、已知局限

1. **fixture 浮点分布均匀**：4 列 Float64 + 1 列 Float32 均匀随机，几乎不可压缩，占压缩后 35.5%。
   真实业务数据通常有重复/量化特征，换成真实数据后 60.60% 会变化（预期更好），
   **本期基线不替换、测试口径不改**；真实数据复测归 v4 评估。
2. 非 §8 验收环境：Chrome 157、无 GPU（SwiftShader）、60 Hz、5 vCPU / 9.8 GiB。
3. 首屏网络为 CDP 模拟（无 NET_ADMIN / tc），偏乐观。
4. 体积 5 轮完全一致（确定性编码），P95 无统计含义。
5. 编码耗时为离线同函数测量（`build_frame_batch + Arrow IPC + zstd`），不含 HTTP 写出与客户端解码。
6. 50% 目标未达成（当前 60.60%），本留档以 65% 门槛判定通过，差额已在 §七 列明触发条件。
7. 并发 8 / 阻塞池 2 只做了单流测量，未压 8 路并发；并发上限的排队行为（5 s 超时回 503）仅有单测覆盖。
8. **§7.6 环境偏差（如实）**：Chrome 157（非 131）、无 GPU（SwiftShader）、5 vCPU / 9.8 GiB（非 8 / 16）、
   无 NET_ADMIN（CDP 模拟而非 netem）、60 Hz（非 144 Hz）。以上任一项都可能导致与 §8 基线不同的结论，
   对外发布前必须按 §8 复测，不能引用本文件作为验收依据。

## 九、命令（可复现）

```bash
# 大 fixture 顶替同名 sales
cp fixtures/sales.parquet /tmp/sales-small.parquet
cp fixtures/sales-5m.parquet fixtures/sales.parquet

# 默认配置启动（steady=L6、并发 8、阻塞池 2）
SPEEDTEAM_DATA_ROOT=$PWD/fixtures SPEEDTEAM_BIND=0.0.0.0:18088 ./target/release/speedteam-server

# 体积 + 补帧间隔（5 轮，41,000 行窗口）
ROWS=41000 ROUNDS=5 GZIP_BASELINE=3169172 \
  OUT=sdk/bench-stream-v3-l6-final.json node scripts/bench-stream-volume.mjs

# 41,000 行 gzip 基线（同生成器、同字段）
./target/release/gen-fixture --rows 41000 --out /tmp/41k.parquet \
  --json-out /tmp/41k.json --json-sample 41000
gzip -9 -c /tmp/41k.json > /tmp/41k.json.gz

# 首屏 P50/P95 + FPS + longtask（跑 5 次取分位）
for i in 1 2 3 4 5; do ROWS=4000 OUT=/tmp/net-$i.json DISPLAY=:99 \
  CHROME_PATH=/opt/google/chrome/chrome \
  PLAYWRIGHT_MODULE=/home/trae/.npm/_npx/e41f203b7505f1fb/node_modules/playwright/index.mjs \
  node scripts/bench-5m-net.mjs; done

# 纯 L19 档（bootstrap 与 steady 都为 19，服务端自动配 4 并发 / 4 阻塞线程）
SPEEDTEAM_ZSTD_BOOTSTRAP_LEVEL=19 SPEEDTEAM_ZSTD_STEADY_LEVEL=19 \
  SPEEDTEAM_DATA_ROOT=$PWD/fixtures SPEEDTEAM_BIND=0.0.0.0:18088 ./target/release/speedteam-server
ROWS=41000 ROUNDS=5 GZIP_BASELINE=3169172 \
  OUT=sdk/bench-stream-v3-l19.json node scripts/bench-stream-volume.mjs

# 编码耗时 P50/P95（逐级别）
./target/release/opt-report --path fixtures/sales-5m.parquet --rows 40000 --page 4000 \
  --out sdk/opt-report-v3.json

# 还原
cp /tmp/sales-small.parquet fixtures/sales.parquet
```

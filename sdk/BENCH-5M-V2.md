# 500 万 × 30 列基准 v2（按产品口径重测）

- 日期：2026-12-20
- 旧记录 [BENCH-5M.md](BENCH-5M.md) 保留，但**不可作为验收**（体积用的是源 Parquet、首屏未限速、FPS 未给分布）。
- 原始数据：[bench-5m-volume.json](bench-5m-volume.json)、[bench-5m-net.json](bench-5m-net.json)
- 结论先说：**本机不满足 §8 基线环境**（无 GPU、5 vCPU/9.8 GiB、Chrome 157 而非 131、60 Hz 非 144 Hz），
  以下数据只作本机横向对比，**不冒充验收基线**。

## 一、口径

| 项 | v2 口径 |
| --- | --- |
| 体积 | **流式传输的压缩帧累计字节**：36 B 帧头 + 12 B 前缀 + Zstd 体，SCHEMA/DATA/END 全算；4 万行、30 列、4000 行/页共 10 页。对比同 4 万行同字段 JSON 明文与 `gzip -9` 实测，**不用源 Parquet 大小、不外推** |
| 首屏 | 请求发出 → 首个可渲染单元格（`.st-row .st-value`）出现；网络走 **A 档 100 Mbps / 30 ms RTT** |
| FPS | 20 屏（14,000 px）线性滚动 2 s；记录 rAF 间隔 p50/p95/p99/max、平均 FPS、超帧预算占比、longtask 数量与总时长 |
| 环境 | Chrome 版本、GPU/渲染器、刷新率、行数、帧大小逐项记录 |

## 二、环境（如实）

| 项 | 值 | 与 §8 基线差异 |
| --- | --- | --- |
| Chrome | **157.0.8103.38**（系统 `/opt/google/chrome`） | §8 要求 **Chrome 131**（旧版 Playwright 自带 Chromium）；本机 Playwright 1.66.1 未缓存旧浏览器，`~/.cache/ms-playwright` 为空 |
| GPU | **无**，WebGL = `ANGLE (Google, Vulkan 1.3.0 (SwiftShader Device (Subzero)), SwiftShader driver)` | 基线为真 GPU |
| 刷新率 / vsync | **60 Hz**（rAF 中位 16.70 ms，估算 59.88 Hz） | 要求 144 Hz 或不封顶 → **做不到**，见 §四 |
| CPU / 内存 | 5 vCPU（Xeon 8582C）/ 9.8 GiB | 要求 8 vCPU / 16 GB |
| OS | Linux 6.18.5，Xvnc `:99` 1364×1024 | — |
| 服务 | `target/release/speedteam-server`，`SPEEDTEAM_DATA_ROOT=fixtures` | — |
| 前端 | `web/apps/web` + `vite preview`（18089，`/api` → 18088） | — |
| 数据 | `sales` = 5,000,000 行 × 30 列（测量时以同名 fixture 替换） | — |
| 帧大小 | 500 行 35,981 B；2000 行 111,788 B（`/frames` 实测，30 列） | — |

网络：沙箱**没有 NET_ADMIN、也没有 `tc` 二进制**，`netem` 不可用；首屏改用 **CDP
`Network.emulateNetworkConditions`（100 Mbps、30 ms 延迟）** 在网络栈层模拟。与内核 netem 的差异：
CDP 只影响该标签页的 HTTP 流量、不做队列整形，**结果偏乐观**。

## 三、体积（4 万行，实测，无外推）

| 项 | 字节 | MiB |
| --- | --- | --- |
| 压缩帧累计（10 页，含 SCHEMA/DATA/END） | **2,071,093** | **1.98** |
| 同数据 JSON 明文 | 21,959,178 | 20.94 |
| 同数据 JSON `gzip -9` | 3,091,849 | 2.95 |

| 比值 | 值 |
| --- | --- |
| JSON 明文 / 压缩帧 | **10.60×** |
| JSON gzip / 压缩帧 | **1.49×** |
| 每行压缩字节 | 51.8 B/行 |

说明：JSON 由 `gen-fixture --json-out` 用同一生成器、同一 LCG 序列产出，字段与顺序和 Parquet 一致；
`gzip -9` 为单文件整体压缩（真实 HTTP 多为分块 gzip，通常略差于整体压缩）。

## 四、首屏（A 档 100 Mbps / 30 ms）

| 轮次 | 首屏可见 | navigation responseStart | DOMContentLoaded | 传输字节（首页文档） |
| --- | --- | --- | --- | --- |
| frame_rows=500 | **343 ms** | 33.1 ms | 148.5 ms | 715 B |
| frame_rows=2000 | **269 ms** | 31.6 ms | 95.1 ms | 300 B |

首屏含：HTML/JS 下载（限速 100 Mbps）、`/stream` 请求、首帧解码与首次渲染。第二次更快来自缓存与预热。

## 五、FPS / 帧预算（60 Hz、无 GPU）

| 轮次 | 采样帧 | p50 | p95 | p99 | max | 平均 FPS | >16.7 ms 占比 | longtask | >50 ms |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| frame_rows=500 | 121 | 16.7 ms | 16.8 ms | 16.8 ms | 16.8 ms | **59.84** | 46.7%（56 帧） | **0 个 / 0 ms** | 0 |
| frame_rows=2000 | 122 | 16.7 ms | 16.8 ms | 16.8 ms | 16.8 ms | **59.84** | 46.3%（56 帧） | **0 个 / 0 ms** | 0 |

- **144 Hz 做不到**：Xvnc 只有 60 Hz，且 SwiftShader 软件渲染；rAF 被 vsync 锁在 16.7 ms，
  平均 FPS 天花板就是 59.88。因此按产品给的兜底口径，补了**帧预算占用 + longtask**：
  超预算 46.5% 全部是 16.7→16.8 ms 的 vsync 量化抖动（`max` 也只有 16.8 ms，`>50 ms = 0`，longtask = 0），
  实质是「没有掉帧、也没有主线程长任务」，但 16.7 ms 阈值本身过于苛刻。
- 余量结论：本次滚动没有出现 >50 ms 卡顿，也没有 longtask，帧预算没有被打穿。

## 六、命令（可复现）

```bash
# fixture（脚本入库，数据不入库）
cargo run -p speedteam-bench --bin gen-fixture --release -- --rows 5000000 --out fixtures/sales-5m.parquet

# 4 万行 JSON 对比样本（同生成器、同字段）
./target/release/gen-fixture --rows 40000 --out /tmp/40k.parquet \
  --json-out /tmp/40k.json --json-sample 40000
gzip -9 -c /tmp/40k.json > /tmp/40k.json.gz

# 大 fixture 顶替同名 sales，起 release 服务 + 前端 preview
cp fixtures/sales.parquet /tmp/sales-small.parquet
cp fixtures/sales-5m.parquet fixtures/sales.parquet
SPEEDTEAM_DATA_ROOT=$PWD/fixtures SPEEDTEAM_BIND=0.0.0.0:18088 ./target/release/speedteam-server
pnpm --filter @speedteam/web build && (cd web/apps/web && pnpm preview)

# 体积（压缩帧累计）
BASE_URL=http://127.0.0.1:18088 ROWS=40000 PAGE=4000 node scripts/bench-5m-volume.mjs

# 首屏（CDP A 档）+ 滚动 FPS / 帧预算 / longtask
DISPLAY=:99 CHROME_PATH=/opt/google/chrome/chrome \
PLAYWRIGHT_MODULE=/home/trae/.npm/_npx/e41f203b7505f1fb/node_modules/playwright/index.mjs \
node scripts/bench-5m-net.mjs

# 还原
cp /tmp/sales-small.parquet fixtures/sales.parquet
```

## 七、限制

1. **不是 §8 基线**：Chrome 131、8 vCPU/16 GB、真 GPU、144 Hz 四项都不满足，需在验收环境重跑这两个脚本。
2. 首屏的网络条件是 CDP 模拟而非 netem，偏乐观；如验收环境有 NET_ADMIN，建议用 `tc qdisc add dev lo root netem rate 100mbit delay 15ms` 复核。
3. 60 Hz 下无法给出「144 Hz 余量」，只能给帧预算与 longtask；如需帧时间余量，建议在 144 Hz 真机跑 `bench-5m-net.mjs`。
4. 体积对比的 JSON gzip 为整体压缩，与线上分块 gzip 有差异（通常线上更大）。

## 八、后续：体积优化对照实验

体积不达标（2,071,093 B = gzip 66.98%）后的逐项优化实验见 [OPTIMIZATION.md](OPTIMIZATION.md)：
命中率归因、Zstd 3/6/9/19、帧行数 2000/4000、载荷冗余、组合场景。
结论：冻结项内无可落地收益；zstd 19 + 4 项结构变更实测 1,443,464 B（46.69%），
全部需要 profile v3 / 协议变更，本轮只出提案。


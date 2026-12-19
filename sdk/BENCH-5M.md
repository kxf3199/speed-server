# 500 万 × 30 列基准（v1 旧口径，**不可作为验收**）

> 已被 [BENCH-5M-V2.md](BENCH-5M-V2.md) 取代：这里的体积用的是源 Parquet 大小、首屏未限速、
> FPS 未给间隔分布。仅保留作历史对比，**不可作为验收依据**。

- 生成日期：2026-12-20
- fixture 生成脚本：[crates/bench/src/bin/gen_fixture.rs](../crates/bench/src/bin/gen_fixture.rs)（`cargo run -p speedteam-bench --bin gen-fixture --release`）
- 数据文件：`fixtures/sales-5m.parquet`，**不入库**（`.gitignore` 已忽略 `/fixtures/*.parquet`）
- 原始数据：[bench-5m.json](bench-5m.json)
- 结论：**本机（无 GPU）结果只作参考**；验收基线需 §8 规定的 8 vCPU / 16 GB + Chrome 131 环境复测。

## 一、环境（必读）

| 项 | 值 | 说明 |
| --- | --- | --- |
| Chrome | **157.0.8103.38**（Playwright 1.66.1 驱动，有头 + Xvnc `:99`） | §8 验收环境要求 Chrome **131**，本机版本不同 |
| GPU | **无**（WebGL renderer = `ANGLE (Google, Vulkan 1.3.0 (SwiftShader Device (Subzero)), SwiftShader driver)`） | 软件光栅，帧率结论不可外推到真机 |
| vsync / 刷新率 | 60 Hz（rAF 中位 16.70 ms，估算 59.88 Hz） | 平均 FPS 上限约 60 |
| CPU / 内存 | Intel Xeon Platinum 8582C，5 vCPU / 9.8 GiB | §8 验收环境要求 8 vCPU / 16 GB |
| OS | Linux 6.18.5（GLIBC 2.41） | |
| 服务 | `target/release/speedteam-server`（Rust 1.100.1 release 构建） | |
| 前端 | `web/apps/web` 的 `vite preview`（18089，`/api` → 18088） | |
| 数据 | **5,000,000 行 × 30 列**，`sales`（测量时替换同名 fixture） | |

列分布（脚本内常量，ADR §7.1 原文未随团队材料下发，命名与基数可按 ADR 一处替换）：
2 个单调 Int64（`id`、`event_ts`、`updated_at` 共 3 个）、9 个低基数文本（region 8 / channel 6 / status 5 /
category 12 / segment 4 / device 3 / currency 5 / warehouse 10 / tag 50）、6 个高基数文本
（sku 20 万 / order_no 唯一 / customer 15 万 / city 300 / note 1000 / batch 20）、4 个 Float64、
1 个 Float32、4 个 Int32（qty 500 / product_id 5000 / store_id 200 / supplier_id 50）、2 个 Int8 标志、
1 个 5% 空值文本（coupon_code）、以及 `score` 收尾，共 30 列。

## 二、体积

| 项 | 数值 |
| --- | --- |
| Parquet（Zstd） | **215,354,098 B ≈ 205.38 MiB** |
| 等价 JSON | **≈ 2,749,437,500 B ≈ 2,622.07 MiB**（外推） |
| JSON / Parquet | **12.77×** |
| 外推方式 | 前 200,000 行逐行 `serde_json::to_vec` 精确计数，再按行数线性外推；未做 gzip/HTTP 压缩，代表「等价 JSON 明文」占用 |

10 万行同分布抽检（脚本 `--rows 100000`）为 Parquet 5.91 MiB / JSON 52.15 MiB（8.82×），
差异来自 5M 数据里高基数字段占比更高。

单帧体积（`/frames` 实测，30 列）：

| 帧行数 | 响应字节 |
| --- | --- |
| 500 | 35,981 B（35.1 KiB） |
| 2000 | 111,788 B（109.2 KiB） |

## 三、首屏

| 轮次 | 首屏可见耗时 | 导航 responseStart | DOMContentLoaded | 服务端首帧字节 |
| --- | --- | --- | --- | --- |
| frame_rows=500 | **183 ms** | 10.6 ms | 99.3 ms | 60.7 ms（首块 1,800 B） |
| frame_rows=2000 | **175 ms** | 5.9 ms | 41.7 ms | 同上 |

口径：导航开始 → `.st-row .st-value:not(.st-missing)` 出现（含 HTML/JS、首帧请求、解码、首次渲染）。
服务端首帧字节：直接 `fetch /stream?from=0` 到第一块 chunk 的耗时（含首帧编码 + 网络回环）。

## 四、FPS（20 屏滚动，2 s）

| 轮次 | 滚动距离 | 采样帧 | p50 | p95 | 最长卡顿 | 平均 FPS | >50 ms 长帧 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| frame_rows=500 | 14,000 px | 120 | 16.7 ms | 16.8 ms | 16.8 ms | **59.84** | 0 |
| frame_rows=2000 | 14,000 px | 120 | 16.7 ms | 16.8 ms | 16.8 ms | **59.84** | 0 |

与 5,000 行基线（[FPS-BASELINE.md](FPS-BASELINE.md)）一致：数据量从 5,000 涨到 5,000,000 行，
滚动路径只受「窗口内 ±3 帧」影响，帧率没有被总行数拖垮。

## 五、复现步骤

```bash
# 1) 生成 fixture（约 10 s，205 MiB；文件不入库）
cargo run -p speedteam-bench --bin gen-fixture --release -- \
  --rows 5000000 --columns 30 --out fixtures/sales-5m.parquet

# 2) 测量时把大文件替换成同名 sales（脚本/app 默认数据集名是 sales），测完换回
cp fixtures/sales.parquet /tmp/sales-small.parquet
cp fixtures/sales-5m.parquet fixtures/sales.parquet

# 3) release 服务 + 前端 preview
GLIBC_TUNABLES=glibc.rtld.optional_static_tls=0x100000 \
CC=/tmp/zigcc CXX=/tmp/zigcc AR=/tmp/zigar \
CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER=/tmp/zigcc \
cargo build --release -p speedteam-server
SPEEDTEAM_DATA_ROOT=$PWD/fixtures SPEEDTEAM_BIND=0.0.0.0:18088 ./target/release/speedteam-server
pnpm --filter @speedteam/web build && (cd web/apps/web && pnpm preview)

# 4) 跑首屏 + FPS
DISPLAY=:99 CHROME_PATH=/opt/google/chrome/chrome \
PLAYWRIGHT_MODULE=/home/trae/.npm/_npx/e41f203b7505f1fb/node_modules/playwright/index.mjs \
node scripts/bench-scale.mjs

# 5) 还原小 fixture
cp /tmp/sales-small.parquet fixtures/sales.parquet
```

## 六、限制与验收口径

1. **无 GPU**：SwiftShader 软渲染 + 60 Hz vsync，只能证明「本机不劣化」，不能代表真机上限。
2. **验收基线**按契约 §8：8 vCPU / 16 GB + **Chrome 131** 环境重跑本脚本，取三轮中位数。
3. 内存：5M 行 fixture 只读取需要的批次，服务端 RSS 稳定；未做全表加载。
4. JSON 体积为「同构 JSON 明文」外推值，不代表线上 `/api/v1` 的实际编码（线上会再 gzip）。
5. 首屏耗时含 Vite preview 静态资源开销，与生产 CDN 不同，绝对值仅供参考，**相对对比（500 vs 2000 行）有效**。

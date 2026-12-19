# 55 FPS 本地基线（v1.0 冻结材料）

- 生成日期：2026-12-20（规格 v0.5 基线）
- 被测对象：`target/release/speedteam-server`（release 构建）+ `web/apps/web` 的 `vite preview`
- 脚本：`scripts/bench-fps.mjs`（Playwright，滚动 20 屏，rAF 采样）
- 原始数据：[fps-baseline.json](fps-baseline.json)

## 一、结论

| 轮次 | 帧行数 | 滚动屏数 | 采样帧数 | p50 | p95 | 最长卡顿 | 平均 FPS | >50ms 长帧 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | 500 | 20 | 120 | 16.7 ms | 16.8 ms | 16.8 ms | **59.84** | 0 |
| 2 | 2000 | 20 | 120 | 16.7 ms | 16.8 ms | 16.8 ms | **59.84** | 0 |

- 20 屏 / 2 s 线性滚动（10 屏/s，共 15,360 px），两轮均稳定在 vsync 上限（60 Hz），**平均 59.84 FPS**，无 >50 ms 长帧。
- 同一命令重复运行一轮，结果逐项一致（见「六、复现步骤」第 6 步）。
- 结论：本地基线 **达标（≥ 55 FPS）**，且余量来自 60 Hz 垂直同步上限，不是脚本没跑到渲染（采样期间每帧都在改 `.st-grid` 的 `scrollTop`，且滚动距离跨越了 500 行帧边界，触发了第二帧加载）。

## 二、环境

| 项 | 值 |
| --- | --- |
| OS / 内核 | Linux 6.18.5（Debian GLIBC 2.41） |
| CPU | Intel Xeon Platinum 8582C，5 vCPU |
| 内存 | 9.8 GiB（无 swap） |
| GPU | 无独立 GPU，Chrome 走 SwiftShader 软渲染 |
| 显示 | Xvnc `:99`，1364×1024 @24bit，X.Org 11.0 |
| 浏览器 | Google Chrome 157.0.8103.38（`/opt/google/chrome/chrome`） |
| 自动化 | Playwright 1.66.1 |
| Node / pnpm | 22.23.4 / 10.12.4 |
| Rust | 1.100.1（`rust-toolchain.toml` 固定） |
| 数据集 | `fixtures/sales.parquet`，`sales` 共 5000 行 |

> 说明：`/usr/local/bin/chromium` 只是桌面入口的包装脚本（只接受 URL，不接受 Chrome 启动参数），
> 因此 `CHROME_PATH` 必须显式指向 `/opt/google/chrome/chrome`，否则 Playwright 启动会失败。

## 三、构建与启动命令

```bash
# 1) release 服务（本机没有 cc，用 zig 作为链接器；GLIBC_TUNABLES 见第七节）
cd /workspace/speedteam
GLIBC_TUNABLES=glibc.rtld.optional_static_tls=0x100000 \
CC=/tmp/zigcc CXX=/tmp/zigcc AR=/tmp/zigar \
CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER=/tmp/zigcc \
cargo build --release -p speedteam-server

# 2) 启动服务（18088）
SPEEDTEAM_DATA_ROOT=$PWD/fixtures SPEEDTEAM_BIND=0.0.0.0:18088 \
  ./target/release/speedteam-server

# 3) 构建并启动前端 preview（18089，/api 代理到 18088）
pnpm --filter @speedteam/web build
cd web/apps/web && pnpm preview
```

自检：

```bash
curl -s http://127.0.0.1:18088/readyz
# {"status":"ready","datasets":1,"total_rows":5000,"empty_datasets":[]}
curl -s -o /dev/null -w '%{http_code}\n' \
  'http://127.0.0.1:18089/api/v2/datasets/sales/frames?offset=0&frame_rows=500'
# 200
```

## 四、运行基线

```bash
cd /workspace/speedteam
DISPLAY=:99 \
CHROME_PATH=/opt/google/chrome/chrome \
PLAYWRIGHT_MODULE=/home/trae/.npm/_npx/e41f203b7505f1fb/node_modules/playwright/index.mjs \
node scripts/bench-fps.mjs
```

输出（两轮各一行）：

```
frame_rows=500  screens=20 frames=120 p50=16.7ms p95=16.8ms max=16.8ms avgFps=59.84 long>50ms=0
frame_rows=2000 screens=20 frames=120 p50=16.7ms p95=16.8ms max=16.8ms avgFps=59.84 long>50ms=0
wrote /workspace/speedteam/sdk/fps-baseline.json
```

脚本可配置项（环境变量）：`BASE_URL`（默认 `http://127.0.0.1:18089`）、`ROWS`（默认 `500,2000`）、
`SCREENS`（默认 20）、`DURATION_MS`（默认 2000）、`HEADLESS=1`（默认有头，走 `DISPLAY`）、
`CHROME_PATH`、`PLAYWRIGHT_MODULE`、`OUT`（默认 `sdk/fps-baseline.json`）。

## 五、测量口径

1. 打开 `/`，等 `.st-grid` 可见、页脚出现 `rows_total 5000`、且已有真实单元格（非 `.st-missing` 占位）。
2. 点击工具栏帧行数预设按钮（`500` / `2000`），等数据重新到货。
3. 预热 3 屏后回到顶部（避免首轮冷启动污染）。
4. 在 2 s 内线性滚动 20 屏（20 × `.st-grid` 可见高度 = 15,360 px），每帧记录一次 `requestAnimationFrame` 时间戳。
5. 统计帧间隔 p50 / p95 / 最大值、平均 FPS（`帧数 × 1000 / 总时长`）、>50 ms 长帧数。

## 六、复现步骤

```bash
# 1. release 服务 + preview 起起来（见「三」），/readyz 返回 ready
# 2. 确认依赖
node -v                                   # v22.23.4
/opt/google/chrome/chrome --version       # Google Chrome 157.0.8103.38
# 3. 跑基线（见「四」），产物写入 sdk/fps-baseline.json
# 4. 校验 JSON
node -e "const r=require('./sdk/fps-baseline.json');console.log(r.rounds)"
# 5. 复跑一轮验证稳定性（不覆盖入库文件）
OUT=/tmp/fps-rerun.json DISPLAY=:99 CHROME_PATH=/opt/google/chrome/chrome \
PLAYWRIGHT_MODULE=/home/trae/.npm/_npx/e41f203b7505f1fb/node_modules/playwright/index.mjs \
node scripts/bench-fps.mjs
```

## 七、构建环境注意事项（非业务代码问题）

release 构建在本机会直接以 `error[E0463]: can't find crate for ...` 失败（报错对象随依赖图变化，
先后出现在 `async_stream`、`speedteam_protocol` 上）。根因不是代码或依赖图错误，而是 rustc 通过
`dlopen` 加载过程宏动态库（`ts_rs_macros` / `async_stream_impl` / `futures_macro`）时，
glibc 静态 TLS 余量不足：

```
.../libts_rs_macros-*.so: cannot allocate memory in static TLS block
can't find crate for `speedteam_protocol`
```

处理方式：构建时给加载器更大的静态 TLS 余量即可，无需改源码、无需改依赖：

```bash
GLIBC_TUNABLES=glibc.rtld.optional_static_tls=0x100000 cargo build --release -p speedteam-server
```

另外两点环境约束（与上一轮一致）：
- 容器内没有 `cc`，链接使用 zig 包装（`CC/CXX/AR/LINKER` 四个环境变量）。
- 首次全量 release 编译建议 `-j 2`，5 vCPU + 9.8 GiB 下高并发编译会触发 rustc 段错误。

## 八、已知限制

1. **60 Hz 上限**：Xvnc + SwiftShader 环境的 rAF 被垂直同步限制在 ~60 Hz，59.84 FPS 已是上限；
   本基线只能证明「不低于 55 FPS」，不能区分 60 与更高刷新率下的表现。
2. **软件渲染**：无 GPU，`enable-unsafe-swiftshader` 生效；真实设备（集显/独显）数值会不同，不可直接外推。
3. **单机噪声**：同一台 5 vCPU 机器上跑服务 + 浏览器 + Vite，未做 CPU 亲和与频率固定；结论以重复运行一致为准。
4. **无头模式未入库数据**：脚本支持 `HEADLESS=1`，入库数据为有头 + Xvnc（更接近真实桌面路径）。
5. 浏览器视口 1440×900 大于屏幕 1364×1024，窗口会被屏幕裁剪，但渲染与滚动路径不受影响。

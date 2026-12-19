/**
 * 5M × 30 基准·首屏与滚动（v2 口径）。
 *
 * - 首屏：走 A 档网络模拟（100 Mbps / 30 ms RTT）。本沙箱没有 NET_ADMIN 且无 `tc`，
 *   因此用 CDP `Network.emulateNetworkConditions` 在网络栈层模拟（记录在报告的 `network` 段）。
 * - 滚动：144 Hz 不可得（Xvnc 60 Hz + SwiftShader 无 GPU），改为给出 rAF 间隔分布、
 *   超帧预算占比与 longtask 数量/总时长作为余量指标。
 *
 * 用法：
 *   DISPLAY=:99 CHROME_PATH=/opt/google/chrome/chrome \
 *   node scripts/bench-5m-net.mjs
 */

import { writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { resolve } from 'node:path';

const require = createRequire(import.meta.url);

const BASE_URL = process.env.BASE_URL ?? 'http://127.0.0.1:18089';
const OUT = resolve(process.env.OUT ?? 'sdk/bench-5m-net.json');
const ROWS = (process.env.ROWS ?? '500,2000').split(',').map(Number);
const SCREENS = Number(process.env.SCREENS ?? 20);
const DURATION_MS = Number(process.env.DURATION_MS ?? 2000);
const MIB = 1024 * 1024;

function loadPlaywright() {
  const candidates = [
    process.env.PLAYWRIGHT_MODULE,
    'playwright',
    '/home/trae/.npm/_npx/e41f203b7505f1fb/node_modules/playwright/index.mjs',
  ].filter(Boolean);
  for (const candidate of candidates) {
    try {
      return require(candidate);
    } catch {
      // 继续尝试。
    }
  }
  throw new Error('playwright 不可用：请设置 PLAYWRIGHT_MODULE');
}

const playwright = loadPlaywright();
const browser = await playwright.chromium.launch({
  headless: process.env.HEADLESS === '1',
  executablePath: process.env.CHROME_PATH ?? undefined,
  args: ['--no-sandbox', '--disable-dev-shm-usage', '--enable-unsafe-swiftshader'],
});

const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
const cdp = await page.context().newCDPSession(page);

const report = {
  baseUrl: BASE_URL,
  screens: SCREENS,
  durationMs: DURATION_MS,
  browserVersion: browser.version(),
  sampledAt: new Date().toISOString(),
  // 沙箱无 NET_ADMIN 且未安装 tc/netem，改用 CDP 网络模拟（如实记录）。
  network: {
    method: 'cdp-Network.emulateNetworkConditions',
    profile: 'A 档 100 Mbps / 30 ms RTT',
    downloadBytesPerSecond: 100 * MIB / 8,
    latencyMs: 30,
    note: 'tc netem 不可用（无 NET_ADMIN / 无 tc 二进制），与内核 netem 存在差异',
  },
  environment: null,
  rounds: [],
};

report.environment = await page.evaluate(async () => {
  const canvas = document.createElement('canvas');
  const gl = canvas.getContext('webgl');
  let renderer = 'no-webgl';
  if (gl !== null) {
    const info = gl.getExtension('WEBGL_debug_renderer_info');
    renderer = info === null ? gl.getParameter(gl.RENDERER) : gl.getParameter(info.UNMASKED_RENDERER_WEBGL);
  }
  const intervals = [];
  await new Promise((done) => {
    let last = performance.now();
    let frames = 0;
    const tick = (now) => {
      intervals.push(now - last);
      last = now;
      if (++frames >= 60) done();
      else requestAnimationFrame(tick);
    };
    requestAnimationFrame(tick);
  });
  intervals.shift();
  intervals.sort((a, b) => a - b);
  const median = intervals[Math.floor(intervals.length / 2)];
  return {
    userAgent: navigator.userAgent,
    hardwareConcurrency: navigator.hardwareConcurrency,
    crossOriginIsolated: globalThis.crossOriginIsolated === true,
    webglRenderer: renderer,
    rafMedianMs: median,
    refreshHzEstimate: 1000 / median,
  };
});

const percentile = (sorted, ratio) =>
  sorted.length === 0 ? 0 : sorted[Math.min(sorted.length - 1, Math.ceil(sorted.length * ratio) - 1)];

for (const frameRows of ROWS) {
  await cdp.send('Network.enable');
  await cdp.send('Network.emulateNetworkConditions', {
    offline: false,
    latency: 30,
    downloadThroughput: (100 * MIB) / 8,
    uploadThroughput: (20 * MIB) / 8,
  });

  const startedAt = Date.now();
  await page.goto(BASE_URL, { waitUntil: 'domcontentloaded' });
  await page.waitForSelector('.st-grid');
  await page.getByText('rows_total 5000000', { exact: false }).first().waitFor({ timeout: 120_000 });
  await page.waitForSelector('.st-row .st-value:not(.st-missing)', { timeout: 120_000 });
  const firstScreenMs = Date.now() - startedAt;
  const nav = await page.evaluate(() => {
    const entry = performance.getEntriesByType('navigation')[0];
    return entry === undefined
      ? null
      : {
          responseStartMs: entry.responseStart,
          domContentLoadedMs: entry.domContentLoadedEventEnd,
          loadMs: entry.loadEventEnd,
          transferredBytes: entry.transferSize,
        };
  });

  // 首屏量完关掉限速，滚动阶段只看渲染侧。
  await cdp.send('Network.emulateNetworkConditions', {
    offline: false,
    latency: 0,
    downloadThroughput: -1,
    uploadThroughput: -1,
  });

  await page.getByRole('button', { name: String(frameRows), exact: true }).click();
  await page.waitForTimeout(1500);
  for (let index = 0; index < 3; index += 1) {
    await page.evaluate(({ delta }) => {
      document.querySelector('.st-grid').scrollTop += delta;
    }, { delta: 700 });
    await page.waitForTimeout(120);
  }
  await page.evaluate(() => {
    document.querySelector('.st-grid').scrollTop = 0;
  });
  await page.waitForTimeout(200);

  const metrics = await page.evaluate(async ({ screens, durationMs }) => {
    const longTasks = [];
    const observer = new PerformanceObserver((list) => {
      for (const entry of list.getEntries()) longTasks.push(entry.duration);
    });
    try {
      observer.observe({ type: 'longtask', buffered: false });
    } catch {
      // 老浏览器不支持 longtask。
    }

    const grid = document.querySelector('.st-grid');
    const perScreen = 700;
    const distance = perScreen * screens;
    const started = performance.now();
    let last = started;
    const intervals = [];
    let frames = 0;
    await new Promise((done) => {
      const tick = (now) => {
        const ratio = Math.min(1, (now - started) / durationMs);
        grid.scrollTop = Math.round(distance * ratio);
        intervals.push(now - last);
        last = now;
        frames += 1;
        if (ratio < 1) requestAnimationFrame(tick);
        else done();
      };
      requestAnimationFrame(tick);
    });
    observer.disconnect();

    intervals.shift();
    const sum = intervals.reduce((total, value) => total + value, 0);
    const sorted = intervals.slice().sort((a, b) => a - b);
    const overBudget = intervals.filter((value) => value > 16.7).length;
    return {
      frames,
      distancePx: distance,
      p50: sorted[Math.floor(sorted.length * 0.5)] ?? 0,
      p95: sorted[Math.floor(sorted.length * 0.95)] ?? 0,
      p99: sorted[Math.floor(sorted.length * 0.99)] ?? 0,
      max: sorted[sorted.length - 1] ?? 0,
      avgFps: sum > 0 ? (intervals.length * 1000) / sum : 0,
      overBudgetFrames: overBudget,
      overBudgetRatio: intervals.length > 0 ? overBudget / intervals.length : 0,
      longTaskCount: longTasks.length,
      longTaskTotalMs: longTasks.reduce((total, value) => total + value, 0),
      longTaskMaxMs: longTasks.length === 0 ? 0 : Math.max(...longTasks),
    };
  }, { screens: SCREENS, durationMs: DURATION_MS });

  report.rounds.push({ frameRows, firstScreenMs, navigation: nav, ...metrics });
  console.log(
    `frame_rows=${frameRows} firstScreen=${firstScreenMs}ms p50=${metrics.p50.toFixed(1)} p95=${metrics.p95.toFixed(1)} max=${metrics.max.toFixed(1)} fps=${metrics.avgFps.toFixed(2)} overBudget=${(metrics.overBudgetRatio * 100).toFixed(1)}% longTasks=${metrics.longTaskCount}/${metrics.longTaskTotalMs.toFixed(0)}ms`,
  );
}

await browser.close();
writeFileSync(OUT, `${JSON.stringify(report, null, 2)}\n`);
console.log(`wrote ${OUT}`);

/**
 * 500 万 × 30 列基准：体积之外的两项（首屏耗时、滚动 FPS）。
 *
 * 与 `bench-fps.mjs` 的区别：额外记录
 * - 服务端首帧字节耗时（直接打 `/stream`，读到第一块就断开）；
 * - 首屏可见耗时（导航开始 → 第一个真实单元格出现）；
 * - 环境自述（Chrome 版本、WebGL renderer、CPU 并发、rAF 基线 ≈ 刷新率）。
 *
 * 用法：
 *   DISPLAY=:99 CHROME_PATH=/opt/google/chrome/chrome \
 *   PLAYWRIGHT_MODULE=/home/trae/.npm/_npx/e41f203b7505f1fb/node_modules/playwright/index.mjs \
 *   node scripts/bench-scale.mjs
 *
 * 环境变量：BASE_URL / ROWS / SCREENS / DURATION_MS / HEADLESS / OUT。
 */

import { writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { resolve } from 'node:path';

const require = createRequire(import.meta.url);

const BASE_URL = process.env.BASE_URL ?? 'http://127.0.0.1:18089';
const ROWS = (process.env.ROWS ?? '500,2000').split(',').map((value) => Number(value.trim()));
const SCREENS = Number(process.env.SCREENS ?? 20);
const DURATION_MS = Number(process.env.DURATION_MS ?? 2000);
const HEADLESS = process.env.HEADLESS === '1';
const OUT = resolve(process.env.OUT ?? 'sdk/bench-5m.json');

function loadPlaywright() {
  const candidates = [];
  if (process.env.PLAYWRIGHT_MODULE) candidates.push(process.env.PLAYWRIGHT_MODULE);
  candidates.push('playwright');
  candidates.push('/home/trae/.npm/_npx/e41f203b7505f1fb/node_modules/playwright/index.mjs');
  for (const candidate of candidates) {
    try {
      return require(candidate);
    } catch {
      // 继续尝试下一个候选路径。
    }
  }
  throw new Error('playwright 不可用：请设置 PLAYWRIGHT_MODULE');
}

function percentile(sorted, ratio) {
  if (sorted.length === 0) return 0;
  const index = Math.min(sorted.length - 1, Math.max(0, Math.ceil(sorted.length * ratio) - 1));
  return sorted[index];
}

/** 直接打 `/stream`，量到第一块字节为止并断开。 */
async function measureStreamFirstByte() {
  const controller = new AbortController();
  const started = process.hrtime.bigint();
  const response = await fetch(`${BASE_URL}/api/v2/datasets/sales/stream?from=0`, {
    signal: controller.signal,
  });
  const reader = response.body.getReader();
  const { value } = await reader.read();
  const firstByteMs = Number(process.hrtime.bigint() - started) / 1e6;
  await reader.cancel().catch(() => undefined);
  controller.abort();
  return { status: response.status, firstByteMs, firstChunkBytes: value?.byteLength ?? 0 };
}

const playwright = loadPlaywright();

const browser = await playwright.chromium.launch({
  headless: HEADLESS,
  executablePath: process.env.CHROME_PATH ?? undefined,
  args: ['--no-sandbox', '--disable-dev-shm-usage', '--enable-unsafe-swiftshader'],
});

const results = {
  baseUrl: BASE_URL,
  screens: SCREENS,
  durationMs: DURATION_MS,
  sampledAt: new Date().toISOString(),
  browserVersion: browser.version(),
  stream: await measureStreamFirstByte(),
  environment: null,
  rounds: [],
};

const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
results.environment = await page.evaluate(async () => {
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
      frames += 1;
      if (frames >= 60) done();
      else requestAnimationFrame(tick);
    };
    requestAnimationFrame(tick);
  });
  intervals.sort((left, right) => left - right);
  return {
    userAgent: navigator.userAgent,
    hardwareConcurrency: navigator.hardwareConcurrency,
    deviceMemory: navigator.deviceMemory ?? null,
    crossOriginIsolated: globalThis.crossOriginIsolated === true,
    webglRenderer: renderer,
    rafMedianMs: intervals[Math.floor(intervals.length / 2)],
    refreshHzEstimate: 1000 / intervals[Math.floor(intervals.length / 2)],
  };
});

for (const frameRows of ROWS) {
  await page.goto(BASE_URL, { waitUntil: 'domcontentloaded' });
  const navStart = Date.now();
  await page.waitForSelector('.st-grid');
  await page.getByText('rows_total 5000000', { exact: false }).first().waitFor({ timeout: 60_000 });
  await page.waitForSelector('.st-row .st-value:not(.st-missing)', { timeout: 60_000 });
  const firstScreenMs = Date.now() - navStart;
  const navigation = await page.evaluate(() => {
    const entry = performance.getEntriesByType('navigation')[0];
    return entry === undefined
      ? null
      : {
          domContentLoadedMs: entry.domContentLoadedEventEnd,
          loadMs: entry.loadEventEnd,
          responseStartMs: entry.responseStart,
        };
  });

  await page.getByRole('button', { name: String(frameRows), exact: true }).click();
  await page.waitForTimeout(1500);

  // 预热 3 屏后回到顶部。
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
    const grid = document.querySelector('.st-grid');
    const viewport = grid.clientHeight;
    const perScreen = 700;
    const distance = perScreen * screens;
    const started = performance.now();
    let last = started;
    const intervals = [];
    let frames = 0;
    await new Promise((done) => {
      const tick = (now) => {
        const elapsed = now - started;
        const ratio = Math.min(1, elapsed / durationMs);
        grid.scrollTop = Math.round(distance * ratio);
        intervals.push(now - last);
        last = now;
        frames += 1;
        if (ratio < 1) requestAnimationFrame(tick);
        else done();
      };
      requestAnimationFrame(tick);
    });
    intervals.shift();
    intervals.sort((left, right) => left - right);
    const sum = intervals.reduce((total, value) => total + value, 0);
    return {
      frames,
      viewportPx: viewport,
      distancePx: distance,
      p50: intervals[Math.floor(intervals.length * 0.5)] ?? 0,
      p95: intervals[Math.floor(intervals.length * 0.95)] ?? 0,
      max: intervals[intervals.length - 1] ?? 0,
      avgFps: sum > 0 ? (intervals.length * 1000) / sum : 0,
      longFramesOver50ms: intervals.filter((value) => value > 50).length,
    };
  }, { screens: SCREENS, durationMs: DURATION_MS });

  const rowTotal = await page.evaluate(() => document.querySelector('.st-row')?.textContent?.trim().slice(0, 40) ?? '');
  results.rounds.push({ frameRows, firstScreenMs, navigation, rowSample: rowTotal, ...metrics });
  console.log(
    `frame_rows=${frameRows} firstScreen=${firstScreenMs}ms p50=${metrics.p50.toFixed(1)}ms p95=${metrics.p95.toFixed(1)}ms max=${metrics.max.toFixed(1)}ms avgFps=${metrics.avgFps.toFixed(2)}`,
  );
}

await browser.close();
writeFileSync(OUT, `${JSON.stringify(results, null, 2)}\n`);
console.log(`wrote ${OUT}`);

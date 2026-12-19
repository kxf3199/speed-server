#!/usr/bin/env node
/**
 * 55 FPS 本地基线：滚动 20 屏，记录 rAF 帧间隔 p50/p95/最长卡顿与平均 FPS。
 *
 * 前置：
 *   - release 服务：target/release/speedteam-server（默认 0.0.0.0:18088）
 *   - 前端 preview：web/apps/web `pnpm preview`（默认 18089，/api 代理到 18088）
 *   - Playwright + Chromium（见 sdk/FPS-BASELINE.md）
 *
 * 用法：
 *   node scripts/bench-fps.mjs
 *   BASE_URL=http://127.0.0.1:18089 ROWS=500,2000 SCREENS=20 node scripts/bench-fps.mjs
 *
 * 环境变量：
 *   BASE_URL          默认 http://127.0.0.1:18089
 *   CHROME_PATH       浏览器可执行文件；默认 Playwright 自带
 *   HEADLESS          1 = 无头；默认有头（需要 DISPLAY，Xvfb 亦可）
 *   SCREENS           滚动屏数，默认 20
 *   ROWS              逗号分隔帧行数，默认 500,2000
 *   DURATION_MS       每轮滚动时长，默认 2000（20 屏 / 2 s = 10 屏/s）
 *   OUT               结果 JSON 路径，默认 sdk/fps-baseline.json
 */

import { mkdirSync, writeFileSync } from 'node:fs';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const BASE_URL = (process.env.BASE_URL ?? 'http://127.0.0.1:18089').replace(/\/$/, '');
const SCREENS = Number(process.env.SCREENS ?? '20');
const ROWS = (process.env.ROWS ?? '500,2000')
  .split(',')
  .map((value) => Number(value.trim()))
  .filter((value) => Number.isFinite(value) && value > 0);
const DURATION_MS = Number(process.env.DURATION_MS ?? '2000');
const HEADLESS = process.env.HEADLESS === '1';
const CHROME_PATH = process.env.CHROME_PATH;
const OUT = resolve(process.env.OUT ?? 'sdk/fps-baseline.json');
const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');

async function loadPlaywright() {
  const candidates = [
    process.env.PLAYWRIGHT_MODULE,
    'playwright',
    '/home/trae/.npm/_npx/e41f203b7505f1fb/node_modules/playwright/index.mjs',
  ].filter(Boolean);
  for (const candidate of candidates) {
    try {
      return await import(candidate);
    } catch {
      // 继续尝试下一个解析路径。
    }
  }
  throw new Error(
    '未找到 playwright。请先 `npm i -D playwright && npx playwright install chromium`，' +
      '或用 PLAYWRIGHT_MODULE 指向已安装的模块。',
  );
}

function percentile(sorted, ratio) {
  if (sorted.length === 0) {
    return 0;
  }
  const index = Math.min(sorted.length - 1, Math.ceil(sorted.length * ratio) - 1);
  return sorted[index];
}

function round(value) {
  return Math.round(value * 100) / 100;
}

const { chromium } = await loadPlaywright();

const browser = await chromium.launch({
  headless: HEADLESS,
  executablePath: CHROME_PATH || undefined,
  args: ['--no-sandbox', '--disable-dev-shm-usage'],
});
const context = await browser.newContext({
  viewport: { width: 1440, height: 900 },
  deviceScaleFactor: 1,
});
const page = await context.newPage();
const consoleErrors = [];
page.on('pageerror', (error) => consoleErrors.push(String(error)));

async function waitForRows() {
  await page.waitForFunction(
    () => {
      const cells = document.querySelectorAll('.st-row .st-value:not(.st-missing)');
      return cells.length > 0 && (document.body.textContent ?? '').includes('rows_total 5000');
    },
    undefined,
    { timeout: 30_000 },
  );
}

async function selectFrameRows(frameRows) {
  await page.getByRole('button', { name: String(frameRows), exact: true }).click();
  await page.waitForTimeout(300);
  await waitForRows();
}

const rounds = [];
const startedAt = new Date().toISOString();
const browserVersion = browser.version();

for (const frameRows of ROWS) {
  await page.goto(`${BASE_URL}/`, { waitUntil: 'domcontentloaded' });
  await page.locator('.st-grid').waitFor({ state: 'visible', timeout: 30_000 });
  await page.waitForFunction(
    () => (document.body.textContent ?? '').includes('rows_total 5000'),
    undefined,
    { timeout: 30_000 },
  );
  await waitForRows();
  await selectFrameRows(frameRows);

  // 预热 3 屏，避免首轮冷启动污染基线。
  await page.evaluate(async () => {
    const element = document.querySelector('.st-grid');
    if (!(element instanceof HTMLElement)) {
      return;
    }
    const step = element.clientHeight;
    for (let index = 1; index <= 3; index += 1) {
      element.scrollTop = step * index;
      await new Promise((resolve) => requestAnimationFrame(resolve));
    }
    element.scrollTop = 0;
    await new Promise((resolve) => setTimeout(resolve, 150));
  });

  const sample = await page.evaluate(
    async ({ screens, durationMs }) => {
      const element = document.querySelector('.st-grid');
      if (!(element instanceof HTMLElement)) {
        throw new Error('.st-grid not found');
      }
      element.scrollTop = 0;
      const viewport = element.clientHeight;
      const distance = viewport * screens;
      const intervals = [];
      let last = 0;
      let started = 0;

      await new Promise((resolve) => {
        function tick(now) {
          if (started === 0) {
            started = now;
            last = now;
          } else {
            intervals.push(now - last);
            last = now;
          }
          const progress = Math.min(1, (now - started) / durationMs);
          element.scrollTop = distance * progress;
          if (progress >= 1) {
            resolve();
            return;
          }
          requestAnimationFrame(tick);
        }
        requestAnimationFrame(tick);
      });

      return {
        viewportPx: viewport,
        distancePx: distance,
        intervals,
        durationMs: last - started,
        scrollTop: element.scrollTop,
      };
    },
    { screens: SCREENS, durationMs: DURATION_MS },
  );

  const sorted = [...sample.intervals].sort((left, right) => left - right);
  const total = sample.intervals.reduce((sum, value) => sum + value, 0);
  const avgFps = total > 0 ? (sample.intervals.length * 1000) / total : 0;
  rounds.push({
    frameRows,
    screens: SCREENS,
    viewportPx: sample.viewportPx,
    distancePx: sample.distancePx,
    frames: sample.intervals.length,
    durationMs: round(sample.durationMs),
    intervalMs: {
      p50: round(percentile(sorted, 0.5)),
      p95: round(percentile(sorted, 0.95)),
      max: round(sorted.at(-1) ?? 0),
    },
    longFramesOver50ms: sample.intervals.filter((value) => value > 50).length,
    avgFps: round(avgFps),
  });
}

await browser.close();

const result = {
  kind: 'speedteam-fps-baseline',
  generatedAt: new Date().toISOString(),
  startedAt,
  baseUrl: BASE_URL,
  chromePath: CHROME_PATH ?? null,
  headless: HEADLESS,
  browserVersion,
  screens: SCREENS,
  durationMs: DURATION_MS,
  rounds,
  consoleErrors,
  root,
};

mkdirSync(dirname(OUT), { recursive: true });
writeFileSync(OUT, `${JSON.stringify(result, null, 2)}\n`);

for (const entry of rounds) {
  console.log(
    `frame_rows=${entry.frameRows} screens=${entry.screens} frames=${entry.frames} ` +
      `p50=${entry.intervalMs.p50}ms p95=${entry.intervalMs.p95}ms max=${entry.intervalMs.max}ms ` +
      `avgFps=${entry.avgFps} long>50ms=${entry.longFramesOver50ms}`,
  );
}
console.log(`wrote ${OUT}`);

<script setup lang="ts">
/**
 * 表格浏览页（ADR-0001 v1.3.1 §5.5）。
 *
 * - 单个 `/stream` chunked 请求驱动整表；
 * - 虚拟滚动 + ±3 帧内存窗口 + 2/3 帧预取；
 * - `/frames` 作为跳转与降级通道；
 * - 断流重开一次，仍失败则整体降级到 `/frames`。
 */

import { computed, onBeforeUnmount, onMounted, reactive, ref } from 'vue';
import {
  DecoderClient,
  type FrameDecodedEvent,
  type SchemaReadyEvent,
} from '@speedteam/decode-worker';
import {
  estimateScreensPerSecond,
  formatCell,
  MemoryFrameStore,
  PrefetchController,
  type ColumnView,
  type DecodedFrame,
} from '@speedteam/table';
import DataTableGrid from '@speedteam/table/DataTableGrid.vue';
import type { SchemaReadyColumn } from '@speedteam/protocol-ts';

import TableViewSettings from '../components/TableViewSettings.vue';
import { fetchFrames } from '../api/framesFallback.ts';
import { StreamHttpError } from '../api/httpError.ts';
import { ArrowStreamClient, FirstFrameTimeoutError, type StreamMeta } from '../api/streamClient.ts';
import { detectCapabilities } from '../lib/capability.ts';
import { MetricsRecorder } from '../lib/metrics.ts';

const DATASET = 'sales';
const ROW_HEIGHT = 28;
const FRAME_ROW_PRESETS = [500, 1000, 2000, 4000] as const;

type Status = 'idle' | 'connecting' | 'streaming' | 'complete' | 'reconnecting' | 'fallback' | 'error';

const frameStore = new MemoryFrameStore();
const prefetch = new PrefetchController();
const metrics = new MetricsRecorder();

const gridRef = ref<{ scrollToRow(rowIndex: number): void } | null>(null);
const frameRows = ref<number>(500);
const rowsTotal = ref(0);
const status = ref<Status>('idle');
const schema = ref<{ hash: string; version: number; profile: number } | null>(null);
const statsColumns = ref<SchemaReadyColumn[]>([]);
const gridColumns = ref<ColumnView[]>([]);
const mode = ref<'stream' | 'frames'>('stream');
const degraded = ref(false);
const notice = ref('');
const version = ref(0);
const endReason = ref<string | null>(null);
const jumpInput = ref('0');
const scrollSpeed = ref(0);
const heartbeatCount = ref(0);
const retainedFrames = ref(0);
const retainedBytes = ref(0);
const metricsView = ref(metrics.snapshot());
const viewport = reactive({ start: 0, end: 20, centerRow: 0 });

let decoder: DecoderClient | null = null;
let streamClient: ArrowStreamClient | null = null;
let generation = 0;
let retried = false;
let lastRowEnd = 0;
let lastCenter = 0;
let lastViewportAt = performance.now();
const inflight = new Set<number>();

const statusText = computed(() => {
  switch (status.value) {
    case 'connecting':
      return '连接中';
    case 'streaming':
      return '流式读取中';
    case 'complete':
      return '已完整接收';
    case 'reconnecting':
      return '断流重连中';
    case 'fallback':
      return '/frames 降级';
    case 'error':
      return '错误';
    default:
      return '空闲';
  }
});

const statusClass = computed(() => `status-${status.value}`);

function messageOf(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

function toColumnView(column: SchemaReadyColumn): ColumnView {
  return {
    name: column.name,
    logicalType: column.logicalType,
    typeMeta: column.typeMeta,
    codec: column.codec,
    values: null,
  };
}

function applySchema(event: SchemaReadyEvent): void {
  const changed = schema.value?.hash !== event.schemaHash;
  if (changed) {
    frameStore.resetForSchema(event.schemaHash);
    frameStore.clearFrames();
    version.value += 1;
  }
  schema.value = {
    hash: event.schemaHash,
    version: event.schemaVersion,
    profile: event.codecProfileVersion,
  };
  statsColumns.value = event.columns;
  gridColumns.value = event.columns.map(toColumnView);
}

function applyFrame(event: FrameDecodedEvent): void {
  const frame: DecodedFrame = {
    frameKey: event.frameKey,
    frameIndex: event.frameIndex,
    rowOffset: event.rowOffset,
    rowCount: event.rowCount,
    byteLength: event.byteLength,
    decodedAt: performance.now(),
    columns: event.columns.map((column) => ({
      name: column.name,
      logicalType: column.logicalType,
      typeMeta: column.typeMeta,
      codec: column.codec,
      values: column.values,
      utf8: column.utf8,
      raw: column.raw,
      validity: column.validity,
    })),
  };
  frameStore.put(frame);
  lastRowEnd = Math.max(lastRowEnd, frame.rowOffset + frame.rowCount);
  if (rowsTotal.value === 0) {
    rowsTotal.value = lastRowEnd;
  }
  metrics.markFirstFrame();
  metrics.recordFrame(
    event.byteLength,
    event.timing.crcMs + event.timing.inflateMs + event.timing.parseMs + event.timing.restoreMs,
  );
  metrics.recordRetained(frameStore.retained, frameStore.retainedBytes);
  retainedFrames.value = frameStore.retained;
  retainedBytes.value = frameStore.retainedBytes;
  metricsView.value = metrics.snapshot();
  if (!schema.value) {
    schema.value = { hash: event.frameKey.split(':')[0], version: 0, profile: 2 };
  }
  version.value += 1;
}

function attachDecoder(client: DecoderClient): void {
  client.setHandlers({
    onSchemaReady: (event) => {
      applySchema(event);
    },
    onFrameDecoded: (event) => {
      applyFrame(event);
    },
    onEnd: (event) => {
      endReason.value = event.reason;
      rowsTotal.value = event.rowsTotal;
      if (mode.value === 'stream') {
        status.value = 'complete';
      }
    },
    onServerError: (event) => {
      notice.value = `服务端 ERROR：${event.code}（${event.message}）`;
      if (mode.value !== 'stream') {
        return;
      }
      if (event.retryable) {
        void reconnectOnce();
      } else {
        void degradeToFrames(`服务端错误 ${event.code}`);
      }
    },
    onError: (event) => {
      notice.value = `解码错误：${event.code}（${event.message}）`;
      if (
        mode.value === 'stream' &&
        (event.code === 'CHECKSUM_MISMATCH' ||
          event.code === 'FRAME_ORDER_VIOLATION' ||
          event.code === 'SCHEMA_HASH_MISMATCH' ||
          event.code === 'PROTOCOL_ERROR')
      ) {
        streamClient?.abort('decode_error');
      }
    },
  });
}

async function loadFrameAt(offset: number): Promise<void> {
  if (!decoder) {
    return;
  }
  const aligned = Math.max(0, Math.floor(offset / frameRows.value) * frameRows.value);
  if (inflight.has(aligned)) {
    return;
  }
  inflight.add(aligned);
  try {
    await fetchFrames(decoder, {
      dataset: DATASET,
      offset: aligned,
      frameRows: frameRows.value,
      schemaHash: schema.value?.hash ?? null,
    });
  } catch (error) {
    notice.value =
      error instanceof StreamHttpError
        ? `加载帧失败：${error.code}（HTTP ${error.status}）`
        : `加载帧失败：${messageOf(error)}`;
  } finally {
    inflight.delete(aligned);
  }
}

async function ensureVisibleFrames(force = false): Promise<void> {
  const rows = [viewport.start, Math.max(viewport.start, viewport.end - 1)];
  for (const row of rows) {
    if (!force && schema.value && frameStore.frameAtRow(row, schema.value.hash)) {
      continue;
    }
    await loadFrameAt(row);
  }
}

async function openStream(from: number, isRetry = false): Promise<void> {
  if (!decoder) {
    return;
  }
  const current = (generation += 1);
  streamClient?.abort('superseded');
  mode.value = 'stream';
  if (!isRetry) {
    status.value = from === 0 ? 'connecting' : 'streaming';
  }
  const client = new ArrowStreamClient(decoder);
  streamClient = client;
  metrics.markStreamStart();
  try {
    await client.open(
      {
        dataset: DATASET,
        from,
        frameRows: frameRows.value,
        cachedSchemaHash: schema.value?.hash ?? null,
        firstFrameTimeoutMs: 5000,
      },
      {
        onMeta: (meta: StreamMeta) => {
          if (current !== generation) {
            return;
          }
          if (meta.rowsTotal > 0) {
            rowsTotal.value = meta.rowsTotal;
          }
          if (status.value === 'connecting') {
            status.value = 'streaming';
          }
        },
        onHeartbeat: () => {
          heartbeatCount.value += 1;
        },
      },
    );
    if (current !== generation) {
      return;
    }
    if (status.value === 'connecting' || status.value === 'streaming' || status.value === 'reconnecting') {
      status.value = 'complete';
    }
  } catch (error) {
    if (current !== generation) {
      return;
    }
    await handleStreamFailure(error);
  }
}

async function handleStreamFailure(error: unknown): Promise<void> {
  if (error instanceof FirstFrameTimeoutError) {
    notice.value = '首帧 5 s 超时';
    await degradeToFrames('首帧超时');
    return;
  }
  if (error instanceof StreamHttpError) {
    notice.value = `开流失败：${error.code}（HTTP ${error.status}）`;
    if (error.status >= 500 || error.code === 'DATASET_UNAVAILABLE') {
      await degradeToFrames(error.code);
    } else {
      status.value = 'error';
    }
    return;
  }
  if (!retried) {
    retried = true;
    status.value = 'reconnecting';
    notice.value = `流中断（${messageOf(error)}），保留 schema 重开一次`;
    const from = Math.max(0, lastRowEnd - frameRows.value);
    await openStream(from, true);
    return;
  }
  await degradeToFrames(messageOf(error));
}

async function reconnectOnce(): Promise<void> {
  if (retried) {
    await degradeToFrames('重连后仍失败');
    return;
  }
  retried = true;
  status.value = 'reconnecting';
  await openStream(Math.max(0, lastRowEnd - frameRows.value), true);
}

async function degradeToFrames(reason: string): Promise<void> {
  generation += 1;
  streamClient?.abort('fallback');
  streamClient = null;
  mode.value = 'frames';
  degraded.value = true;
  status.value = 'fallback';
  notice.value = `已切换到 /frames：${reason}`;
  await ensureVisibleFrames(true);
}

async function restartStream(): Promise<void> {
  generation += 1;
  streamClient?.abort('restart');
  streamClient = null;
  frameStore.clearFrames();
  lastRowEnd = 0;
  retried = false;
  endReason.value = null;
  notice.value = '';
  version.value += 1;
  await openStream(0);
}

async function changeFrameRows(rows: number): Promise<void> {
  if (rows === frameRows.value) {
    return;
  }
  frameRows.value = rows;
  await restartStream();
}

async function jumpTo(target: number): Promise<void> {
  const maxRow = Math.max(0, rowsTotal.value - 1);
  const clamped = Math.min(maxRow, Math.max(0, Math.floor(target)));
  await loadFrameAt(clamped);
  for (let attempt = 0; attempt < 40; attempt += 1) {
    if (schema.value && frameStore.frameAtRow(clamped, schema.value.hash)) {
      break;
    }
    await new Promise((resolve) => setTimeout(resolve, 25));
  }
  gridRef.value?.scrollToRow(clamped);
}

async function jumpToInput(): Promise<void> {
  const target = Number(jumpInput.value);
  if (!Number.isFinite(target)) {
    notice.value = '跳转行号必须是数字';
    return;
  }
  await jumpTo(target);
}

function onViewport(payload: { start: number; end: number; centerRow: number }): void {
  const now = performance.now();
  const rowsPerScreen = Math.max(1, Math.round(700 / ROW_HEIGHT));
  scrollSpeed.value = estimateScreensPerSecond(lastCenter, payload.centerRow, now - lastViewportAt, rowsPerScreen);
  lastCenter = payload.centerRow;
  lastViewportAt = now;
  viewport.start = payload.start;
  viewport.end = payload.end;
  viewport.centerRow = payload.centerRow;
  prefetch.onViewport(payload.centerRow, scrollSpeed.value);
  frameStore.evictOutsideWindow(payload.centerRow);
  metrics.recordRetained(frameStore.retained, frameStore.retainedBytes);
  retainedFrames.value = frameStore.retained;
  retainedBytes.value = frameStore.retainedBytes;
  if (
    mode.value === 'frames' ||
    (mode.value === 'stream' &&
      lastRowEnd > 0 &&
      schema.value !== null &&
      !frameStore.frameAtRow(payload.start, schema.value.hash))
  ) {
    void ensureVisibleFrames();
  }
}

function rowProvider(rowIndex: number): string[] | null {
  const hash = schema.value?.hash;
  if (!hash) {
    return null;
  }
  const frame = frameStore.frameAtRow(rowIndex, hash);
  if (!frame) {
    return null;
  }
  const local = rowIndex - frame.rowOffset;
  return frame.columns.map((column) => formatCell(column, local));
}

onMounted(async () => {
  const capability = detectCapabilities();
  if (!capability.ok) {
    status.value = 'error';
    notice.value = `浏览器能力不足：缺少 ${capability.missing.join('、')}`;
    return;
  }
  const worker = new Worker(new URL('../worker/entry.ts', import.meta.url), { type: 'module' });
  decoder = new DecoderClient(worker);
  attachDecoder(decoder);
  lastViewportAt = performance.now();
  await openStream(0);
});

onBeforeUnmount(() => {
  generation += 1;
  streamClient?.abort('unmount');
  streamClient = null;
  decoder?.terminate();
  decoder = null;
});
</script>

<template>
  <div class="shell">
    <header class="topbar">
      <div class="brand">
        <h1>Speedteam 表格流式浏览</h1>
        <span class="dataset">dataset: <code>{{ DATASET }}</code></span>
      </div>
      <div class="status">
        <span class="pill" :class="statusClass">{{ statusText }}</span>
        <span class="muted">rows_total {{ rowsTotal || '—' }}</span>
        <span v-if="schema" class="muted">hash {{ schema.hash.padStart(16, '0').slice(0, 8) }}</span>
      </div>
    </header>

    <section class="toolbar">
      <div class="group">
        <span class="label">会话帧行数</span>
        <button
          v-for="preset in FRAME_ROW_PRESETS"
          :key="preset"
          class="chip"
          :class="{ active: frameRows === preset }"
          @click="changeFrameRows(preset)"
        >
          {{ preset }}
        </button>
        <span class="muted">首帧固定 1000</span>
      </div>
      <div class="group">
        <span class="label">跳转行</span>
        <input v-model="jumpInput" class="input" inputmode="numeric" @keyup.enter="jumpToInput" />
        <button class="chip" @click="jumpToInput">走 /frames</button>
      </div>
      <div class="group">
        <button class="chip" @click="restartStream">重开流</button>
        <span class="muted">{{ mode === 'stream' ? 'chunked /stream' : '/frames 降级' }}</span>
      </div>
    </section>

    <p v-if="notice" class="notice">{{ notice }}</p>

    <main class="content">
      <div class="grid-area">
        <DataTableGrid
          ref="gridRef"
          :columns="gridColumns"
          :total-rows="rowsTotal"
          :row-height="ROW_HEIGHT"
          :version="version"
          :row-provider="rowProvider"
          @viewport="onViewport"
        />
      </div>
      <TableViewSettings
        :schema="schema"
        :columns="statsColumns"
        :frame-rows="frameRows"
        :rows-total="rowsTotal"
        :mode="mode"
        :degraded="degraded"
      />
    </main>

    <footer class="metrics">
      <span>首帧 {{ metricsView.firstFrameMs === null ? '—' : `${metricsView.firstFrameMs.toFixed(0)} ms` }}</span>
      <span>DATA 帧 {{ metricsView.frames }}</span>
      <span>接收 {{ (metricsView.bytes / 1024).toFixed(1) }} KB</span>
      <span>保留 {{ retainedFrames }} 帧 / {{ (retainedBytes / 1024).toFixed(1) }} KB</span>
      <span>解码 {{ metricsView.lastDecodeMs === null ? '—' : `${metricsView.lastDecodeMs.toFixed(1)} ms` }}</span>
      <span>滚动 {{ scrollSpeed.toFixed(1) }} 屏/s</span>
      <span>心跳 {{ heartbeatCount }}</span>
      <span v-if="endReason">END {{ endReason }}</span>
    </footer>
  </div>
</template>

<style scoped>
.shell {
  display: flex;
  flex-direction: column;
  height: 100vh;
  background: #070d18;
  color: #e2e8f0;
}

.topbar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 12px 18px;
  border-bottom: 1px solid #1e293b;
  background: #0b1220;
}

.brand {
  display: flex;
  align-items: baseline;
  gap: 14px;
}

h1 {
  margin: 0;
  font-size: 17px;
  font-weight: 600;
}

.dataset {
  color: #64748b;
  font-size: 12px;
}

.dataset code {
  color: #7dd3fc;
}

.status {
  display: flex;
  align-items: center;
  gap: 12px;
  font-size: 12px;
}

.pill {
  padding: 3px 10px;
  border-radius: 999px;
  background: #1e293b;
  color: #cbd5e1;
}

.status-streaming {
  background: #052e16;
  color: #86efac;
}

.status-complete {
  background: #172554;
  color: #93c5fd;
}

.status-reconnecting,
.status-connecting {
  background: #422006;
  color: #fbbf24;
}

.status-fallback {
  background: #431407;
  color: #fdba74;
}

.status-error {
  background: #450a0a;
  color: #fca5a5;
}

.toolbar {
  display: flex;
  flex-wrap: wrap;
  gap: 18px;
  padding: 10px 18px;
  border-bottom: 1px solid #1e293b;
  background: #0a111f;
  font-size: 12px;
}

.group {
  display: flex;
  align-items: center;
  gap: 8px;
}

.label,
.muted {
  color: #64748b;
}

.chip {
  padding: 4px 10px;
  border: 1px solid #24324d;
  border-radius: 6px;
  background: #111c33;
  color: #cbd5e1;
  font-size: 12px;
  cursor: pointer;
}

.chip:hover {
  border-color: #3b82f6;
}

.chip.active {
  border-color: #38bdf8;
  background: #0c4a6e;
  color: #e0f2fe;
}

.input {
  width: 96px;
  padding: 4px 8px;
  border: 1px solid #24324d;
  border-radius: 6px;
  background: #0b1220;
  color: #e2e8f0;
  font-size: 12px;
}

.notice {
  margin: 0;
  padding: 8px 18px;
  border-bottom: 1px solid #422006;
  background: #2a1a06;
  color: #fbbf24;
  font-size: 12px;
}

.content {
  display: flex;
  flex: 1;
  min-height: 0;
}

.grid-area {
  flex: 1;
  min-width: 0;
}

.metrics {
  display: flex;
  flex-wrap: wrap;
  gap: 18px;
  padding: 8px 18px;
  border-top: 1px solid #1e293b;
  background: #0b1220;
  color: #64748b;
  font-size: 12px;
  font-variant-numeric: tabular-nums;
}
</style>

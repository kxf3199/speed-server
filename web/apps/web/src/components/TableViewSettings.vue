<script setup lang="ts">
/**
 * 只读 codec 面板（ADR-0001 v1.3.1 §3.10）。
 *
 * 数值唯一来源是 SCHEMA 帧的 stats 段；`stats_len = 0` 显示「未采样」，
 * 不提供每列手选编码。
 */

import { computed } from 'vue';
import type { SchemaReadyColumn } from '@speedteam/protocol-ts';

const props = defineProps<{
  schema: { hash: string; version: number; profile: number } | null;
  columns: SchemaReadyColumn[];
  frameRows: number;
  rowsTotal: number;
  mode: 'stream' | 'frames';
  degraded: boolean;
}>();

const hashShort = computed(() => (props.schema ? props.schema.hash.padStart(16, '0').slice(0, 8) : '—'));

function percent(value: number): string {
  return `${(value * 100).toFixed(2)}%`;
}

function reasonOf(column: SchemaReadyColumn): string {
  const stats = column.stats;
  if (!stats || !column.rule) {
    return '未采样';
  }
  switch (column.rule) {
    case 'r1':
      return `r1 强制：${column.logicalType} → plain`;
    case 'r2':
      return `r2：ndv_ratio ${percent(stats.ndvRatio)} < 50% → dictionary`;
    case 'r3':
      return `r3：monotonic_ratio ${percent(stats.monotonicRatio)} ≥ 95% → delta`;
    default:
      return 'r4：未命中 r2/r3 → plain';
  }
}
</script>

<template>
  <aside class="panel">
    <header class="panel-head">
      <h2>只读 codec 面板</h2>
      <span v-if="degraded" class="badge warn">/frames 降级</span>
      <span v-else class="badge">流式通道</span>
    </header>

    <dl class="facts">
      <div>
        <dt>codec_profile</dt>
        <dd>v{{ schema?.profile ?? '—' }}</dd>
      </div>
      <div>
        <dt>schema_version</dt>
        <dd>{{ schema?.version ?? '—' }}</dd>
      </div>
      <div>
        <dt>schema_hash</dt>
        <dd><code>{{ hashShort }}</code></dd>
      </div>
      <div>
        <dt>会话帧行数</dt>
        <dd>{{ frameRows }}</dd>
      </div>
      <div>
        <dt>首帧行数</dt>
        <dd>1000（不可调）</dd>
      </div>
      <div>
        <dt>rows_total</dt>
        <dd>{{ rowsTotal }}</dd>
      </div>
      <div>
        <dt>数据通道</dt>
        <dd>{{ mode === 'stream' ? '/stream (chunked)' : '/frames（跳转/降级）' }}</dd>
      </div>
    </dl>

    <p v-if="columns.length === 0" class="empty">等待 SCHEMA 帧…</p>

    <table v-else class="columns">
      <thead>
        <tr>
          <th>列</th>
          <th>codec</th>
          <th>rule</th>
          <th>ndv</th>
          <th>mono</th>
          <th>run</th>
          <th>样本</th>
        </tr>
      </thead>
      <tbody>
        <tr v-for="column in columns" :key="column.index">
          <td>
            <span class="name">{{ column.name }}</span>
            <span class="type">{{ column.logicalType }}</span>
          </td>
          <td><span class="badge" :class="`codec-${column.codec}`">{{ column.codec }}</span></td>
          <td>{{ column.rule ?? '—' }}</td>
          <td>{{ column.stats ? percent(column.stats.ndvRatio) : '—' }}</td>
          <td>{{ column.stats ? percent(column.stats.monotonicRatio) : '—' }}</td>
          <td>{{ column.stats ? percent(column.stats.runRatio) : '—' }}</td>
          <td>{{ column.stats?.sampleRows ?? '—' }}</td>
        </tr>
      </tbody>
    </table>

    <ul v-if="columns.length > 0" class="reasons">
      <li v-for="column in columns" :key="`reason-${column.index}`">
        <strong>{{ column.name }}</strong>：{{ reasonOf(column) }}
      </li>
    </ul>

    <p class="hint">
      面板数据只来自 SCHEMA 帧 stats 段，不参与编码决策；`stats_len = 0` 时显示「未采样」，不影响渲染。
    </p>
  </aside>
</template>

<style scoped>
.panel {
  display: flex;
  flex-direction: column;
  gap: 14px;
  padding: 16px;
  overflow: auto;
  background: #0b1220;
  border-left: 1px solid #1e293b;
  color: #cbd5e1;
  font-size: 13px;
}

.panel-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

h2 {
  margin: 0;
  font-size: 15px;
  color: #e2e8f0;
}

.badge {
  display: inline-block;
  padding: 1px 8px;
  border-radius: 999px;
  background: #172554;
  color: #93c5fd;
  font-size: 11px;
}

.badge.warn {
  background: #422006;
  color: #fbbf24;
}

.codec-plain {
  background: #1e293b;
  color: #cbd5e1;
}

.codec-dictionary {
  background: #052e2b;
  color: #5eead4;
}

.codec-delta {
  background: #2e1065;
  color: #c4b5fd;
}

.facts {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 8px 12px;
  margin: 0;
}

.facts div {
  min-width: 0;
}

dt {
  color: #64748b;
  font-size: 11px;
}

dd {
  margin: 2px 0 0;
  color: #e2e8f0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

code {
  color: #7dd3fc;
}

.columns {
  width: 100%;
  border-collapse: collapse;
  font-variant-numeric: tabular-nums;
}

.columns th,
.columns td {
  padding: 6px 4px;
  border-bottom: 1px solid #17233a;
  text-align: left;
  white-space: nowrap;
}

.columns th {
  color: #64748b;
  font-weight: 500;
  font-size: 11px;
}

.name {
  display: block;
  color: #e2e8f0;
}

.type {
  color: #7dd3fc;
  font-size: 11px;
}

.reasons {
  margin: 0;
  padding-left: 16px;
  color: #94a3b8;
  line-height: 1.6;
}

.reasons strong {
  color: #cbd5e1;
}

.hint,
.empty {
  margin: 0;
  color: #64748b;
  font-size: 12px;
  line-height: 1.6;
}
</style>

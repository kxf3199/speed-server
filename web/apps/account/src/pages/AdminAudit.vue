<script setup lang="ts">
import { computed, onMounted, reactive, ref } from 'vue';

import { ApiError, api } from '../api';
import { go } from '../router';
import { toast } from '../store';
import { actionLabel, fmtDT, resultClass, resultText, ACTION_LABEL } from '../ui';

interface AuditRow {
  id: number;
  seq: number;
  occurred_at: string;
  actor_email: string;
  actor_name: string;
  action: string;
  target: string;
  result: string;
  ip: string;
}

interface AuditDetail extends AuditRow {
  detail: unknown;
  reason: string;
  prev_hash: string;
  hash: string;
  actor_id: number | null;
  target_type: string;
  target_id: number | null;
  user_agent: string;
}

const filters = reactive({ action: '', actor: '', range: '' });
const page = ref(1);
const pageSize = 20;
const rows = ref<AuditRow[]>([]);
const total = ref(0);
const loading = ref(true);
const error = ref('');
const expanded = ref<number | null>(null);
const detail = ref<AuditDetail | null>(null);
const detailLoading = ref(false);

const actions = Object.entries(ACTION_LABEL);
const pages = computed(() => Math.max(1, Math.ceil(total.value / pageSize)));

async function load(): Promise<void> {
  loading.value = true;
  error.value = '';
  const params = new URLSearchParams({ page: String(page.value), page_size: String(pageSize) });
  if (filters.action) params.set('action', filters.action);
  if (filters.actor) params.set('actor', filters.actor);
  if (filters.range) params.set('range', filters.range);
  try {
    const data = await api<{ rows: AuditRow[]; total: number }>(`/api/admin/audit?${params.toString()}`);
    rows.value = data.rows;
    total.value = data.total;
  } catch (err) {
    if (err instanceof ApiError && err.status === 401) {
      go('/admin/login');
      return;
    }
    error.value = err instanceof ApiError ? err.message : '加载失败，请重试';
  } finally {
    loading.value = false;
  }
}

onMounted(load);

function applyFilters(): void {
  page.value = 1;
  expanded.value = null;
  detail.value = null;
  load();
}

function reset(): void {
  filters.action = '';
  filters.actor = '';
  filters.range = '';
  applyFilters();
}

function changePage(next: number): void {
  if (next < 1 || next > pages.value) return;
  page.value = next;
  expanded.value = null;
  detail.value = null;
  load();
}

async function toggle(row: AuditRow): Promise<void> {
  if (expanded.value === row.id) {
    expanded.value = null;
    detail.value = null;
    return;
  }
  expanded.value = row.id;
  detail.value = null;
  detailLoading.value = true;
  try {
    detail.value = await api<AuditDetail>(`/api/admin/audit/${row.id}`);
  } catch (err) {
    toast(err instanceof ApiError ? err.message : '详情加载失败', 'danger');
    expanded.value = null;
  } finally {
    detailLoading.value = false;
  }
}
</script>

<template>
  <div class="page-h">
    <div>
      <h2>审计日志</h2>
      <p>记录所有注册、登录与后台管理操作。</p>
    </div>
  </div>

  <div class="notice">
    <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"><circle cx="12" cy="12" r="9" /><path d="M12 16v-4M12 8h.01" /></svg>
    <div>
      审计日志仅追加写入，不提供修改与删除；每条记录含 <code>seq</code>、<code>prev_hash</code>、<code>hash</code>，每日生成 Merkle 根并做 HMAC 锚定，可用 <code>audit verify</code> 校验。在线保留 180 天，归档后总保留 2 年。
    </div>
  </div>

  <div class="toolbar">
    <select v-model="filters.action" class="select" aria-label="动作筛选" @change="applyFilters">
      <option value="">全部动作</option>
      <option v-for="[key, label] in actions" :key="key" :value="key">{{ label }}</option>
    </select>
    <select v-model="filters.actor" class="select" aria-label="操作人筛选" @change="applyFilters">
      <option value="">全部操作人</option>
      <option value="admin@speedteam.dev">陈立（管理员）</option>
      <option value="ops@speedteam.dev">周晓（运营）</option>
    </select>
    <select v-model="filters.range" class="select" aria-label="时间范围" @change="applyFilters">
      <option value="">全部时间</option>
      <option value="1">今天</option>
      <option value="7">近 7 天</option>
      <option value="30">近 30 天</option>
    </select>
    <button class="btn btn-sm" type="button" @click="reset">重置</button>
  </div>

  <div v-if="loading" class="tbl"><div class="empty">正在加载…</div></div>
  <div v-else-if="error" class="tbl">
    <div class="empty">
      <div class="big">{{ error }}</div>
      <button class="btn btn-sm" type="button" @click="load">重试</button>
    </div>
  </div>
  <div v-else-if="!rows.length" class="tbl">
    <div class="empty">
      <div class="big">没有匹配的审计记录</div>
      调整动作或时间范围后再试。
      <br />
      <button class="btn btn-sm" type="button" @click="reset">清空筛选</button>
    </div>
  </div>
  <template v-else>
    <div class="tbl tbl-page">
      <div class="tbl-inner">
        <div class="tbl-head audit-cols">
          <div>时间</div><div>操作人</div><div>动作</div><div>对象</div><div>结果</div><div>来源 IP</div><div></div>
        </div>
        <template v-for="row in rows" :key="row.id">
          <div class="tbl-row audit-cols audit-row" @click="toggle(row)">
            <div class="muted">{{ fmtDT(row.occurred_at) }}</div>
            <div :title="row.actor_email">{{ row.actor_name }}</div>
            <div><span class="badge" :class="`b-${row.result === 'failed' ? 'bad' : row.action.startsWith('admin.user.disable') ? 'bad' : 'warn'}`">{{ actionLabel(row.action) }}</span></div>
            <div :title="row.target" style="overflow: hidden; text-overflow: ellipsis; white-space: nowrap">{{ row.target }}</div>
            <div><span class="badge" :class="resultClass(row.result)">{{ resultText(row.result) }}</span></div>
            <div class="muted">{{ row.ip }}</div>
            <div class="muted" style="text-align: right">{{ expanded === row.id ? '▴' : '▾' }}</div>
          </div>
          <div v-if="expanded === row.id" class="audit-detail">
            <div v-if="detailLoading" class="muted">正在加载详情…</div>
            <div v-else-if="detail" class="code">{{ JSON.stringify({ seq: detail.seq, action: detail.action, actor: detail.actor_email, target: detail.target, result: detail.result, reason: detail.reason, detail: detail.detail }, null, 2) }}</div>
            <div v-if="detail" class="dgrid">
              <div class="hashbox"><b>prev_hash</b>{{ detail.prev_hash }}</div>
              <div class="hashbox"><b>hash</b>{{ detail.hash }}</div>
            </div>
            <p class="hint">哈希链校验：hash = H(prev_hash + 规范化载荷)。界面不提供编辑与删除。</p>
          </div>
        </template>
      </div>
    </div>

    <div class="pager">
      <div>共 {{ total }} 条 · 第 {{ page }} / {{ pages }} 页</div>
      <div class="pager-btns">
        <button class="pg" type="button" :disabled="page <= 1" @click="changePage(page - 1)">上一页</button>
        <button v-for="index in Math.min(5, pages)" :key="index" class="pg" :class="{ on: index === page }" type="button" @click="changePage(index)">{{ index }}</button>
        <button class="pg" type="button" :disabled="page >= pages" @click="changePage(page + 1)">下一页</button>
      </div>
    </div>
  </template>
</template>

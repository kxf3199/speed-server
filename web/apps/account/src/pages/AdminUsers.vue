<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, reactive, ref } from 'vue';

import { ApiError, api, downloadCsv } from '../api';
import BaseModal from '../components/BaseModal.vue';
import UserTableRow from '../components/UserTableRow.vue';
import { go } from '../router';
import { session, toast } from '../store';
import type { UserDetail, UserRow } from '../types';
import { actionLabel, fmtDT, roleClass, ROLE_TEXT, statusClass, STATUS_TEXT } from '../ui';
import {
  isNearEnd,
  VIRTUAL_MAX,
  VIRTUAL_PAGE_SIZE,
  VIRTUAL_ROW_HEIGHT,
  VIRTUAL_VIEWPORT,
  virtualWindow,
} from '../virtual';

const PAGE_SIZE = 25;

const filters = reactive({ q: '', status: '', role: '', range: '' });
const page = ref(1);
const mode = ref<'page' | 'virtual'>('page');
const rows = ref<UserRow[]>([]);
const total = ref(0);
const usersTotal = ref(0);
const loading = ref(true);
const error = ref('');
const selectedIds = ref<number[]>([]);

const vRows = ref<UserRow[]>([]);
const vNextPage = ref(1);
const vLoadingMore = ref(false);
const vExhausted = ref(false);
const vScrollTop = ref(0);
const vtScroll = ref<HTMLElement | null>(null);

const drawerId = ref<number | null>(null);
const drawer = ref<UserDetail | null>(null);
const drawerLoading = ref(false);
const drawerError = ref('');
const roleDraft = ref('user');

type ModalType = 'disable' | 'enable' | 'reset' | 'revoke' | 'role' | 'bulk' | null;
const modal = reactive<{ type: ModalType; status: string; role: string }>({ type: null, status: '', role: '' });
const modalBusy = ref(false);
const lastTarget = ref<UserDetail | null>(null);

const exportOpen = ref(false);
const exportScope = ref<'filtered' | 'all'>('filtered');
const exportFields = ref<string[]>(['id', 'email', 'name', 'status', 'role', 'created_at', 'last_login']);
const exportBusy = ref(false);
const exportError = ref('');
const exportPreview = ref<string[][]>([]);
const exportBlob = ref<Blob | null>(null);
const exportFilename = ref('');
const exportRows = ref(0);

const canWrite = computed(() => session.user?.role === 'admin');
const pages = computed(() => Math.max(1, Math.ceil(total.value / PAGE_SIZE)));
const selectedCount = computed(() => selectedIds.value.length);
const allChecked = computed(() => {
  const source = mode.value === 'page' ? rows.value : vRows.value;
  return source.length > 0 && source.every((user) => selectedIds.value.includes(user.id));
});
const visibleStart = computed(() => virtualWindow(vScrollTop.value, vRows.value.length).start);
const visibleRows = computed(() => {
  const window = virtualWindow(vScrollTop.value, vRows.value.length);
  return vRows.value.slice(window.start, window.start + window.count);
});
const modalTitle = computed(() => {
  switch (modal.type) {
    case 'disable': return '停用该账号？';
    case 'enable': return '恢复该账号？';
    case 'reset': return '发送重置密码邮件？';
    case 'revoke': return '强制下线？';
    case 'role': return '变更角色？';
    case 'bulk': return modal.status === 'disabled' ? '批量停用账号？' : '批量启用账号？';
    default: return '';
  }
});
const modalConfirmText = computed(() => {
  switch (modal.type) {
    case 'disable': return '确认停用';
    case 'enable': return '确认启用';
    case 'reset': return '发送';
    case 'revoke': return '确认下线';
    case 'role': return '确认变更';
    case 'bulk': return '确认执行';
    default: return '确认';
  }
});
const modalDanger = computed(() => modal.type === 'disable' || (modal.type === 'bulk' && modal.status === 'disabled'));
const modalReason = computed(() => modal.type === 'disable' || (modal.type === 'bulk' && modal.status === 'disabled'));

function queryString(size: number, pageNo: number): string {
  const params = new URLSearchParams({ page: String(pageNo), page_size: String(size) });
  if (filters.q.trim()) params.set('q', filters.q.trim());
  if (filters.status) params.set('status', filters.status);
  if (filters.role) params.set('role', filters.role);
  if (filters.range) params.set('range', filters.range);
  return params.toString();
}

async function loadPage(): Promise<void> {
  loading.value = true;
  error.value = '';
  try {
    const data = await api<{ rows: UserRow[]; total: number; users_total: number }>(
      `/api/admin/users?${queryString(PAGE_SIZE, page.value)}`,
    );
    total.value = data.total;
    usersTotal.value = data.users_total;
    if (!data.rows.length && data.total > 0 && page.value > 1) {
      page.value = Math.max(1, Math.ceil(data.total / PAGE_SIZE));
      return loadPage();
    }
    rows.value = data.rows;
  } catch (err) {
    if (err instanceof ApiError && (err.status === 401 || err.status === 403)) {
      toast('无后台访问权限', 'danger');
      go('/admin/login');
      return;
    }
    error.value = err instanceof ApiError ? err.message : '加载失败，请重试';
  } finally {
    loading.value = false;
  }
}

async function loadMoreVirtual(): Promise<void> {
  if (vLoadingMore.value || vExhausted.value) return;
  if (vRows.value.length >= Math.min(VIRTUAL_MAX, total.value)) {
    vExhausted.value = true;
    return;
  }
  vLoadingMore.value = true;
  try {
    const data = await api<{ rows: UserRow[]; total: number; users_total: number }>(
      `/api/admin/users?${queryString(VIRTUAL_PAGE_SIZE, vNextPage.value)}`,
    );
    total.value = data.total;
    usersTotal.value = data.users_total;
    vRows.value = vRows.value.concat(data.rows);
    vNextPage.value += 1;
    if (!data.rows.length || vRows.value.length >= Math.min(VIRTUAL_MAX, data.total)) {
      vExhausted.value = true;
    }
  } catch (err) {
    if (err instanceof ApiError && (err.status === 401 || err.status === 403)) {
      go('/admin/login');
    } else {
      toast('加载失败，点击重试', 'danger');
    }
  } finally {
    vLoadingMore.value = false;
  }
}

async function resetVirtual(): Promise<void> {
  vRows.value = [];
  vNextPage.value = 1;
  vExhausted.value = false;
  vScrollTop.value = 0;
  if (vtScroll.value) vtScroll.value.scrollTop = 0;
  await loadMoreVirtual();
}

async function load(): Promise<void> {
  if (mode.value === 'page') await loadPage();
  else await resetVirtual();
}

function applyFilters(): void {
  page.value = 1;
  selectedIds.value = [];
  load();
}

let searchTimer = 0;
function onSearch(value: string): void {
  window.clearTimeout(searchTimer);
  searchTimer = window.setTimeout(() => {
    filters.q = value;
    applyFilters();
  }, 300);
}

function resetFilters(): void {
  filters.q = '';
  filters.status = '';
  filters.role = '';
  filters.range = '';
  applyFilters();
}

function switchMode(next: 'page' | 'virtual'): void {
  if (mode.value === next) return;
  mode.value = next;
  page.value = 1;
  selectedIds.value = [];
  load();
}

function changePage(next: number): void {
  if (next < 1 || next > pages.value) return;
  page.value = next;
  selectedIds.value = [];
  loadPage();
}

function onVirtualScroll(event: Event): void {
  const el = event.target as HTMLElement;
  vScrollTop.value = el.scrollTop;
  if (isNearEnd(el.scrollTop, el.clientHeight, vRows.value.length)) {
    void loadMoreVirtual();
  }
}

function toggleSelect(id: number): void {
  if (selectedIds.value.includes(id)) {
    selectedIds.value = selectedIds.value.filter((value) => value !== id);
  } else {
    selectedIds.value = [...selectedIds.value, id];
  }
}

function toggleAll(): void {
  const source = mode.value === 'page' ? rows.value : vRows.value;
  if (allChecked.value) {
    const ids = new Set(source.map((user) => user.id));
    selectedIds.value = selectedIds.value.filter((id) => !ids.has(id));
  } else {
    const merged = new Set([...selectedIds.value, ...source.map((user) => user.id)]);
    selectedIds.value = [...merged];
  }
}

function clearSelection(): void {
  selectedIds.value = [];
}

async function openDrawer(id: number): Promise<void> {
  drawerId.value = id;
  drawer.value = null;
  drawerError.value = '';
  drawerLoading.value = true;
  try {
    drawer.value = await api<UserDetail>(`/api/admin/users/${id}`);
    roleDraft.value = drawer.value.role;
  } catch (err) {
    drawerError.value = err instanceof ApiError ? err.message : '加载失败，请重试';
  } finally {
    drawerLoading.value = false;
  }
}

function closeDrawer(): void {
  drawerId.value = null;
  drawer.value = null;
  drawerError.value = '';
}

async function refreshDrawer(): Promise<void> {
  if (drawerId.value) await openDrawer(drawerId.value);
}

function openModal(type: Exclude<ModalType, null>, status = '', role = '', target: UserDetail | null = null): void {
  lastTarget.value = target;
  modal.type = type;
  modal.status = status;
  modal.role = role;
}

function closeModal(): void {
  if (modalBusy.value) return;
  modal.type = null;
  lastTarget.value = null;
}

async function confirmModal(reason: string): Promise<void> {
  modalBusy.value = true;
  try {
    if (modal.type === 'bulk') {
      const data = await api<{ success: number[]; skipped: unknown[]; failed: unknown[] }>('/api/admin/users/bulk-status', {
        method: 'POST',
        body: { ids: selectedIds.value, status: modal.status, reason },
      });
      const parts = [`成功 ${data.success.length} 个`];
      if (data.skipped.length) parts.push(`跳过 ${data.skipped.length} 个`);
      if (data.failed.length) parts.push(`失败 ${data.failed.length} 个`);
      toast(parts.join('，'), data.failed.length ? 'danger' : 'ok');
      clearSelection();
      closeModal();
      await load();
      if (drawerId.value) await refreshDrawer();
      return;
    }
    const target = lastTarget.value ?? drawer.value;
    if (!target) return;
    if (modal.type === 'disable' || modal.type === 'enable') {
      await api(`/api/admin/users/${target.id}/status`, {
        method: 'PATCH',
        body: { status: modal.type === 'disable' ? 'disabled' : 'active', reason },
      });
      toast(modal.type === 'disable' ? '账号已停用' : '账号已启用', 'ok');
    } else if (modal.type === 'reset') {
      await api(`/api/admin/users/${target.id}/password-reset`, { method: 'POST' });
      toast('重置邮件已发送，用户需设置新密码', 'ok');
    } else if (modal.type === 'revoke') {
      const data = await api<{ revoked: number }>(`/api/admin/users/${target.id}/sessions/revoke`, { method: 'POST' });
      toast(data.revoked ? '已强制下线' : '该用户当前没有活跃会话', data.revoked ? 'ok' : 'info');
    } else if (modal.type === 'role') {
      await api(`/api/admin/users/${target.id}/role`, { method: 'PATCH', body: { role: modal.role } });
      toast('角色已更新', 'ok');
    }
    closeModal();
    await load();
    await refreshDrawer();
  } catch (err) {
    toast(err instanceof ApiError ? err.message : '操作失败，请重试', 'danger');
  } finally {
    modalBusy.value = false;
  }
}

function openRoleModal(): void {
  if (!drawer.value) return;
  if (roleDraft.value === drawer.value.role) {
    toast('角色未发生变化', 'info');
    return;
  }
  openModal('role', '', roleDraft.value, drawer.value);
}

function openExport(): void {
  if (!canWrite.value) {
    toast('运营为只读角色，无法导出', 'danger');
    return;
  }
  exportScope.value = 'filtered';
  exportFields.value = ['id', 'email', 'name', 'status', 'role', 'created_at', 'last_login'];
  exportError.value = '';
  exportPreview.value = [];
  exportBlob.value = null;
  exportRows.value = 0;
  exportOpen.value = true;
}

function toggleExportField(field: string): void {
  if (exportFields.value.includes(field)) {
    exportFields.value = exportFields.value.filter((value) => value !== field);
  } else {
    exportFields.value = [...exportFields.value, field];
  }
}

function parseCsvPreview(text: string): string[][] {
  return text
    .split(/\r?\n/)
    .filter((line) => line.length > 0)
    .slice(0, 6)
    .map((line) => line.split(',').map((cell) => cell.replace(/^"|"$/g, '').replace(/""/g, '"')));
}

async function generateExport(): Promise<void> {
  if (!exportFields.value.length) {
    exportError.value = '请至少选择一个字段';
    return;
  }
  exportBusy.value = true;
  exportError.value = '';
  try {
    const body = {
      scope: exportScope.value,
      fields: exportFields.value,
      filters: {
        q: filters.q.trim(),
        status: filters.status,
        role: filters.role,
        range: filters.range ? Number(filters.range) : null,
      },
    };
    const result = await downloadCsv('/api/admin/users/export', body);
    exportBlob.value = result.blob;
    exportFilename.value = result.filename;
    exportRows.value = result.rows;
    exportPreview.value = parseCsvPreview(result.text);
    toast(`已生成 CSV，共 ${result.rows.toLocaleString()} 行`, 'ok');
  } catch (err) {
    if (err instanceof ApiError) {
      exportError.value = err.message;
      toast(err.message, 'danger');
    } else {
      exportError.value = '网络异常，请稍后重试';
    }
  } finally {
    exportBusy.value = false;
  }
}

function downloadGenerated(): void {
  if (!exportBlob.value) return;
  const url = URL.createObjectURL(exportBlob.value);
  const anchor = document.createElement('a');
  anchor.href = url;
  anchor.download = exportFilename.value;
  document.body.appendChild(anchor);
  anchor.click();
  anchor.remove();
  window.setTimeout(() => URL.revokeObjectURL(url), 1500);
}

function onKey(event: KeyboardEvent): void {
  if (event.key !== 'Escape') return;
  if (modal.type) closeModal();
  else if (exportOpen.value) exportOpen.value = false;
  else if (drawerId.value) closeDrawer();
}

onMounted(() => {
  document.addEventListener('keydown', onKey);
  void load();
});

onBeforeUnmount(() => document.removeEventListener('keydown', onKey));

const exportFieldOptions = [
  ['id', '用户 ID'],
  ['email', '邮箱'],
  ['name', '姓名'],
  ['status', '状态'],
  ['role', '角色'],
  ['created_at', '注册时间'],
  ['last_login', '最近登录'],
];

const drawerIsSelf = computed(() => drawer.value?.id === session.user?.id);
</script>

<template>
  <div class="page-h">
    <div>
      <h2>用户管理</h2>
      <p>
        系统共 {{ usersTotal.toLocaleString() }} 位用户 · 当前筛选结果 <b>{{ total.toLocaleString() }}</b> 条
      </p>
    </div>
    <div class="right">
      <button class="btn" type="button" :disabled="!canWrite" :title="canWrite ? '' : '运营为只读角色，无法导出'" @click="openExport">导出</button>
    </div>
  </div>

  <div class="toolbar">
    <div class="grow">
      <div class="search">
        <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><circle cx="11" cy="11" r="7" /><path d="M20 20l-3.5-3.5" /></svg>
        <input class="input" type="search" placeholder="搜索邮箱、姓名或用户 ID" :value="filters.q" @input="onSearch(($event.target as HTMLInputElement).value)" />
      </div>
    </div>
    <select v-model="filters.status" class="select" aria-label="状态筛选" @change="applyFilters">
      <option value="">全部状态</option>
      <option value="active">正常</option>
      <option value="pending">待激活</option>
      <option value="disabled">已停用</option>
    </select>
    <select v-model="filters.role" class="select" aria-label="角色筛选" @change="applyFilters">
      <option value="">全部角色</option>
      <option value="user">普通用户</option>
      <option value="operator">运营（只读）</option>
      <option value="admin">管理员</option>
    </select>
    <select v-model="filters.range" class="select" aria-label="注册时间筛选" @change="applyFilters">
      <option value="">全部时间</option>
      <option value="7">近 7 天</option>
      <option value="30">近 30 天</option>
      <option value="90">近 90 天</option>
      <option value="180">近 180 天</option>
    </select>
    <button class="btn btn-sm" type="button" @click="resetFilters">重置</button>
    <div class="seg2">
      <button type="button" :class="{ on: mode === 'page' }" @click="switchMode('page')">分页</button>
      <button type="button" :class="{ on: mode === 'virtual' }" @click="switchMode('virtual')">虚拟滚动</button>
    </div>
  </div>

  <div v-if="canWrite && selectedCount > 0" class="bulk">
    <span>已选 {{ selectedCount }} 项</span><span class="sp"></span>
    <button class="btn btn-sm btn-danger" type="button" @click="openModal('bulk', 'disabled')">批量禁用</button>
    <button class="btn btn-sm" type="button" @click="openModal('bulk', 'active')">批量启用</button>
    <button class="btn btn-sm" type="button" @click="clearSelection">取消选择</button>
  </div>

  <div v-if="loading" class="tbl"><div class="empty">正在加载…</div></div>
  <div v-else-if="error" class="tbl">
    <div class="empty">
      <div class="big">{{ error }}</div>
      <button class="btn btn-sm" type="button" @click="load">重试</button>
    </div>
  </div>
  <div v-else-if="!total" class="tbl">
    <div class="empty">
      <div class="big">没有匹配的用户</div>
      换个关键词，或清空筛选条件后再试。
      <br />
      <button class="btn btn-sm" type="button" @click="resetFilters">清空筛选</button>
    </div>
  </div>

  <template v-else-if="mode === 'page'">
    <div class="tbl tbl-page">
      <div class="tbl-inner">
        <div class="tbl-head cols" :class="{ 'no-check': !canWrite }">
          <div v-if="canWrite"><input class="cb" type="checkbox" aria-label="全选当前页" :checked="allChecked" @change="toggleAll" /></div>
          <div>用户</div><div>状态</div><div>角色</div><div>注册时间</div><div>最近登录</div><div>操作</div>
        </div>
        <UserTableRow
          v-for="user in rows"
          :key="user.id"
          :user="user"
          :can-write="canWrite"
          :checked="selectedIds.includes(user.id)"
          @toggle="toggleSelect"
          @open="openDrawer"
        />
      </div>
    </div>
    <div class="pager">
      <div>共 {{ total.toLocaleString() }} 条 · 第 {{ page }} / {{ pages }} 页</div>
      <div class="pager-btns">
        <button class="pg" type="button" :disabled="page <= 1" @click="changePage(page - 1)">上一页</button>
        <button
          v-for="index in pages"
          v-show="index >= Math.max(1, page - 2) && index <= Math.min(pages, Math.max(1, page - 2) + 4)"
          :key="index"
          class="pg"
          :class="{ on: index === page }"
          type="button"
          @click="changePage(index)"
        >{{ index }}</button>
        <button class="pg" type="button" :disabled="page >= pages" @click="changePage(page + 1)">下一页</button>
      </div>
    </div>
  </template>

  <div v-else class="tbl">
    <div class="tbl-inner">
      <div class="tbl-head cols" :class="{ 'no-check': !canWrite }">
        <div v-if="canWrite"><input class="cb" type="checkbox" aria-label="全选已加载" :checked="allChecked" @change="toggleAll" /></div>
        <div>用户</div><div>状态</div><div>角色</div><div>注册时间</div><div>最近登录</div><div>操作</div>
      </div>
      <div ref="vtScroll" class="vt-scroll" :style="{ height: `${Math.min(VIRTUAL_VIEWPORT, Math.max(200, vRows.length * VIRTUAL_ROW_HEIGHT))}px` }" @scroll="onVirtualScroll">
        <div class="vt-space" :style="{ height: `${vRows.length * VIRTUAL_ROW_HEIGHT}px` }">
          <UserTableRow
            v-for="(user, index) in visibleRows"
            :key="user.id"
            :user="user"
            :can-write="canWrite"
            :checked="selectedIds.includes(user.id)"
            virtual
            :top="(visibleStart + index) * VIRTUAL_ROW_HEIGHT"
            @toggle="toggleSelect"
            @open="openDrawer"
          />
        </div>
      </div>
      <div class="vt-hint">
        <span>虚拟滚动 · 共 {{ total.toLocaleString() }} 条 · JSON 分页 200 行/页</span>
        <span>
          已加载 {{ Math.min(vRows.length, VIRTUAL_MAX).toLocaleString() }} / {{ Math.min(total, VIRTUAL_MAX).toLocaleString() }} · 渲染 DOM 行 {{ visibleRows.length }}
          <template v-if="vLoadingMore"> · 加载中…</template>
        </span>
      </div>
    </div>
  </div>

  <Teleport to="body">
    <div v-if="drawerId" class="drawer-mask" @click.self="closeDrawer">
      <aside class="drawer" role="dialog" aria-modal="true" aria-label="用户详情">
        <div class="drawer-h">
          <div v-if="drawer" class="u-cell" style="align-items: flex-start">
            <div class="avatar lg">{{ drawer.name.slice(0, 1) }}</div>
            <div class="u-meta">
              <div class="u-name">{{ drawer.name }}</div>
              <div class="u-mail">{{ drawer.email }}</div>
              <div class="drawer-badges">
                <span class="badge" :class="statusClass(drawer.status)">{{ STATUS_TEXT[drawer.status] ?? drawer.status }}</span>
                <span class="badge b-role" :class="roleClass(drawer.role)">{{ ROLE_TEXT[drawer.role] ?? drawer.role }}</span>
                <span class="badge b-off">#{{ drawer.id }}</span>
              </div>
            </div>
          </div>
          <div v-else class="u-name">用户详情</div>
          <button class="icon-btn" type="button" aria-label="关闭" @click="closeDrawer">×</button>
        </div>

        <div class="drawer-b">
          <div v-if="drawerLoading" class="muted">正在加载…</div>
          <div v-else-if="drawerError" class="empty">
            <div class="big">{{ drawerError }}</div>
            <button class="btn btn-sm" type="button" @click="drawerId && openDrawer(drawerId)">重试</button>
          </div>
          <template v-else-if="drawer">
            <section class="sec">
              <h4>基本信息</h4>
              <dl class="kv">
                <dt>用户 ID</dt><dd>{{ drawer.id }}</dd>
                <dt>邮箱</dt><dd>{{ drawer.email }}</dd>
                <dt>姓名</dt><dd>{{ drawer.name }}</dd>
                <dt>状态</dt><dd><span class="badge" :class="statusClass(drawer.status)">{{ STATUS_TEXT[drawer.status] ?? drawer.status }}</span></dd>
                <dt>角色</dt>
                <dd>
                  <template v-if="canWrite && !drawerIsSelf">
                    <select v-model="roleDraft" class="select" style="height: 30px; font-size: 12px">
                      <option value="user">普通用户</option>
                      <option value="operator">运营（只读）</option>
                      <option value="admin">管理员</option>
                    </select>
                    <button class="btn btn-sm" type="button" style="margin-left: 6px" @click="openRoleModal">应用</button>
                  </template>
                  <span v-else class="badge b-role" :class="roleClass(drawer.role)">{{ ROLE_TEXT[drawer.role] ?? drawer.role }}</span>
                </dd>
                <dt>注册时间</dt><dd>{{ fmtDT(drawer.created_at) }}</dd>
                <dt>邮箱验证</dt><dd>{{ drawer.email_verified_at ? fmtDT(drawer.email_verified_at) : '未验证' }}</dd>
                <dt>最近登录</dt><dd>{{ drawer.last_login_at ? fmtDT(drawer.last_login_at) : '—' }}</dd>
              </dl>
            </section>

            <section class="sec">
              <h4>安全状态</h4>
              <dl class="kv">
                <dt>失败次数</dt><dd>{{ drawer.failed_login_count }} / 5</dd>
                <dt>活跃会话</dt><dd>{{ drawer.active_sessions }} 个</dd>
                <dt>密码更新</dt><dd>{{ drawer.password_updated_at ? fmtDT(drawer.password_updated_at) : '—' }}</dd>
                <dt>需重置密码</dt><dd>{{ drawer.require_password_reset ? '是' : '否' }}</dd>
              </dl>
            </section>

            <section class="sec">
              <h4>最近操作</h4>
              <div v-if="drawer.recent_audit.length" class="mini-audit">
                <div v-for="item in drawer.recent_audit" :key="item.seq" class="mini-row">
                  <span class="muted">{{ fmtDT(item.occurred_at) }}</span>
                  <span>{{ actionLabel(item.action) }}</span>
                  <span class="muted">{{ item.actor_name }}</span>
                </div>
              </div>
              <p v-else class="muted" style="font-size: 12px">暂无操作记录</p>
            </section>
          </template>
        </div>

        <div v-if="drawer && !drawerLoading" class="drawer-f">
          <template v-if="canWrite">
            <template v-if="drawerIsSelf">
              <span class="muted">不能停用当前登录账号</span>
            </template>
            <template v-else>
              <button class="btn" :class="drawer.status === 'disabled' ? '' : 'btn-danger'" type="button" @click="openModal(drawer.status === 'disabled' ? 'enable' : 'disable', '', '', drawer)">
                {{ drawer.status === 'disabled' ? '启用账号' : '停用账号' }}
              </button>
              <button class="btn" type="button" @click="openModal('reset', '', '', drawer)">发送重置密码邮件</button>
              <button class="btn" type="button" @click="openModal('revoke', '', '', drawer)">强制下线</button>
            </template>
          </template>
          <span v-else class="muted">只读角色，无操作权限</span>
        </div>
      </aside>
    </div>
  </Teleport>

  <BaseModal
    v-if="modal.type"
    :title="modalTitle"
    :confirm-text="modalConfirmText"
    :danger="modalDanger"
    :reason-required="modalReason"
    reason-label="停用原因"
    :busy="modalBusy"
    @close="closeModal"
    @confirm="confirmModal"
  >
    <template v-if="modal.type === 'disable' && lastTarget">
      <p>你将停用 <b>{{ lastTarget.email }}</b>。该操作会带来以下影响：</p>
      <ul class="impact">
        <li>该用户立即退出所有设备</li>
        <li>无法再登录，登录页提示「账号已停用」</li>
        <li>数据与历史记录保留，可随时恢复</li>
        <li>操作原因将记录到审计日志</li>
      </ul>
    </template>
    <template v-else-if="modal.type === 'enable' && lastTarget">
      <p>将恢复 <b>{{ lastTarget.email }}</b> 的登录能力。</p>
      <ul class="impact">
        <li>该用户可立即登录</li>
        <li>历史数据与角色不变</li>
        <li>本次操作会写入审计日志</li>
      </ul>
    </template>
    <template v-else-if="modal.type === 'reset' && lastTarget">
      <p>将向 <b>{{ lastTarget.email }}</b> 发送一封 30 分钟有效的重置链接。</p>
      <ul class="impact">
        <li>确认后其<strong>全部会话立即失效</strong></li>
        <li>在完成重置前，原密码不可用于登录</li>
        <li>操作会写入审计日志</li>
      </ul>
    </template>
    <template v-else-if="modal.type === 'revoke' && lastTarget">
      <p>将撤销 <b>{{ lastTarget.email }}</b> 的全部登录会话（当前 {{ lastTarget.active_sessions }} 个）。</p>
      <ul class="impact">
        <li>该用户的所有设备需要重新登录</li>
        <li>不会修改其密码</li>
        <li>操作会写入审计日志</li>
      </ul>
    </template>
    <template v-else-if="modal.type === 'role' && lastTarget">
      <p>将 <b>{{ lastTarget.email }}</b> 的角色从「{{ ROLE_TEXT[lastTarget.role] }}」变更为「{{ ROLE_TEXT[modal.role] }}」。</p>
      <ul class="impact">
        <li>管理员可执行全部后台操作</li>
        <li>运营仅可查看，不能修改数据</li>
        <li>角色变化即时生效并写入审计日志</li>
      </ul>
    </template>
    <template v-else-if="modal.type === 'bulk'">
      <p>将{{ modal.status === 'disabled' ? '停用' : '启用' }} <b>{{ selectedCount }}</b> 个账号。</p>
      <ul class="impact">
        <li v-if="modal.status === 'disabled'">这些用户立即退出所有设备</li>
        <li v-if="modal.status === 'disabled'">无法登录，数据与历史记录保留</li>
        <li v-else>这些用户可立即恢复登录</li>
        <li>每个账号的处理结果会逐条写入审计日志</li>
      </ul>
    </template>
  </BaseModal>

  <Teleport to="body">
    <div v-if="exportOpen" class="modal-mask" @click.self="exportOpen = false">
      <div class="modal" role="dialog" aria-modal="true" aria-label="导出用户数据">
        <div class="modal-h">
          <h3>导出用户数据</h3>
          <button class="icon-btn" type="button" aria-label="关闭" @click="exportOpen = false">×</button>
        </div>
        <div class="modal-b">
          <p>导出为 CSV（UTF-8 带 BOM），单次最多 50,000 行；导出动作会记录到审计日志。</p>
          <div style="margin-top: 12px">
            <div class="lab" style="font-size: 12.5px; font-weight: 600; color: #344054">范围</div>
            <label class="radio-row"><input v-model="exportScope" type="radio" value="filtered" /> 当前筛选结果（{{ total.toLocaleString() }} 条）</label>
            <label class="radio-row"><input v-model="exportScope" type="radio" value="all" /> 全部用户（{{ usersTotal.toLocaleString() }} 条）</label>
          </div>
          <div style="margin-top: 14px">
            <div class="lab" style="font-size: 12.5px; font-weight: 600; color: #344054">字段</div>
            <div class="fields">
              <label v-for="[key, label] in exportFieldOptions" :key="key">
                <input type="checkbox" :checked="exportFields.includes(key)" @change="toggleExportField(key)" /> {{ label }}
              </label>
            </div>
          </div>
          <p class="hint">不包含密码哈希、令牌等敏感字段。</p>
          <div v-if="exportError" class="alert alert-error show">{{ exportError }}</div>
          <div v-if="exportPreview.length" class="csv-preview">
            <table>
              <thead><tr><th v-for="(cell, index) in exportPreview[0]" :key="index">{{ cell }}</th></tr></thead>
              <tbody>
                <tr v-for="(line, rowIndex) in exportPreview.slice(1)" :key="rowIndex">
                  <td v-for="(cell, cellIndex) in line" :key="cellIndex">{{ cell }}</td>
                </tr>
              </tbody>
            </table>
          </div>
          <button v-if="exportBlob" class="btn btn-primary btn-block" type="button" @click="downloadGenerated">
            下载 CSV（{{ exportRows.toLocaleString() }} 行）
          </button>
        </div>
        <div class="modal-f">
          <button class="btn" type="button" @click="exportOpen = false">关闭</button>
          <button class="btn btn-primary" type="button" :disabled="exportBusy" @click="generateExport">
            {{ exportBusy ? '生成中…' : exportBlob ? '重新生成' : '生成并下载' }}
          </button>
        </div>
      </div>
    </div>
  </Teleport>
</template>

<script setup lang="ts">
import { onMounted } from 'vue';

import { api } from '../api';
import { go } from '../router';
import { clearSession, refreshMe, session, toast } from '../store';
import { roleClass, ROLE_TEXT } from '../ui';

defineProps<{ active: string; crumb: string }>();

onMounted(async () => {
  if (!session.loaded) await refreshMe();
  if (!session.user || !['admin', 'operator'].includes(session.user.role)) {
    toast('无后台访问权限', 'danger');
    go('/admin/login');
  }
});

async function logout(): Promise<void> {
  try {
    await api('/api/auth/logout', { method: 'POST' });
  } catch {
    /* 接口失败也清除本地会话 */
  }
  clearSession();
  toast('已退出登录', 'info');
  go('/admin/login');
}
</script>

<template>
  <div class="admin">
    <aside class="a-side">
      <div class="a-brand"><span class="brand-mark">s</span><span>speedteam 后台</span></div>
      <nav class="a-nav">
        <a href="#/admin/users" :class="{ on: active === 'users' }">
          <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M16 21v-2a4 4 0 0 0-4-4H6a4 4 0 0 0-4 4v2" /><circle cx="9" cy="7" r="4" /><path d="M22 21v-2a4 4 0 0 0-3-3.87" /><path d="M16 3.13a4 4 0 0 1 0 7.75" /></svg>
          <span>用户管理</span>
        </a>
        <a href="#/admin/roles" :class="{ on: active === 'roles' }">
          <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10z" /></svg>
          <span>角色与权限</span>
        </a>
        <a href="#/admin/audit" :class="{ on: active === 'audit' }">
          <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M8 6h13M8 12h13M8 18h13M3 6h.01M3 12h.01M3 18h.01" /></svg>
          <span>审计日志</span>
        </a>
      </nav>
      <div class="a-side-foot">
        <div>审计日志仅追加写入</div>
        <div>保留 180 天 · 月分区</div>
      </div>
    </aside>
    <div class="a-main">
      <header class="a-top">
        <div class="a-crumb">管理后台 / <b>{{ crumb }}</b></div>
        <div class="a-top-r">
          <span v-if="session.user" class="badge b-role" :class="roleClass(session.user.role)">
            {{ ROLE_TEXT[session.user.role] ?? session.user.role }}
          </span>
          <span class="who-name">{{ session.user?.name ?? '—' }}</span>
          <button class="btn btn-sm" type="button" @click="logout">退出</button>
        </div>
      </header>
      <div class="a-body">
        <slot />
      </div>
    </div>
  </div>
</template>

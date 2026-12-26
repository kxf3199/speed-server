<script setup lang="ts">
import { onMounted, ref } from 'vue';

import { ApiError, api } from '../api';
import { go } from '../router';
import { toast } from '../store';

interface RoleCard {
  key: string;
  label: string;
  members: number;
}

interface MatrixRow {
  permission: string;
  label: string;
  tone: string;
  admin: boolean;
  operator: boolean;
}

const roles = ref<RoleCard[]>([]);
const matrix = ref<MatrixRow[]>([]);
const loading = ref(true);
const error = ref('');

async function load(): Promise<void> {
  loading.value = true;
  error.value = '';
  try {
    const data = await api<{ roles: RoleCard[]; matrix: MatrixRow[] }>('/api/admin/roles');
    roles.value = data.roles;
    matrix.value = data.matrix;
  } catch (err) {
    if (err instanceof ApiError && err.status === 401) {
      go('/admin/login');
      return;
    }
    error.value = err instanceof ApiError ? err.message : '加载失败，请重试';
    toast(error.value, 'danger');
  } finally {
    loading.value = false;
  }
}

onMounted(load);
</script>

<template>
  <div class="page-h">
    <div>
      <h2>角色与权限</h2>
      <p>首期固定两个后台角色，不支持自定义权限编辑。</p>
    </div>
  </div>

  <div v-if="loading" class="tbl"><div class="empty">正在加载…</div></div>
  <div v-else-if="error" class="tbl">
    <div class="empty">
      <div class="big">{{ error }}</div>
      <button class="btn btn-sm" type="button" @click="load">重试</button>
    </div>
  </div>
  <template v-else>
    <div class="role-grid">
      <div v-for="role in roles" :key="role.key" class="role-card">
        <div class="rt">
          <h3>{{ role.label }}</h3>
          <span class="badge b-role" :class="role.key === 'admin' ? 'is-admin' : 'is-op'">{{ role.key }}</span>
        </div>
        <p class="desc">
          {{ role.key === 'admin'
            ? '可读可写：管理用户状态、角色、重置密码、强制下线，并可导出数据。'
            : '仅可查看用户列表与详情、角色矩阵、审计日志；不能修改任何数据或导出。' }}
        </p>
        <div class="num">{{ role.members }}<span>名成员</span></div>
      </div>
    </div>

    <table class="matrix">
      <thead>
        <tr><th>权限点</th><th class="c">管理员</th><th class="c">运营（只读）</th></tr>
      </thead>
      <tbody>
        <tr v-for="row in matrix" :key="row.permission">
          <td>{{ row.label }}</td>
          <td class="c" :class="row.admin ? 'yes' : 'no'">{{ row.admin ? '✓' : '—' }}</td>
          <td class="c" :class="row.operator ? 'yes' : 'no'">{{ row.operator ? '✓' : '—' }}</td>
        </tr>
      </tbody>
    </table>

    <p class="note">
      <b>说明：</b>自定义角色与数据范围（按部门/租户）为后置能力，需要先定义权限点与数据范围模型。当前实现中，运营的写操作按钮不可见，且后端接口返回 403。
    </p>
  </template>
</template>

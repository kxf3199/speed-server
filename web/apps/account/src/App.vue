<script setup lang="ts">
import { computed } from 'vue';

import AdminShell from './components/AdminShell.vue';
import SiteShell from './components/SiteShell.vue';
import ToastHost from './components/ToastHost.vue';
import { pathOnly, route } from './router';
import Account from './pages/Account.vue';
import Activate from './pages/Activate.vue';
import AdminAudit from './pages/AdminAudit.vue';
import AdminLogin from './pages/AdminLogin.vue';
import AdminRoles from './pages/AdminRoles.vue';
import AdminUsers from './pages/AdminUsers.vue';
import CheckEmail from './pages/CheckEmail.vue';
import Forgot from './pages/Forgot.vue';
import Login from './pages/Login.vue';
import Register from './pages/Register.vue';
import ResetPassword from './pages/ResetPassword.vue';

const path = computed(() => pathOnly(route.path));

const page = computed(() => {
  if (path.value === '/register') return Register;
  if (path.value === '/register/done') return CheckEmail;
  if (path.value.startsWith('/activate/')) return Activate;
  if (path.value === '/login') return Login;
  if (path.value === '/forgot-password') return Forgot;
  if (path.value.startsWith('/reset-password/')) return ResetPassword;
  if (path.value === '/account') return Account;
  if (path.value === '/admin/login') return AdminLogin;
  if (path.value === '/admin/users') return AdminUsers;
  if (path.value === '/admin/roles') return AdminRoles;
  if (path.value === '/admin/audit') return AdminAudit;
  return Register;
});

const isAdmin = computed(() => path.value.startsWith('/admin') && path.value !== '/admin/login');

const active = computed(() => {
  if (path.value === '/admin/roles') return 'roles';
  if (path.value === '/admin/audit') return 'audit';
  return 'users';
});

const crumb = computed(() => {
  if (path.value === '/admin/roles') return '角色与权限';
  if (path.value === '/admin/audit') return '审计日志';
  return '用户管理';
});
</script>

<template>
  <AdminShell v-if="isAdmin" :active="active" :crumb="crumb">
    <component :is="page" />
  </AdminShell>
  <SiteShell v-else>
    <component :is="page" :key="route.path" />
  </SiteShell>
  <ToastHost />
</template>

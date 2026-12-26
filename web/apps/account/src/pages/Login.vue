<script setup lang="ts">
import { computed, onMounted, reactive, ref } from 'vue';

import { ApiError, api } from '../api';
import { go, queryParam, route } from '../router';
import { session, toast } from '../store';
import type { SessionUser } from '../store';
import { normalizeEmail, validateEmail } from '../validation';

const form = reactive({ email: queryParam(route.path, 'email') || sessionStorage.getItem('pending_email') || '', password: '' });
const errors = reactive({ email: '', password: '' });
const alert = ref('');
const alertLink = ref('');
const busy = ref(false);
const showPassword = ref(false);
const demoOpen = ref(false);
const isDev = import.meta.env.DEV;

const demoAccounts = [
  ['普通用户', 'demo@speedteam.dev', 'Speed@2024'],
  ['待激活账号', 'pending@speedteam.dev', 'Speed@2024'],
  ['已停用账号', 'disabled@speedteam.dev', 'Speed@2024'],
  ['管理员', 'admin@speedteam.dev', 'Admin@2024'],
  ['运营（只读）', 'ops@speedteam.dev', 'Ops@2024'],
];

const disabledHint = computed(() => (alert.value ? 'show' : ''));

onMounted(() => {
  sessionStorage.removeItem('pending_email');
});

function fill(email: string, password: string): void {
  form.email = email;
  form.password = password;
  alert.value = '';
}

async function submit(): Promise<void> {
  alert.value = '';
  alertLink.value = '';
  errors.email = validateEmail(form.email);
  errors.password = form.password ? '' : '请输入密码';
  if (errors.email) return;
  if (errors.password) return;
  busy.value = true;
  const email = normalizeEmail(form.email);
  try {
    const data = await api<{ user: SessionUser; session: { scope: string } }>('/api/auth/login', {
      method: 'POST',
      body: { email, password: form.password, scope: 'site' },
    });
    session.user = data.user;
    session.loaded = true;
    toast('登录成功', 'ok');
    if (data.user.role === 'user') go('/account');
    else go('/admin/users');
  } catch (err) {
    if (err instanceof ApiError) {
      if (err.code === 'EMAIL_NOT_VERIFIED') {
        alert.value = '邮箱尚未激活，请查收激活邮件。';
        alertLink.value = `/register/done?email=${encodeURIComponent(email)}`;
      } else if (err.code === 'ACCOUNT_DISABLED') {
        alert.value = '账号已停用，请联系管理员。';
      } else if (err.code === 'PASSWORD_RESET_REQUIRED') {
        alert.value = '该账号需要重置密码，请使用邮件中的链接设置新密码。';
        alertLink.value = '/forgot-password';
      } else if (err.code === 'LOCKED') {
        alert.value = '尝试次数过多，请 15 分钟后再试，或重置密码。';
        alertLink.value = '/forgot-password';
      } else if (err.status === 401) {
        alert.value = '邮箱或密码不正确。';
      } else if (err.status === 429) {
        alert.value = '操作过于频繁，请稍后再试。';
      } else {
        alert.value = err.message;
      }
    } else {
      alert.value = '网络异常，请稍后重试。';
    }
  } finally {
    busy.value = false;
  }
}
</script>

<template>
  <div class="card">
    <h1>登录</h1>
    <p class="sub">使用注册邮箱登录 speedteam。</p>
    <div class="alert alert-error" :class="disabledHint">
      <b>{{ alert }}</b>
      <a v-if="alertLink" class="btn btn-sm" :href="`#${alertLink}`" style="display: block; width: fit-content">继续</a>
    </div>
    <form novalidate @submit.prevent="submit">
      <div class="field">
        <label for="login-email">邮箱</label>
        <input
          id="login-email"
          v-model="form.email"
          class="input"
          :class="{ invalid: !!errors.email }"
          type="email"
          autocomplete="email"
          placeholder="name@example.com"
          @input="errors.email = ''"
        />
        <p class="err" :class="{ show: !!errors.email }">{{ errors.email }}</p>
      </div>
      <div class="field">
        <label for="login-pwd">密码</label>
        <div class="pw-wrap">
          <input
            id="login-pwd"
            v-model="form.password"
            class="input"
            :class="{ invalid: !!errors.password }"
            :type="showPassword ? 'text' : 'password'"
            autocomplete="current-password"
            placeholder="请输入密码"
            @input="errors.password = ''"
          />
          <button class="pw-toggle" type="button" @click="showPassword = !showPassword">
            {{ showPassword ? '隐藏' : '显示' }}
          </button>
        </div>
        <p class="err" :class="{ show: !!errors.password }">{{ errors.password }}</p>
      </div>
      <div class="row-between">
        <label class="check" title="P1 能力，首期不启用">
          <input type="checkbox" disabled />
          记住我（30 天）
        </label>
        <a href="#/forgot-password">忘记密码？</a>
      </div>
      <button class="btn btn-primary btn-block" type="submit" :disabled="busy">
        {{ busy ? '登录中…' : '登录' }}
      </button>
    </form>
    <p class="switch-line">
      还没有账号？<a href="#/register">注册</a> · <a href="#/admin/login">管理后台登录</a>
    </p>
    <details v-if="isDev" class="demo-box" :open="demoOpen" @toggle="demoOpen = ($event.target as HTMLDetailsElement).open">
      <summary>演示账号（可一键填入）</summary>
      <div v-for="account in demoAccounts" :key="account[1]" class="demo-row">
        <span>{{ account[0] }} · <code>{{ account[1] }}</code> / <code>{{ account[2] }}</code></span>
        <button class="btn btn-sm" type="button" @click="fill(account[1], account[2])">填入</button>
      </div>
    </details>
  </div>
</template>

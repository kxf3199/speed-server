<script setup lang="ts">
import { reactive, ref } from 'vue';

import { ApiError, api } from '../api';
import { go } from '../router';
import { session, toast } from '../store';
import type { SessionUser } from '../store';
import { normalizeEmail, validateEmail } from '../validation';

const form = reactive({ email: sessionStorage.getItem('prefill_email') ?? '', password: '' });
const errors = reactive({ email: '', password: '' });
const alert = ref('');
const busy = ref(false);
const showPassword = ref(false);
const isDev = import.meta.env.DEV;

const demoAccounts = [
  ['管理员', 'admin@speedteam.dev', 'Admin@2024'],
  ['运营（只读）', 'ops@speedteam.dev', 'Ops@2024'],
  ['普通用户（应被拒绝）', 'demo@speedteam.dev', 'Speed@2024'],
];

function fill(email: string, password: string): void {
  form.email = email;
  form.password = password;
  alert.value = '';
}

async function submit(): Promise<void> {
  alert.value = '';
  errors.email = validateEmail(form.email);
  errors.password = form.password ? '' : '请输入密码';
  if (errors.email || errors.password) return;
  busy.value = true;
  const email = normalizeEmail(form.email);
  try {
    const data = await api<{ user: SessionUser }>('/api/auth/login', {
      method: 'POST',
      body: { email, password: form.password, scope: 'admin' },
    });
    session.user = data.user;
    session.loaded = true;
    toast('已进入管理后台', 'ok');
    go('/admin/users');
  } catch (err) {
    if (err instanceof ApiError) {
      if (err.code === 'FORBIDDEN_ROLE') {
        alert.value = '无后台访问权限。该账号为普通用户，无法登录管理后台。';
      } else if (err.code === 'EMAIL_NOT_VERIFIED') {
        alert.value = '邮箱尚未激活，请查收激活邮件。';
      } else if (err.code === 'ACCOUNT_DISABLED') {
        alert.value = '账号已停用，请联系管理员。';
      } else if (err.code === 'LOCKED') {
        alert.value = '尝试次数过多，请 15 分钟后再试，或重置密码。';
      } else if (err.status === 401) {
        alert.value = '邮箱或密码不正确。';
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
    <h1>管理后台</h1>
    <p class="sub">仅限管理员与运营登录。运营为只读角色，不能修改任何数据。</p>
    <div class="alert alert-error" :class="{ show: !!alert }"><b>{{ alert }}</b></div>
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
      <button class="btn btn-primary btn-block" type="submit" :disabled="busy">
        {{ busy ? '登录中…' : '登录后台' }}
      </button>
    </form>
    <p class="switch-line"><a href="#/login">返回站点登录</a> · <a href="#/register">注册站点</a></p>
    <details v-if="isDev" class="demo-box">
      <summary>演示账号（可一键填入）</summary>
      <div v-for="account in demoAccounts" :key="account[1]" class="demo-row">
        <span>{{ account[0] }} · <code>{{ account[1] }}</code> / <code>{{ account[2] }}</code></span>
        <button class="btn btn-sm" type="button" @click="fill(account[1], account[2])">填入</button>
      </div>
    </details>
  </div>
</template>

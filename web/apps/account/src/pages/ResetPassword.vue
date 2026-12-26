<script setup lang="ts">
import { computed, reactive, ref } from 'vue';

import { ApiError, api } from '../api';
import { go, pathOnly, route } from '../router';
import { toast } from '../store';
import { passwordLevel, validatePassword } from '../validation';

const token = computed(() => pathOnly(route.path).split('/')[2] ?? '');
const form = reactive({ password: '', password2: '' });
const errors = reactive({ password: '', password2: '' });
const alert = ref('');
const busy = ref(false);
const expired = ref(false);
const showPassword = ref(false);
const level = computed(() => passwordLevel(form.password));

async function submit(): Promise<void> {
  alert.value = '';
  errors.password = validatePassword(form.password, '');
  errors.password2 = !form.password2
    ? '请再次输入新密码'
    : form.password2 !== form.password
      ? '两次输入的密码不一致'
      : '';
  if (errors.password || errors.password2) return;
  busy.value = true;
  try {
    const data = await api<{ email: string }>('/api/auth/password/reset', {
      method: 'POST',
      body: { token: token.value, password: form.password },
    });
    sessionStorage.setItem('prefill_email', data.email);
    toast('密码已重置，其他设备已退出登录', 'ok');
    go(`/login?email=${encodeURIComponent(data.email)}`);
  } catch (err) {
    if (err instanceof ApiError) {
      if (err.status === 410) {
        expired.value = true;
      } else if (err.fields.password) {
        errors.password = err.fields.password;
      } else {
        alert.value = err.message;
      }
    } else {
      alert.value = '网络异常，请稍后重试';
    }
  } finally {
    busy.value = false;
  }
}
</script>

<template>
  <div class="card">
    <template v-if="expired">
      <div class="status-ico status-warn">!</div>
      <h1>重置链接已过期</h1>
      <p class="sub">重置密码链接有效期为 30 分钟，且仅可使用一次。请重新发起找回密码。</p>
      <button class="btn btn-primary btn-block" type="button" @click="go('/forgot-password')">重新发送重置邮件</button>
      <p class="switch-line"><a href="#/login">返回登录</a></p>
    </template>

    <template v-else>
      <h1>设置新密码</h1>
      <p class="sub">设置后，其他设备上的登录状态将失效。</p>
      <div class="alert alert-error" :class="{ show: !!alert }">{{ alert }}</div>
      <form novalidate @submit.prevent="submit">
        <div class="field">
          <label for="reset-pwd">新密码</label>
          <div class="pw-wrap">
            <input
              id="reset-pwd"
              v-model="form.password"
              class="input"
              :class="{ invalid: !!errors.password }"
              :type="showPassword ? 'text' : 'password'"
              autocomplete="new-password"
              placeholder="至少 8 位，含字母与数字"
              @input="errors.password = ''"
            />
            <button class="pw-toggle" type="button" @click="showPassword = !showPassword">
              {{ showPassword ? '隐藏' : '显示' }}
            </button>
          </div>
          <div class="strength">
            <i v-for="index in 3" :key="index" :class="index <= level ? `on${level}` : ''"></i>
          </div>
          <p class="hint">至少 8 位，需同时包含字母和数字。</p>
          <p class="err" :class="{ show: !!errors.password }">{{ errors.password }}</p>
        </div>
        <div class="field">
          <label for="reset-pwd2">确认新密码</label>
          <input
            id="reset-pwd2"
            v-model="form.password2"
            class="input"
            :class="{ invalid: !!errors.password2 }"
            type="password"
            autocomplete="new-password"
            placeholder="再次输入新密码"
            @input="errors.password2 = form.password2 && form.password2 !== form.password ? '两次输入的密码不一致' : ''"
          />
          <p class="err" :class="{ show: !!errors.password2 }">{{ errors.password2 }}</p>
        </div>
        <button class="btn btn-primary btn-block" type="submit" :disabled="busy">
          {{ busy ? '保存中…' : '保存并登录' }}
        </button>
      </form>
      <p class="switch-line"><a href="#/login">返回登录</a></p>
    </template>
  </div>
</template>

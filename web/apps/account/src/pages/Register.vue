<script setup lang="ts">
import { computed, reactive, ref } from 'vue';

import { ApiError, api } from '../api';
import { go } from '../router';
import { normalizeEmail, passwordLevel, validateEmail, validatePassword } from '../validation';

const form = reactive({ email: '', password: '', password2: '', agree: false });
const errors = reactive({ email: '', password: '', password2: '', agree: '' });
const alert = ref('');
const busy = ref(false);
const showPassword = ref(false);

const level = computed(() => passwordLevel(form.password));

function clearError(field: keyof typeof errors): void {
  errors[field] = '';
}

async function submit(): Promise<void> {
  alert.value = '';
  const email = normalizeEmail(form.email);
  errors.email = validateEmail(email);
  errors.password = validatePassword(form.password, email);
  errors.password2 = !form.password2
    ? '请再次输入密码'
    : form.password2 !== form.password
      ? '两次输入的密码不一致'
      : '';
  errors.agree = form.agree ? '' : '请先阅读并同意服务条款';

  const first = (['email', 'password', 'password2', 'agree'] as const).find((key) => errors[key]);
  if (first) {
    const id = first === 'email' ? 'reg-email' : first === 'password' ? 'reg-pwd' : first === 'password2' ? 'reg-pwd2' : 'reg-agree';
    document.getElementById(id)?.focus();
    return;
  }

  busy.value = true;
  try {
    await api('/api/auth/register', {
      method: 'POST',
      body: { email, password: form.password },
    });
    sessionStorage.setItem('pending_email', email);
    go(`/register/done?email=${encodeURIComponent(email)}`);
  } catch (err) {
    if (err instanceof ApiError) {
      if (err.status === 409 || err.code === 'EMAIL_TAKEN') {
        errors.email = '该邮箱已注册，可直接登录';
        alert.value = '该邮箱已注册。可直接登录，或使用「忘记密码」重置。';
      } else if (err.status === 422) {
        if (err.fields.email) errors.email = err.fields.email;
        if (err.fields.password) errors.password = err.fields.password;
        alert.value = err.fields.email || err.fields.password ? '' : err.message;
      } else if (err.status === 429) {
        alert.value = '操作过于频繁，请 1 分钟后再试';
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
    <h1>创建账号</h1>
    <p class="sub">使用邮箱注册，我们会发送一封激活邮件。</p>
    <div class="alert alert-error" :class="{ show: !!alert }">{{ alert }}</div>
    <form novalidate @submit.prevent="submit">
      <div class="field">
        <label for="reg-email">邮箱</label>
        <input
          id="reg-email"
          v-model="form.email"
          class="input"
          :class="{ invalid: !!errors.email }"
          type="email"
          autocomplete="email"
          placeholder="name@example.com"
          @blur="errors.email = validateEmail(form.email)"
          @input="clearError('email')"
        />
        <p class="err" :class="{ show: !!errors.email }">{{ errors.email }}</p>
      </div>
      <div class="field">
        <label for="reg-pwd">密码</label>
        <div class="pw-wrap">
          <input
            id="reg-pwd"
            v-model="form.password"
            class="input"
            :class="{ invalid: !!errors.password }"
            :type="showPassword ? 'text' : 'password'"
            autocomplete="new-password"
            placeholder="至少 8 位，含字母与数字"
            @blur="errors.password = validatePassword(form.password, form.email)"
            @input="clearError('password')"
          />
          <button class="pw-toggle" type="button" @click="showPassword = !showPassword">
            {{ showPassword ? '隐藏' : '显示' }}
          </button>
        </div>
        <div class="strength">
          <i v-for="index in 3" :key="index" :class="index <= level ? `on${level}` : ''"></i>
        </div>
        <p class="hint">至少 8 位，需同时包含字母和数字；不要使用邮箱中的名字。</p>
        <p class="err" :class="{ show: !!errors.password }">{{ errors.password }}</p>
      </div>
      <div class="field">
        <label for="reg-pwd2">确认密码</label>
        <input
          id="reg-pwd2"
          v-model="form.password2"
          class="input"
          :class="{ invalid: !!errors.password2 }"
          type="password"
          autocomplete="new-password"
          placeholder="再次输入密码"
          @input="errors.password2 = form.password2 && form.password2 !== form.password ? '两次输入的密码不一致' : ''"
        />
        <p class="err" :class="{ show: !!errors.password2 }">{{ errors.password2 }}</p>
      </div>
      <label class="check" :class="{ 'invalid-check': !!errors.agree }">
        <input id="reg-agree" v-model="form.agree" type="checkbox" @change="clearError('agree')" />
        <span>
          我已阅读并同意
          <span class="fake-link" title="首期为占位链接">《服务条款》</span>
          与
          <span class="fake-link" title="首期为占位链接">《隐私政策》</span>
        </span>
      </label>
      <p class="err" :class="{ show: !!errors.agree }">{{ errors.agree }}</p>
      <button class="btn btn-primary btn-block" type="submit" :disabled="busy">
        {{ busy ? '创建中…' : '创建账号' }}
      </button>
    </form>
    <p class="switch-line">已有账号？<a href="#/login">登录</a></p>
  </div>
</template>

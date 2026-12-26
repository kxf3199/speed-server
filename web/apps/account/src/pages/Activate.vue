<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from 'vue';

import { ApiError, api } from '../api';
import DevPanel from '../components/DevPanel.vue';
import { go, pathOnly, route } from '../router';
import { toast } from '../store';
import { normalizeEmail, validateEmail } from '../validation';

type State = 'loading' | 'ok' | 'already' | 'expired' | 'invalid' | 'failed';

const token = computed(() => pathOnly(route.path).split('/')[2] ?? '');
const state = ref<State>('loading');
const email = ref(sessionStorage.getItem('pending_email') ?? '');
const inputEmail = ref(email.value);
const emailError = ref('');
const cooldown = ref(0);
const resendBusy = ref(false);
const resent = ref(false);
let timer = 0;

onMounted(async () => {
  timer = window.setInterval(() => {
    if (cooldown.value > 0) cooldown.value -= 1;
  }, 1000);
  try {
    const data = await api<{ status: string; already_active: boolean; email: string }>('/api/auth/activate', {
      method: 'POST',
      body: { token: token.value },
    });
    email.value = data.email;
    inputEmail.value = data.email;
    state.value = data.already_active ? 'already' : 'ok';
  } catch (err) {
    if (err instanceof ApiError) {
      if (err.status === 410) state.value = 'expired';
      else if (err.status === 400) state.value = 'invalid';
      else state.value = 'failed';
    } else {
      state.value = 'failed';
    }
  }
});

onBeforeUnmount(() => window.clearInterval(timer));

async function resend(): Promise<void> {
  const value = normalizeEmail(inputEmail.value);
  emailError.value = validateEmail(value);
  if (emailError.value) return;
  if (cooldown.value > 0 || resendBusy.value) return;
  resendBusy.value = true;
  try {
    await api('/api/auth/activation/resend', { method: 'POST', body: { email: value } });
    email.value = value;
    sessionStorage.setItem('pending_email', value);
    cooldown.value = 60;
    resent.value = true;
    toast('激活邮件已重新发送', 'ok');
  } catch (err) {
    if (err instanceof ApiError && err.status === 429) {
      cooldown.value = err.retryAfter ?? 60;
      toast(err.message, 'danger');
    } else {
      toast('发送失败，请稍后重试', 'danger');
    }
  } finally {
    resendBusy.value = false;
  }
}
</script>

<template>
  <div>
    <div class="card">
      <template v-if="state === 'loading'">
        <div class="status-ico status-warn">…</div>
        <h1>正在激活</h1>
        <p class="sub">正在校验激活链接，请稍候。</p>
      </template>

      <template v-else-if="state === 'ok'">
        <div class="status-ico status-ok">✓</div>
        <h1>邮箱已激活</h1>
        <p class="sub"><b>{{ email }}</b> 已完成激活，现在可以登录并开始使用。</p>
        <button class="btn btn-primary btn-block" type="button" @click="go(`/login?email=${encodeURIComponent(email)}`)">去登录</button>
      </template>

      <template v-else-if="state === 'already'">
        <div class="status-ico status-ok">✓</div>
        <h1>该邮箱已完成激活</h1>
        <p class="sub">无需重复操作，可以直接登录。</p>
        <button class="btn btn-primary btn-block" type="button" @click="go(`/login?email=${encodeURIComponent(email)}`)">去登录</button>
      </template>

      <template v-else-if="state === 'expired'">
        <div class="status-ico status-warn">!</div>
        <h1>激活链接已过期</h1>
        <p class="sub">激活链接有效期为 24 小时。请重新获取一封激活邮件。</p>
        <div v-if="resent" class="alert alert-info show">新的激活邮件已发送，请查收最新邮件中的链接。</div>
        <div class="field">
          <label for="act-email">注册邮箱</label>
          <input id="act-email" v-model="inputEmail" class="input" :class="{ invalid: !!emailError }" type="email" placeholder="name@example.com" />
          <p class="err" :class="{ show: !!emailError }">{{ emailError }}</p>
        </div>
        <button class="btn btn-primary btn-block" type="button" :disabled="resendBusy || cooldown > 0" @click="resend">
          {{ cooldown > 0 ? `重新发送激活邮件（${cooldown}s）` : resendBusy ? '发送中…' : '重新发送激活邮件' }}
        </button>
        <p class="switch-line"><a href="#/login">去登录</a></p>
      </template>

      <template v-else-if="state === 'invalid'">
        <div class="status-ico status-err">×</div>
        <h1>链接无效或已被使用</h1>
        <p class="sub">该激活链接不存在、已被使用，或已被新邮件替代。请重新发送激活邮件。</p>
        <div v-if="resent" class="alert alert-info show">新的激活邮件已发送，请查收最新邮件中的链接。</div>
        <div class="field">
          <label for="act-email">注册邮箱</label>
          <input id="act-email" v-model="inputEmail" class="input" :class="{ invalid: !!emailError }" type="email" placeholder="name@example.com" />
          <p class="err" :class="{ show: !!emailError }">{{ emailError }}</p>
        </div>
        <button class="btn btn-primary btn-block" type="button" :disabled="resendBusy || cooldown > 0" @click="resend">
          {{ cooldown > 0 ? `重新发送激活邮件（${cooldown}s）` : resendBusy ? '发送中…' : '重新发送激活邮件' }}
        </button>
        <p class="switch-line"><a href="#/login">去登录</a></p>
      </template>

      <template v-else>
        <div class="status-ico status-err">!</div>
        <h1>激活失败，请重试</h1>
        <p class="sub">网络异常或服务暂时不可用，请稍后刷新页面重试。</p>
        <a class="btn btn-primary btn-block" href="#/login">返回登录</a>
      </template>
    </div>
    <DevPanel v-if="state === 'expired' || state === 'invalid'" kind="activate" :email="email" />
  </div>
</template>

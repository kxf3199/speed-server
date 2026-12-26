<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from 'vue';

import { ApiError, api } from '../api';
import DevPanel from '../components/DevPanel.vue';
import { go, queryParam, route } from '../router';
import { toast } from '../store';

const email = computed(() => queryParam(route.path, 'email') || sessionStorage.getItem('pending_email') || '');
const cooldown = ref(0);
const busy = ref(false);
let timer = 0;

onMounted(() => {
  if (!email.value) {
    go('/register');
    return;
  }
  sessionStorage.setItem('pending_email', email.value);
  timer = window.setInterval(() => {
    if (cooldown.value > 0) cooldown.value -= 1;
  }, 1000);
});

onBeforeUnmount(() => window.clearInterval(timer));

async function resend(): Promise<void> {
  if (cooldown.value > 0 || busy.value) return;
  busy.value = true;
  try {
    await api('/api/auth/activation/resend', { method: 'POST', body: { email: email.value } });
    cooldown.value = 60;
    toast('激活邮件已重新发送', 'ok');
  } catch (err) {
    if (err instanceof ApiError && err.status === 429) {
      cooldown.value = err.retryAfter ?? 60;
      toast(err.message, 'danger');
    } else {
      toast('发送失败，请稍后重试', 'danger');
    }
  } finally {
    busy.value = false;
  }
}
</script>

<template>
  <div>
    <div class="card">
      <div class="status-ico status-ok">✉</div>
      <h1>激活邮件已发送</h1>
      <p class="sub">
        我们向 <b>{{ email }}</b> 发送了一封激活邮件，请点击邮件中的链接完成激活。
      </p>
      <ol class="steps">
        <li>打开邮箱，找到来自 speedteam 的邮件</li>
        <li>点击「激活账号」按钮</li>
        <li>返回此处登录</li>
      </ol>
      <p class="hint">激活链接 24 小时内有效，且仅可使用一次；重新发送会使旧链接失效。</p>
      <button class="btn btn-block" type="button" :disabled="busy || cooldown > 0" @click="resend">
        {{ cooldown > 0 ? `重新发送激活邮件（${cooldown}s）` : busy ? '发送中…' : '重新发送激活邮件' }}
      </button>
      <p class="switch-line">
        <a href="#/register">换个邮箱注册</a> · <a href="#/login">已有账号，去登录</a>
      </p>
    </div>
    <DevPanel kind="activate" :email="email" />
  </div>
</template>

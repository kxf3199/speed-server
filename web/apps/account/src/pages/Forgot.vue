<script setup lang="ts">
import { onBeforeUnmount, onMounted, reactive, ref } from 'vue';

import { ApiError, api } from '../api';
import DevPanel from '../components/DevPanel.vue';
import { toast } from '../store';
import { normalizeEmail, validateEmail } from '../validation';

const form = reactive({ email: sessionStorage.getItem('prefill_email') ?? '' });
const emailError = ref('');
const busy = ref(false);
const sent = ref(false);
const sentEmail = ref('');
const cooldown = ref(0);
let timer = 0;

onMounted(() => {
  timer = window.setInterval(() => {
    if (cooldown.value > 0) cooldown.value -= 1;
  }, 1000);
});

onBeforeUnmount(() => window.clearInterval(timer));

async function send(): Promise<void> {
  const email = normalizeEmail(form.email);
  emailError.value = validateEmail(email);
  if (emailError.value) return;
  busy.value = true;
  try {
    await api('/api/auth/password/forgot', { method: 'POST', body: { email } });
    sentEmail.value = email;
    sent.value = true;
    cooldown.value = 60;
  } catch (err) {
    if (err instanceof ApiError && err.status === 429) {
      toast('操作过于频繁，请稍后再试', 'danger');
    } else {
      toast('网络异常，请稍后重试', 'danger');
    }
  } finally {
    busy.value = false;
  }
}

async function resend(): Promise<void> {
  if (cooldown.value > 0 || busy.value) return;
  busy.value = true;
  try {
    await api('/api/auth/password/forgot', { method: 'POST', body: { email: sentEmail.value } });
    cooldown.value = 60;
    toast('重置邮件已重新发送', 'ok');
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
      <template v-if="!sent">
        <h1>找回密码</h1>
        <p class="sub">输入注册邮箱，如果该邮箱已注册，我们会发送一封重置邮件。</p>
        <form novalidate @submit.prevent="send">
          <div class="field">
            <label for="forgot-email">邮箱</label>
            <input
              id="forgot-email"
              v-model="form.email"
              class="input"
              :class="{ invalid: !!emailError }"
              type="email"
              autocomplete="email"
              placeholder="name@example.com"
              @blur="emailError = validateEmail(form.email)"
              @input="emailError = ''"
            />
            <p class="err" :class="{ show: !!emailError }">{{ emailError }}</p>
          </div>
          <button class="btn btn-primary btn-block" type="submit" :disabled="busy">
            {{ busy ? '发送中…' : '发送重置链接' }}
          </button>
        </form>
        <p class="switch-line"><a href="#/login">返回登录</a></p>
      </template>

      <template v-else>
        <div class="status-ico status-ok">✉</div>
        <h1>请查收邮件</h1>
        <p class="sub">
          如果 <b>{{ sentEmail }}</b> 已注册，我们已发送重置链接。请检查收件箱与垃圾邮件。
        </p>
        <p class="hint">重置链接 30 分钟内有效，仅可使用一次。</p>
        <button class="btn btn-block" type="button" :disabled="busy || cooldown > 0" @click="resend">
          {{ cooldown > 0 ? `重新发送重置链接（${cooldown}s）` : busy ? '发送中…' : '重新发送重置链接' }}
        </button>
        <p class="switch-line"><a href="#/forgot-password">换个邮箱</a> · <a href="#/login">返回登录</a></p>
      </template>
    </div>
    <DevPanel v-if="sent" kind="reset" :email="sentEmail" />
  </div>
</template>

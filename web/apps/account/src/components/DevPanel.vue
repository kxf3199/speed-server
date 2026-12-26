<script setup lang="ts">
import { onMounted, ref } from 'vue';

import { api } from '../api';
import { go } from '../router';

interface OutboxMail {
  file: string;
  to: string;
  subject: string;
  kind: string;
  link: string;
  created_at: string;
}

const props = defineProps<{ kind: 'activate' | 'reset'; email: string }>();

const visible = ref(false);
const mails = ref<OutboxMail[]>([]);
const loading = ref(true);

onMounted(async () => {
  try {
    const data = await api<{ mode: string; mails: OutboxMail[] }>('/api/_dev/outbox');
    if (data.mode !== 'outbox') return;
    visible.value = true;
    const email = props.email.trim().toLowerCase();
    mails.value = (data.mails ?? [])
      .filter((mail) => mail.kind === props.kind)
      .filter((mail) => !email || mail.to.trim().toLowerCase() === email)
      .slice(0, 2);
  } catch {
    visible.value = false;
  } finally {
    loading.value = false;
  }
});

function openLink(link: string): void {
  const index = link.indexOf('#/');
  go(index >= 0 ? link.slice(index + 1) : link);
}

function shortTime(value: string): string {
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) return '';
  return new Intl.DateTimeFormat('zh-CN', {
    timeZone: 'Asia/Shanghai',
    month: '2-digit',
    day: '2-digit',
    hour: '2-digit',
    minute: '2-digit',
    hour12: false,
  }).format(date);
}
</script>

<template>
  <div v-if="visible" class="dev">
    <div class="dev-h"><span class="dev-tag">开发模式</span><span>未配置 SMTP，邮件未真实发送</span></div>
    <p>邮件已写入本地 outbox。以下为模拟邮件，可直接打开链接联调。</p>
    <p v-if="loading">正在读取 outbox…</p>
    <p v-else-if="!mails.length">尚未发现该邮箱的模拟邮件（请确认后端 MAIL_MODE=outbox）。</p>
    <div v-for="mail in mails" :key="mail.file" class="mailrow">
      <div class="ml">
        <span class="subj">{{ mail.subject }}</span>
        <span class="meta">收件人 {{ mail.to }} · {{ shortTime(mail.created_at) }}</span>
      </div>
      <button class="btn btn-sm" type="button" @click="openLink(mail.link)">
        {{ kind === 'activate' ? '打开激活链接' : '打开重置链接' }}
      </button>
    </div>
  </div>
</template>

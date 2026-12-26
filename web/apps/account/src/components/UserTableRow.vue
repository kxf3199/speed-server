<script setup lang="ts">
import type { UserRow } from '../types';
import { fmtD, fmtDT, roleClass, ROLE_TEXT, statusClass, STATUS_TEXT } from '../ui';

defineProps<{
  user: UserRow;
  canWrite: boolean;
  checked?: boolean;
  virtual?: boolean;
  top?: number;
}>();

defineEmits<{ toggle: [id: number]; open: [id: number] }>();
</script>

<template>
  <div
    :class="[virtual ? 'vt-row' : 'tbl-row', 'cols', canWrite ? '' : 'no-check']"
    :style="virtual ? { top: `${top ?? 0}px` } : undefined"
    @click="$emit('open', user.id)"
  >
    <div v-if="canWrite" @click.stop>
      <input class="cb" type="checkbox" :checked="checked" :aria-label="`选择 ${user.email}`" @change="$emit('toggle', user.id)" />
    </div>
    <div class="u-cell">
      <div class="avatar">{{ user.name.slice(0, 1) }}</div>
      <div class="u-meta">
        <div class="u-name">{{ user.name }}</div>
        <div class="u-mail">{{ user.email }}</div>
      </div>
    </div>
    <div><span class="badge" :class="statusClass(user.status)">{{ STATUS_TEXT[user.status] ?? user.status }}</span></div>
    <div><span class="badge b-role" :class="roleClass(user.role)">{{ ROLE_TEXT[user.role] ?? user.role }}</span></div>
    <div class="muted">{{ fmtD(user.created_at) }}</div>
    <div class="muted">{{ user.last_login_at ? fmtDT(user.last_login_at) : '—' }}</div>
    <div><button class="linkbtn" type="button" @click.stop="$emit('open', user.id)">详情</button></div>
  </div>
</template>

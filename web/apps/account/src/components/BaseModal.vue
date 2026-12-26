<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref } from 'vue';

const props = withDefaults(
  defineProps<{
    title: string;
    confirmText?: string;
    cancelText?: string;
    danger?: boolean;
    reasonRequired?: boolean;
    reasonLabel?: string;
    busy?: boolean;
    confirmDisabled?: boolean;
  }>(),
  {
    confirmText: '确认',
    cancelText: '取消',
    danger: false,
    reasonRequired: false,
    reasonLabel: '原因',
    busy: false,
    confirmDisabled: false,
  },
);

const emit = defineEmits<{ close: []; confirm: [reason: string] }>();

const reason = ref('');
const reasonError = ref('');
const reasonBox = ref<HTMLTextAreaElement | null>(null);

function close(): void {
  emit('close');
}

function confirm(): void {
  if (props.reasonRequired && reason.value.trim().length < 4) {
    reasonError.value = '请填写至少 4 个字的原因';
    reasonBox.value?.focus();
    return;
  }
  emit('confirm', reason.value.trim());
}

function onKey(event: KeyboardEvent): void {
  if (event.key === 'Escape') {
    event.stopPropagation();
    close();
  }
}

onMounted(() => document.addEventListener('keydown', onKey));
onBeforeUnmount(() => document.removeEventListener('keydown', onKey));
</script>

<template>
  <Teleport to="body">
    <div class="modal-mask" @click.self="close">
      <div class="modal" role="dialog" aria-modal="true" :aria-label="title">
        <div class="modal-h">
          <h3>{{ title }}</h3>
          <button class="icon-btn" type="button" aria-label="关闭" @click="close">×</button>
        </div>
        <div class="modal-b">
          <slot />
          <div v-if="reasonRequired" class="field">
            <label class="lab" for="modal-reason">{{ reasonLabel }}<span class="req">*</span></label>
            <textarea
              id="modal-reason"
              ref="reasonBox"
              v-model="reason"
              class="input"
              rows="3"
              maxlength="100"
              placeholder="请填写 4–100 字，将写入审计日志"
              @input="reasonError = ''"
            ></textarea>
            <p class="err" :class="{ show: !!reasonError }">{{ reasonError }}</p>
          </div>
        </div>
        <div class="modal-f">
          <button class="btn" type="button" :disabled="busy" @click="close">{{ cancelText }}</button>
          <button
            class="btn"
            :class="danger ? 'btn-danger' : 'btn-primary'"
            type="button"
            :disabled="busy || confirmDisabled"
            @click="confirm"
          >
            {{ busy ? '处理中…' : confirmText }}
          </button>
        </div>
      </div>
    </div>
  </Teleport>
</template>

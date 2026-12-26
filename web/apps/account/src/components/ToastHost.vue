<template>
  <div id="toast-root">
    <div v-for="item in toasts" :key="item.id" class="toast" :class="`t-${item.tone}`">
      {{ item.message }}
    </div>
  </div>
</template>

<script setup lang="ts">
import { toasts } from '../store';
</script>

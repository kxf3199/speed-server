<template>
  <div class="site">
    <header class="site-head">
      <a class="brand" href="#/register">
        <span class="brand-mark">s</span>
        <span>speedteam</span>
      </a>
      <div class="site-head-r">
        <a v-if="showLogin" class="link-plain" href="#/login">登录</a>
      </div>
    </header>
    <main class="site-main">
      <div class="site-col">
        <slot />
      </div>
      <p class="site-foot">speedteam · 账号中心</p>
    </main>
  </div>
</template>

<script setup lang="ts">
import { computed } from 'vue';

import { pathOnly, route } from '../router';

const showLogin = computed(() => !['/login', '/admin/login', '/register'].includes(pathOnly(route.path)));
</script>

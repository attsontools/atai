<script setup lang="ts">
import { onMounted, onUnmounted, ref } from 'vue';

import { host } from '@runtime-host';

const state = ref<'loading' | 'ready' | 'error'>('loading');

onMounted(async () => {
  try {
    await host.ready();
    state.value = 'ready';
  } catch {
    state.value = 'error';
  }
});

onUnmounted(() => {
  void host.dispose();
});
</script>

<template>
  <main class="network-app" :data-state="state" />
</template>

<style>
html,
body,
#app,
.network-app {
  min-height: 100vh;
  margin: 0;
}
</style>

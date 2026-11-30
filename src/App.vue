<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from 'vue';
import { darkTheme, NConfigProvider, NMessageProvider, NResult } from 'naive-ui';

import { host } from '@runtime-host';
import AiChatTool from './components/ai/AiChatTool.vue';
import { darkOverrides, lightOverrides } from './theme';

const ready = ref(false);
const failed = ref(false);
const theme = ref(document.documentElement.dataset.theme === 'light' ? 'light' : 'dark');
const naiveTheme = computed(() => theme.value === 'dark' ? darkTheme : null);
const themeOverrides = computed(() => theme.value === 'dark' ? darkOverrides : lightOverrides);
let themeObserver: MutationObserver | undefined;

onMounted(async () => {
  themeObserver = new MutationObserver(() => {
    theme.value = document.documentElement.dataset.theme === 'light' ? 'light' : 'dark';
  });
  themeObserver.observe(document.documentElement, {
    attributes: true,
    attributeFilter: ['data-theme']
  });
  try {
    await host.ready();
    theme.value = document.documentElement.dataset.theme === 'light' ? 'light' : 'dark';
    ready.value = true;
  } catch {
    failed.value = true;
  }
});

onUnmounted(() => {
  themeObserver?.disconnect();
  void host.dispose();
});
</script>

<template>
  <n-config-provider :theme="naiveTheme" :theme-overrides="themeOverrides">
    <n-message-provider>
      <main class="ai-app">
        <AiChatTool v-if="ready" />
        <n-result v-else-if="failed" status="error" title="无法连接 AI 服务" />
      </main>
    </n-message-provider>
  </n-config-provider>
</template>

<style>
html,
body,
#app,
.ai-app {
  min-height: 100vh;
  margin: 0;
}

.ai-app {
  height: 100vh;
  min-height: 520px;
  background: var(--bg-base);
  color: var(--text);
}
</style>

<script setup lang="ts">
/* 主题开关：登录页与顶栏共用。图标与 aria 由当前 data-theme 派生。 */
import { useTheme } from '../composables/useTheme';

const { isLight, toggle } = useTheme();
</script>

<template>
  <button
    class="ghost small theme-btn"
    type="button"
    data-theme-toggle
    :aria-pressed="isLight"
    :aria-label="isLight ? '切换到深色主题' : '切换到浅色主题'"
    :title="isLight ? '切换到深色主题' : '切换到浅色主题'"
    @click="toggle"
  >
    <svg class="theme-sun" viewBox="0 0 24 24" aria-hidden="true">
      <path
        d="M12 7a5 5 0 1 0 0 10 5 5 0 0 0 0-10Zm0-5v2m0 16v2M2 12h2m16 0h2M4.9 4.9l1.4 1.4m11.4 11.4 1.4 1.4M19.1 4.9l-1.4 1.4M6.3 17.7l-1.4 1.4"
        fill="none"
        stroke="currentColor"
        stroke-width="2"
        stroke-linecap="round"
      />
    </svg>
    <svg class="theme-moon" viewBox="0 0 24 24" aria-hidden="true">
      <path d="M20.5 14.3A8.5 8.5 0 0 1 9.7 3.5a8.5 8.5 0 1 0 10.8 10.8Z" />
    </svg>
  </button>
</template>

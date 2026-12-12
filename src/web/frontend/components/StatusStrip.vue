<script setup lang="ts">
/* 状态条：身份、学期进度、今日里程与提交冷却、锚点/出口/版本。
 * 所有数值由 useConsoleSession 派生；这里只负责渲染与「更多状态」的收起。 */
import { computed, onBeforeUnmount, onMounted, ref } from 'vue';
import { useConsoleSession } from '../composables/useConsoleSession';

const {
  avatar,
  displayName,
  userInfo,
  userInfoTitle,
  semesterKm,
  semesterGoal,
  semesterBar,
  todayText,
  todayState,
  anchorText,
  egressText,
  egressTitle,
  versionText,
} = useConsoleSession();

const more = ref<HTMLDetailsElement | null>(null);

/// 学期进度未知时（首屏、未选账号）不画进度槽：一条 0% 的灰线看起来像断掉的加载条。
const hasSemester = computed(() => semesterKm.value !== '—');

/// 「更多状态」是 details，默认点外面不会收起；点空白或按 Esc 关掉。
function closeOnOutside(event: Event): void {
  const el = more.value;
  if (el?.open && !el.contains(event.target as Node)) el.open = false;
}

function closeOnEscape(event: KeyboardEvent): void {
  if (event.key !== 'Escape') return;
  if (more.value?.open) more.value.open = false;
}

onMounted(() => {
  document.addEventListener('click', closeOnOutside);
  document.addEventListener('keydown', closeOnEscape);
});
onBeforeUnmount(() => {
  document.removeEventListener('click', closeOnOutside);
  document.removeEventListener('keydown', closeOnEscape);
});
</script>

<template>
  <section class="status-strip" aria-label="当前状态">
    <div class="status-account">
      <div class="avatar" aria-hidden="true">{{ avatar }}</div>
      <div class="status-account-text">
        <b>{{ displayName }}</b>
        <span :title="userInfoTitle">{{ userInfo }}</span>
      </div>
    </div>

    <div class="status-metric">
      <span>学期有效</span>
      <b><span>{{ semesterKm }}</span> <small>{{ semesterGoal }}</small></b>
      <div v-if="hasSemester" class="bar" aria-hidden="true"><i :style="{ width: `${semesterBar}%` }"></i></div>
    </div>

    <div
      class="status-metric countdown"
      :class="todayState"
      title="今天已有记录时显示今日里程；否则显示距上次提交满 600 秒的倒计时"
    >
      <span>今日</span>
      <b class="mono">{{ todayText }}</b>
    </div>

    <details ref="more" class="status-more">
      <summary>更多状态</summary>
      <div class="status-more-body">
        <div><span>锚点</span><b class="mono">{{ anchorText }}</b></div>
        <div><span>出口</span><b :title="egressTitle">{{ egressText }}</b></div>
        <div><span>版本</span><b class="mono">{{ versionText }}</b></div>
      </div>
    </details>
  </section>
</template>

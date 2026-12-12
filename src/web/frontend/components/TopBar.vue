<script setup lang="ts">
/* 顶栏：查学期、刷新、主题、退出当前账号与锁定控制台。
 * 退出账号只结束当前账号的上游会话；控制台本身不退出。 */
import { useDialog } from 'naive-ui';
import { h, onBeforeUnmount, onMounted, ref } from 'vue';
import { useConsoleSession } from '../composables/useConsoleSession';
import ThemeToggle from './ThemeToggle.vue';

const { hasScope, lockVisible, logoutAccount, lockConsole, reloadAll } = useConsoleSession();
const dialog = useDialog();
const logoutBusy = ref(false);
const semesterBusy = ref(false);

async function logout(): Promise<void> {
  if (!hasScope.value || logoutBusy.value) return;
  logoutBusy.value = true;
  try {
    const confirmed = await logoutAccount();
    if (!confirmed) {
      dialog.warning({
        title: '本地已退出',
        content: () =>
          h(
            'div',
            { style: 'white-space: pre-wrap' },
            '服务端没有确认（网络或接口失败）。半小时内别重登，否则可能被锁一小时。',
          ),
        positiveText: '知道了',
      });
    }
  } catch (e) {
    dialog.error({
      title: '退出账号失败',
      content: () => h('div', { style: 'white-space: pre-wrap' }, (e as Error).message),
      positiveText: '知道了',
    });
  } finally {
    logoutBusy.value = false;
  }
}

function querySemester(): void {
  if (semesterBusy.value) return;
  if (!hasScope.value) {
    document.dispatchEvent(
      new CustomEvent('pace:semester-message', {
        detail: { text: '先在账号列表点「查看」，选择要查询的账号', error: true },
      }),
    );
    return;
  }
  semesterBusy.value = true;
  document.dispatchEvent(new CustomEvent('pace:semester-query'));
}

function settleSemester(): void {
  semesterBusy.value = false;
}

onMounted(() => document.addEventListener('pace:semester-settled', settleSemester));
onBeforeUnmount(() => document.removeEventListener('pace:semester-settled', settleSemester));
</script>

<template>
  <header class="topbar">
    <div class="brand">
      <span class="brand-mark" aria-hidden="true">pf</span>
      <div class="brand-text"><b>运动世界校园</b><span>本地控制台</span></div>
    </div>
    <div class="top-actions">
      <button id="semBtn" class="ghost small" :disabled="semesterBusy" @click="querySemester">
        查学期
      </button>
      <button id="reload" class="ghost small" @click="reloadAll">刷新</button>
      <ThemeToggle />
      <button
        id="logout"
        class="ghost small"
        title="只退出当前账号，密码和其他账号都保留"
        :disabled="!hasScope || logoutBusy"
        @click="logout"
      >
        {{ logoutBusy ? '退出中…' : '退出账号' }}
      </button>
      <button
        v-if="lockVisible"
        id="lock"
        class="ghost small"
        title="清除本机控制台口令，回到解锁页"
        @click="lockConsole"
      >
        锁定
      </button>
    </div>
  </header>
</template>

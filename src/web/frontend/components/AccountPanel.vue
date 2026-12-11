<script setup lang="ts">
/* 账号面板：列表、添加、重登/退出/停用/删除、批量刷。
 *
 * 身份只认 /api/me（经典脚本的 sessionUid）；列表里的 current 仅用于展示。
 * 切号或增删账号后调用经典脚本的 boot()，让顶部身份、记录与设置一起刷新。
 */

import { useDialog } from 'naive-ui';
import { h, onBeforeUnmount, onMounted, reactive, ref } from 'vue';
import { api } from '../composables/useConsole';
import { useSession } from '../composables/useSession';
import type {
  Account,
  AccountList,
  AccountRemoved,
  AccountSummary,
  BatchResult,
  LoginAllResult,
} from '../types/api';

declare global {
  interface Window {
    boot?: () => Promise<void>;
    sessionUid?: () => string;
    setCountdown?: (ms: number) => void;
    readDur?: (dist: number) => number;
    resolveStartAt?: () => Promise<{
      startMs?: number;
      startText?: string;
      stopText?: string;
    } | null>;
    altBody?: () => Record<string, unknown>;
    locBody?: () => Record<string, unknown>;
  }
}

const session = useSession();
const dialog = useDialog();

const accounts = ref<Account[]>([]);
const count = ref(0);
const ready = ref(0);
const currentId = ref('');
const listState = ref<'loading' | 'ready' | 'empty' | 'error'>('loading');
const listError = ref('');
const msg = ref('');
const msgClass = ref('msg');
const busy = ref(false);
const username = ref('');
const password = ref('');
const pwShown = ref(false);
const batchSummary = ref('');
const batchLines = ref<string[]>([]);

/* 概况按 id 缓存 90 秒；列表重渲染、切号都不重新打上游。 */
const SUMMARY_TTL_MS = 90 * 1000;
const summaries = reactive<
  Record<string, { data: AccountSummary | null; error?: string; at: number }>
>({});
const inflight = new Map<string, Promise<AccountSummary>>();

function setMsg(text: string, kind: 'ok' | 'err' | 'warn' | '' = '') {
  msg.value = text;
  msgClass.value = kind ? `msg ${kind}` : 'msg';
}

async function load(force = false) {
  const token = session.token();
  try {
    const r = await api.get<AccountList>('/api/accounts');
    if (!session.isCurrent(token)) return;
    accounts.value = r.accounts || [];
    count.value = r.count;
    ready.value = r.ready;
    currentId.value = window.sessionUid?.() || '';
    listState.value = accounts.value.length ? 'ready' : 'empty';
    // 倒计时挂在当前身份上，不跟响应里的 current 走——身份只认 /api/me。
    if (currentId.value) {
      const cur = accounts.value.find((a) => a.id === currentId.value);
      window.setCountdown?.(cur?.lastSubmitMs || 0);
    }
    void loadSummaries(force);
  } catch (e) {
    if (!session.isCurrent(token)) return;
    listError.value = (e as Error).message;
    listState.value = 'error';
  }
}

async function loadSummaries(force: boolean) {
  const queue = accounts.value.filter((a) => a.loggedIn);
  const worker = async () => {
    while (queue.length) {
      const a = queue.shift();
      if (a) await fillSummary(a.id, force);
    }
  };
  await Promise.all([worker(), worker(), worker()]);
}

async function fillSummary(id: string, force: boolean) {
  const hit = summaries[id];
  if (!force && hit && Date.now() - hit.at < SUMMARY_TTL_MS) return;
  let p = inflight.get(id);
  if (!p) {
    p = api
      .get<AccountSummary>(`/api/accounts/${encodeURIComponent(id)}/summary`)
      .then((data) => {
        summaries[id] = { data, at: Date.now() };
        return data;
      })
      .finally(() => inflight.delete(id));
    inflight.set(id, p);
  }
  try {
    await p;
  } catch (e) {
    // 查失败就沿用上一次成功的数据，不把已有数字刷成占位符。
    summaries[id] = { data: hit?.data ?? null, error: (e as Error).message, at: Date.now() };
  }
}

function stateOf(a: Account): string {
  if (a.loggedIn) return '已登录';
  if (a.hasPassword) return a.enabled ? '待登录' : '已停用';
  return '无密码';
}

function dotColor(a: Account): string {
  return a.loggedIn ? 'var(--ok)' : a.enabled ? 'var(--warn)' : 'var(--dim)';
}

interface SummaryBit {
  label: string;
  text: string;
  dim?: boolean;
  title?: string;
}

function summaryBits(a: Account): SummaryBit[] {
  if (!a.loggedIn) return [];
  const entry = summaries[a.id];
  if (!entry) return [{ label: '今日', text: '读取中…', dim: true }];
  const d = entry.data;
  if (!d) return [{ label: '今日', text: '—', dim: true, title: entry.error }];
  const bits: SummaryBit[] = [];
  if (d.todayKm != null) {
    bits.push({ label: '今日', text: `${(Number(d.todayKm) || 0).toFixed(2)} km` });
  } else {
    bits.push({ label: '今日', text: '—', dim: true, title: d.todayError || '' });
  }
  const sm = d.semester;
  if (sm) {
    const done = (Number(sm.validDis) || 0) / 1000;
    const target = (Number(sm.targetDis) || 0) / 1000;
    if (target > 0) {
      const pct = Math.min(100, Math.round((done / target) * 100));
      bits.push({
        label: '学期有效',
        text: `${done.toFixed(2)} / ${target.toFixed(2)} km · ${pct}%`,
      });
    } else {
      bits.push({ label: '学期有效', text: `${done.toFixed(2)} km` });
    }
    if ((sm.daysLeft || 0) > 0) {
      bits.push({ label: '剩', text: `${sm.daysLeft} 天`, dim: true });
    }
  } else {
    bits.push({ label: '学期有效', text: '—', dim: true, title: d.semesterError || '' });
  }
  return bits;
}

function confirmAction(content: string, positiveText: string): Promise<boolean> {
  return new Promise((resolve) => {
    dialog.warning({
      title: '确认',
      content: () => h('div', { style: 'white-space: pre-wrap' }, content),
      positiveText,
      negativeText: '取消',
      onPositiveClick: () => resolve(true),
      onNegativeClick: () => resolve(false),
      onClose: () => resolve(false),
    });
  });
}

async function accountAction(act: string, id: string) {
  if (busy.value) return;
  busy.value = true;
  msg.value = '';
  msgClass.value = 'msg';
  batchSummary.value = '';
  batchLines.value = [];
  try {
    if (act === 'del') {
      const ok = await confirmAction(
        '删除这个账号？\n\n会先退出登录再删（不然服务端会话留活，下次登要锁一小时），存盘的密码也会一起删掉。\n\n只是想停止使用某个账号的话，用旁边的「退出登录」——密码留着，随时重登。',
        '删除',
      );
      if (!ok) return;
      setMsg('退出登录中…');
      const url = `/api/accounts/${encodeURIComponent(id)}`;
      let r = await api.del<AccountRemoved>(url);
      // 服务端没确认退出时后端不会真删，先让用户知道后果再决定。
      if (r.needConfirm) {
        const again = await confirmAction(
          `${r.warning || '服务端未确认退出登录。'}\n\n仍要删除这个账号？`,
          '仍要删除',
        );
        if (!again) {
          setMsg('已取消删除，账号还在');
          return;
        }
        r = await api.del<AccountRemoved>(`${url}?force=1`);
      }
      setMsg(
        r.remoteLogout
          ? '已退出登录并删除'
          : r.removed
            ? '已删除（服务端未确认退出，建议半小时内别重登）'
            : '已取消删除',
      );
    } else if (act === 'switch') {
      await api.post(`/api/accounts/${encodeURIComponent(id)}/switch`);
      setMsg('已切换数据范围');
      await window.boot?.();
      return;
    } else if (act === 'login') {
      setMsg('登录中…');
      const r = await api.post<{ name?: string; uid?: string }>(
        `/api/accounts/${encodeURIComponent(id)}/login`,
      );
      setMsg(`登录成功：${r.name || r.uid}`);
    } else if (act === 'logout') {
      const r = await api.post<{ remoteLogout?: boolean }>(
        `/api/accounts/${encodeURIComponent(id)}/logout`,
      );
      setMsg(
        r.remoteLogout
          ? '已退出登录，密码已保留，随时可以重登'
          : '本地已退出，服务端未确认（半小时内别重登）',
      );
    } else if (act === 'toggle') {
      await api.post(`/api/accounts/${encodeURIComponent(id)}/toggle`);
    }
    await window.boot?.();
  } catch (e) {
    setMsg((e as Error).message, 'err');
  } finally {
    busy.value = false;
  }
}

async function addAccount() {
  const u = username.value.trim();
  const p = password.value;
  if (!u || !p) {
    setMsg('手机号和密码都要填', 'err');
    return;
  }
  if (busy.value) return;
  busy.value = true;
  setMsg('登录中（极验本地求解，可能要几秒）…');
  try {
    const r = await api.post<{ name?: string; uid?: string }>('/api/accounts', {
      username: u,
      password: p,
    });
    setMsg(`已添加：${r.name || r.uid}`);
    username.value = '';
    password.value = '';
    await window.boot?.();
  } catch (e) {
    setMsg((e as Error).message, 'err');
  } finally {
    busy.value = false;
  }
}

async function loginAll() {
  if (busy.value) return;
  busy.value = true;
  setMsg('批量登录中…');
  try {
    const r = await api.post<LoginAllResult>('/api/accounts/login-all');
    setMsg(`完成：${r.ok}/${r.total} 个成功`);
    const bad = (r.results || []).filter((x) => !x.ok);
    if (bad.length) {
      setMsg(
        `完成：${r.ok}/${r.total} 个成功 · 失败：${bad
          .map((x) => x.error)
          .slice(0, 3)
          .join('；')}`,
        'warn',
      );
    }
    // 批量登录只补会话，不挪正在查看的数据范围；原来没有范围时用第一个成功的账号。
    if (r.ok > 0) await window.boot?.();
    else await load();
  } catch (e) {
    setMsg((e as Error).message, 'err');
  } finally {
    busy.value = false;
  }
}

async function batchRun() {
  const dist = parseFloat(
    (document.getElementById('rDist') as HTMLInputElement | null)?.value || '0',
  );
  const dur = window.readDur?.(dist) ?? 0;
  const mode =
    parseInt((document.getElementById('rRunMode') as HTMLSelectElement | null)?.value || '1', 10) ||
    1;
  const modeName = mode === 4 ? '户外跑' : '记分跑';
  if (!(dist > 0) || !(dur > 0)) {
    setMsg('先在上面的表单填好距离和时长', 'err');
    return;
  }
  let st: { startMs?: number; startText?: string; stopText?: string } | null = null;
  try {
    st = (await window.resolveStartAt?.()) ?? null;
  } catch (e) {
    if ((e as Error).message !== '已取消') setMsg((e as Error).message, 'err');
    return;
  }
  const when = st ? `${st.startText} ~ ${st.stopText}` : '现在开始';
  const ok = await confirmAction(
    `所有已登录账号都跑 ${dist} km / ${dur} 分钟（${modeName}）？\n时间：${when}\n\n账号之间间隔 8 秒，避免同 IP 高频。`,
    '开始',
  );
  if (!ok) return;

  if (busy.value) return;
  busy.value = true;
  setMsg('批量提交中，别关页面…');
  try {
    const r = await api.post<BatchResult>('/api/batch', {
      distance: dist,
      duration: dur,
      runMode: mode === 1 ? 1 : 2,
      sportType: mode,
      gapMs: 8000,
      ...(window.altBody?.() || {}),
      // 批量跑同样要带中心点，否则外地打卡点会围出上千公里的闭环。
      ...(window.locBody?.() || {}),
      startAtMs: st ? st.startMs : undefined,
    });
    batchSummary.value = `完成：${r.submitted}/${r.total} 个已提交`;
    batchLines.value = (r.results || []).map((x) => {
      if (x.ok && x.submitted) return `✓ ${x.id} → 记录 #${x.recordId}`;
      if (x.ok) return `· ${x.id} 未提交`;
      return `✗ ${x.id} → ${x.error}`;
    });
    setMsg('', r.submitted === r.total ? 'ok' : 'warn');
    await load(true);
  } catch (e) {
    setMsg((e as Error).message, 'err');
  } finally {
    busy.value = false;
  }
}

function onSessionEntered(event: Event) {
  const detail = (event as CustomEvent<{ id?: string }>).detail || {};
  currentId.value = detail.id || window.sessionUid?.() || '';
}

function onSessionCleared() {
  currentId.value = '';
}

function reloadAccounts() {
  void load(true);
}

onMounted(() => {
  document.addEventListener('pace:accounts-reload', reloadAccounts);
  document.addEventListener('pace:session-entered', onSessionEntered);
  document.addEventListener('pace:session-cleared', onSessionCleared);
  void load();
});

onBeforeUnmount(() => {
  document.removeEventListener('pace:accounts-reload', reloadAccounts);
  document.removeEventListener('pace:session-entered', onSessionEntered);
  document.removeEventListener('pace:session-cleared', onSessionCleared);
});
</script>

<template>
  <details class="panel account-panel" open>
    <summary>账号 <span class="hint">{{ count }} 个 · {{ ready }} 个就绪</span></summary>
    <div class="account-body">
      <div id="accList">
        <div v-if="listState === 'loading'" class="empty"><span class="spin"></span> 读取账号…</div>
        <div v-else-if="listState === 'error'" class="msg err">{{ listError }}</div>
        <div v-else-if="listState === 'empty'" class="empty">
          还没有账号 · 在下面填手机号和密码，点「添加」；添加后即可查看数据
        </div>
        <template v-else>
          <div
            v-for="a in accounts"
            :key="a.id"
            class="accrow"
            :class="{ current: a.id === currentId }"
          >
            <span class="accdot" :style="{ background: dotColor(a) }"></span>
            <div class="accname">
              <b>
                {{ a.label }}
                <span v-if="a.id === currentId" class="cur">数据范围</span>
              </b>
              <div class="hint">{{ a.username }} · {{ a.school || '—' }} · {{ stateOf(a) }}</div>
              <div v-if="a.loggedIn" class="accmeter">
                <template v-for="(bit, i) in summaryBits(a)" :key="i">
                  <span v-if="i" class="accsep">·</span>
                  <span :class="{ dimtxt: bit.dim }" :title="bit.title">
                    <i>{{ bit.label }}</i>
                    {{ bit.text }}
                  </span>
                </template>
              </div>
              <div v-else class="accmeter"><span class="dimtxt">—</span></div>
            </div>
            <button
              class="ghost mini"
              title="把数据范围切到这个账号"
              :disabled="a.id === currentId || busy"
              @click="accountAction('switch', a.id)"
            >
              查看
            </button>
            <button class="ghost mini" :disabled="!a.hasPassword || busy" @click="accountAction('login', a.id)">
              重登
            </button>
            <button class="ghost mini" :disabled="!a.loggedIn || busy" @click="accountAction('logout', a.id)">
              退出登录
            </button>
            <button class="ghost mini" :disabled="busy" @click="accountAction('toggle', a.id)">
              {{ a.enabled ? '停用' : '启用' }}
            </button>
            <button
              class="ghost mini"
              style="color: var(--danger)"
              :disabled="busy"
              @click="accountAction('del', a.id)"
            >
              删除
            </button>
          </div>
        </template>
      </div>

      <div class="runform accrow-inputs">
        <input v-model="username" type="tel" placeholder="手机号" aria-label="手机号" />
        <div class="pw accrow-pass">
          <input
            v-model="password"
            :type="pwShown ? 'text' : 'password'"
            placeholder="密码"
            aria-label="密码"
          />
          <button
            type="button"
            class="pw-eye"
            :aria-pressed="pwShown"
            :aria-label="pwShown ? '隐藏密码' : '显示密码'"
            :title="pwShown ? '隐藏密码' : '显示密码'"
            @click="pwShown = !pwShown"
          >
            <svg class="pw-eye-on" viewBox="0 0 24 24" aria-hidden="true">
              <path
                d="M12 5C7 5 3 8.3 1.7 11.3a1.8 1.8 0 0 0 0 1.4C3 15.7 7 19 12 19s9-3.3 10.3-6.3a1.8 1.8 0 0 0 0-1.4C21 8.3 17 5 12 5Zm0 11a4 4 0 1 1 0-8 4 4 0 0 1 0 8Z"
              />
            </svg>
            <svg class="pw-eye-off" viewBox="0 0 24 24" aria-hidden="true">
              <path
                d="M12 5C7 5 3 8.3 1.7 11.3a1.8 1.8 0 0 0 0 1.4C3 15.7 7 19 12 19s9-3.3 10.3-6.3a1.8 1.8 0 0 0 0-1.4C21 8.3 17 5 12 5Zm0 11a4 4 0 1 1 0-8 4 4 0 0 1 0 8Z"
              />
              <path d="M4 3.6 20.4 20" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" />
            </svg>
          </button>
        </div>
        <button :disabled="busy" @click="addAccount">添加</button>
        <button class="ghost" :disabled="busy" @click="loginAll">全部登录</button>
        <button class="ghost" :disabled="busy" @click="batchRun">批量刷</button>
      </div>
      <div :class="msgClass">{{ msg }}</div>
      <div v-if="batchSummary" class="msg ok">
        <b>{{ batchSummary }}</b>
        <pre class="mono logpre">{{ batchLines.join('\n') }}</pre>
      </div>
    </div>
  </details>
</template>

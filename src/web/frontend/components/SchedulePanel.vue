<script setup lang="ts">
/* 定时任务面板：计划表、一键分散、今日状态与手动触发。
 *
 * 计划只在点「保存」时整体覆盖写；一键分散先给出预览，确认后回填槽位，
 * 仍要再点「保存」才落盘。今日状态由调度器写，刷新即可看到。
 */
import { useDialog } from 'naive-ui';
import { computed, h, onBeforeUnmount, onMounted, ref } from 'vue';
import { api } from '../composables/useConsole';
import type {
  Account,
  AccountList,
  ResampleResult,
  SchedulePlan,
  ScheduleView,
  SpreadPreview,
} from '../types/api';

const dialog = useDialog();

const view = ref<ScheduleView | null>(null);
const plans = ref<SchedulePlan[]>([]);
const accounts = ref<Account[]>([]);
const loading = ref(true);
/// 首次加载成功前禁止保存：此时 plans 是空数组，点保存会用空配置覆盖后端。
const loaded = ref(false);
const busy = ref(false);
const msg = ref('');
const msgKind = ref<'ok' | 'warn' | 'err'>('ok');
const spread = ref<SpreadPreview | null>(null);
const spreadStart = ref('');
/// 预填只做一次：之后刷新不覆盖用户改过的起始时刻。
let startInited = false;
const addUid = ref('');

const gapMin = ref(5);
const graceMin = ref(90);
const dryRun = ref(false);

const statusText: Record<string, string> = {
  pending: '待执行',
  running: '执行中',
  done: '已完成',
  failed: '失败',
  skipped: '已跳过',
  missed: '错过',
  unknown: '状态未知',
};

/// 槽位对应的状态色：成功绿、失败红、跳过黄，其余中性。
function statusClass(status?: string): string {
  if (status === 'done') return 'ok';
  if (status === 'failed') return 'err';
  if (status === 'skipped' || status === 'missed' || status === 'unknown') return 'warn';
  return '';
}

function setMsg(text: string, kind: 'ok' | 'warn' | 'err' = 'ok'): void {
  msg.value = text;
  msgKind.value = kind;
}

function accountLabel(plan: SchedulePlan): string {
  const a = plan.account;
  if (!a) return plan.uid;
  return a.name || a.username || a.id;
}

/// 学期目标达成后调度器每天都写 `skipped`，界面直接显示「已达标」。
function statusLabel(plan: SchedulePlan): string {
  const e = plan.today;
  if (!e) return '今日未触发';
  if (e.status === 'skipped' && e.reason.includes('学期目标已达成')) return '已达标';
  return statusText[e.status] || e.status;
}

function hhmmToMin(s: string): number {
  const [h, m] = s.split(':').map(Number);
  if (!Number.isFinite(h) || !Number.isFinite(m)) return -1;
  return h * 60 + m;
}

function fmtMin(v: number): string {
  const x = ((v % 1440) + 1440) % 1440;
  return `${String(Math.floor(x / 60)).padStart(2, '0')}:${String(x % 60).padStart(2, '0')}`;
}

interface Footer {
  text: string;
  bad: boolean;
  hint: string;
}

/// 页脚：首末槽位、共同窗口与间隔，越界时给出可用起始区间。
const footer = computed<Footer | null>(() => {
  const data = view.value;
  const enabled = plans.value.filter((p) => p.enabled);
  if (!data || !enabled.length) return null;
  const slots = enabled
    .map((p) => hhmmToMin(p.slot))
    .filter((m) => m >= 0)
    .sort((a, b) => a - b);
  const unknown = enabled.filter((p) => !data.windows[p.uid]).length;
  const tail = unknown ? ` · ${unknown} 个账号窗口未知` : '';
  if (!slots.length) return { text: '槽位格式不对', bad: true, hint: '' };

  const first = slots[0];
  const last = slots[slots.length - 1];
  const win = data.commonWindow;
  const over = last - (hhmmToMin(win.end) - 5);
  if (over > 0) {
    const range = data.spreadStart;
    const hint = range
      ? range.feasible
        ? `起始时刻可用区间 ${range.lo}-${range.hi}`
        : `窗口不足以排下当前账号数：需 ${range.need} 分钟，可用 ${range.have} 分钟`
      : '';
    return {
      text: `首条 ${fmtMin(first)} · 末条 ${fmtMin(last)} · 晚于窗口上界 ${win.end} 共 ${over} 分钟${tail}`,
      bad: true,
      hint,
    };
  }
  const gapText = Number.isFinite(gapMin.value) ? String(gapMin.value) : '—';
  return {
    text: `首条 ${fmtMin(first)} · 末条 ${fmtMin(last)} · 窗口 ${win.start}–${win.end} · 间隔 ${gapText} 分钟${tail}`,
    bad: false,
    hint: '',
  };
});

function setAllEnabled(on: boolean): void {
  for (const p of plans.value) p.enabled = on;
  setMsg(on ? '已全部启用，保存后生效' : '已全部停用，保存后生效');
}

/// 不在计划里的账号，供「加入计划」下拉使用。
const available = computed(() =>
  accounts.value.filter((a) => !plans.value.some((p) => p.uid === a.id)),
);

function applyView(data: ScheduleView): void {
  view.value = data;
  gapMin.value = data.gapMin;
  graceMin.value = data.graceMin;
  dryRun.value = data.dryRun;
  plans.value = data.plans.map((p) => ({ ...p }));
  // 起始时刻由后端按窗口和时长算出，只在首次加载时预填，之后保留用户输入。
  if (!startInited) {
    if (data.spreadStart?.suggested) spreadStart.value = data.spreadStart.suggested;
    startInited = true;
  }
}

async function load(): Promise<void> {
  loading.value = true;
  try {
    const [data, list] = await Promise.all([
      api.get<ScheduleView>('/api/schedules'),
      api.get<AccountList>('/api/accounts'),
    ]);
    applyView(data);
    accounts.value = list.accounts || [];
    if (data.loadError) {
      loaded.value = false;
      setMsg(`计划文件不可用，调度器已暂停：${data.loadError}`, 'err');
    } else {
      loaded.value = true;
    }
  } catch (e) {
    loaded.value = false;
    setMsg((e as Error).message, 'err');
  } finally {
    loading.value = false;
  }
}

/// 新加入的计划先用文档给的兜底区间；历史采样走「按历史重采样」。
function newPlan(account: Account): SchedulePlan {
  return {
    uid: account.id,
    enabled: true,
    slot: '07:00',
    daysOfWeek: '1-7',
    startDate: '',
    endDate: '',
    targetKm: 0,
    minKm: 1,
    minMin: 20,
    distanceLo: 3.6,
    distanceHi: 4.4,
    durationLo: 20,
    durationHi: 34,
    mode: 'stadium_spatial',
    lane: 1,
    runMode: 1,
    sportType: 1,
    paceMin: 4,
    paceMax: 9,
    account: {
      id: account.id,
      name: account.label,
      username: account.username,
      loggedIn: !!account.loggedIn,
    },
    today: null,
  };
}

function addPlan(): void {
  const account = accounts.value.find((a) => a.id === addUid.value);
  if (!account) {
    setMsg('先选择一个账号', 'warn');
    return;
  }
  plans.value.push(newPlan(account));
  addUid.value = '';
  setMsg('已加入列表，保存后生效');
}

function removePlan(uid: string): void {
  plans.value = plans.value.filter((p) => p.uid !== uid);
  setMsg('已移出列表，保存后生效');
}

async function save(): Promise<void> {
  if (busy.value || !loaded.value) return;
  // 输入框清空时 v-model.number 会给出空串，先拦下再发请求。
  if (!Number.isFinite(gapMin.value) || gapMin.value < 1 || gapMin.value > 60) {
    setMsg('提交间隔需在 1~60 分钟之间', 'warn');
    return;
  }
  if (!Number.isFinite(graceMin.value) || graceMin.value < 0 || graceMin.value > 240) {
    setMsg('宽限需在 0~240 分钟之间', 'warn');
    return;
  }
  busy.value = true;
  setMsg('保存中…');
  try {
    await api.post('/api/schedules', {
      gapMin: gapMin.value,
      graceMin: graceMin.value,
      dryRun: dryRun.value,
      plans: plans.value.map((p) => ({
        uid: p.uid,
        enabled: p.enabled,
        slot: p.slot,
        daysOfWeek: p.daysOfWeek,
        startDate: p.startDate,
        endDate: p.endDate,
        targetKm: p.targetKm,
        minKm: p.minKm,
        minMin: p.minMin,
        distanceLo: p.distanceLo,
        distanceHi: p.distanceHi,
        durationLo: p.durationLo,
        durationHi: p.durationHi,
        mode: p.mode,
        lane: p.lane,
        runMode: p.runMode,
        sportType: p.sportType,
        paceMin: p.paceMin,
        paceMax: p.paceMax,
      })),
    });
    setMsg('已保存');
    await load();
  } catch (e) {
    setMsg((e as Error).message, 'err');
  } finally {
    busy.value = false;
  }
}

async function previewSpread(): Promise<void> {
  try {
    const body: { gapMin: number; start?: string } = { gapMin: gapMin.value };
    // 留空表示「按后端默认」；回包会把实际用的起始时刻带回来。
    if (spreadStart.value) body.start = spreadStart.value;
    spread.value = await api.post<SpreadPreview>('/api/schedules/spread', body);
    if (!spreadStart.value && spread.value.start) spreadStart.value = spread.value.start;
    if (spread.value.dropped.length) {
      setMsg(
        `排下 ${spread.value.placed.length} 个，${spread.value.dropped.length} 个排不下`,
        'warn',
      );
    } else {
      setMsg(`排下 ${spread.value.placed.length} 个`, 'ok');
    }
  } catch (e) {
    setMsg((e as Error).message, 'err');
  }
}

/// 把预览槽位写回本列表，仍需点「保存」。
function applySpread(): void {
  if (!spread.value) return;
  for (const p of spread.value.placed) {
    const plan = plans.value.find((x) => x.uid === p.uid);
    if (plan) plan.slot = p.slot;
  }
  setMsg('已回填槽位，确认后点「保存」', 'warn');
  spread.value = null;
}

async function runNow(plan: SchedulePlan): Promise<void> {
  if (busy.value) return;
  const ok = await new Promise<boolean>((resolve) => {
    dialog.warning({
      title: '立即执行',
      content: () =>
        h(
          'div',
          { style: 'white-space: pre-wrap' },
          `现在就为 ${accountLabel(plan)} 提交一次？\n\n会走与定时相同的检查：学期目标、今日已有记录、静默窗口。提交后不可撤回。`,
        ),
      positiveText: '提交',
      negativeText: '取消',
      onPositiveClick: () => resolve(true),
      onNegativeClick: () => resolve(false),
      onClose: () => resolve(false),
      onMaskClick: () => resolve(false),
    });
  });
  if (!ok) return;
  busy.value = true;
  setMsg('提交中，别关页面…');
  try {
    const r = await api.post<{ status: string; summary?: string }>(
      `/api/schedules/${encodeURIComponent(plan.uid)}/run-now`,
    );
    setMsg(r.summary || `已完成（${statusText[r.status] || r.status}）`);
    await load();
  } catch (e) {
    setMsg((e as Error).message, 'err');
  } finally {
    busy.value = false;
  }
}

async function skip(plan: SchedulePlan): Promise<void> {
  if (busy.value) return;
  busy.value = true;
  try {
    await api.post(`/api/schedules/${encodeURIComponent(plan.uid)}/skip`);
    setMsg(`${accountLabel(plan)}：今天不再尝试`);
    await load();
  } catch (e) {
    setMsg((e as Error).message, 'err');
  } finally {
    busy.value = false;
  }
}

async function resample(): Promise<void> {
  if (busy.value) return;
  busy.value = true;
  setMsg('按历史记录重算距离与时长…');
  try {
    const r = await api.post<ResampleResult>('/api/schedules/resample', {});
    if (r.failed.length) {
      setMsg(
        `更新 ${r.updated.length} 个，失败 ${r.failed.length} 个：${r.failed
          .map((x) => x.reason)
          .slice(0, 3)
          .join('；')}`,
        'warn',
      );
    } else {
      setMsg(`已按历史记录更新 ${r.updated.length} 个计划`);
    }
    await load();
  } catch (e) {
    setMsg((e as Error).message, 'err');
  } finally {
    busy.value = false;
  }
}

function windowText(uid: string): string {
  const w = view.value?.windows?.[uid];
  return w ? `${w.start}–${w.end}` : '窗口未知';
}

function onVisibility(): void {
  if (document.visibilityState === 'visible') void load();
}

/// 解锁或切号后重新拉一次：面板先于口令就绪挂载，首次请求可能被拦。
function onSessionEntered(): void {
  msg.value = '';
  void load();
}

onMounted(() => {
  void load();
  document.addEventListener('visibilitychange', onVisibility);
  document.addEventListener('pace:session-entered', onSessionEntered);
});
onBeforeUnmount(() => {
  document.removeEventListener('visibilitychange', onVisibility);
  document.removeEventListener('pace:session-entered', onSessionEntered);
});
</script>

<template>
  <section class="panel schedule-panel">
    <div class="panel-head">
      <div>
        <h2>定时任务</h2>
        <p>每个账号一条计划；提交按槽位触发，同一台机器上自动错开</p>
        <p class="hint">启用前先停掉系统 crontab 里的旧任务：两边同时运行会让每个账号一天提交两次。</p>
      </div>
      <div class="schedule-actions">
        <button class="ghost small" :disabled="busy || !plans.length" @click="setAllEnabled(true)">
          全部启用
        </button>
        <button class="ghost small" :disabled="busy || !plans.length" @click="setAllEnabled(false)">
          全部停用
        </button>
        <button class="ghost small" :disabled="loading || busy" @click="load">刷新</button>
        <button class="primary small" :disabled="busy || !loaded" @click="save">保存</button>
      </div>
    </div>

    <div class="msg" :class="msg ? msgKind : ''">{{ msg }}</div>
    <div v-if="loading" class="hint"><span class="spin"></span> 读取中…</div>

    <template v-else>
      <div class="schedule-globals fields cols-2">
        <div class="field">
          <label for="sched-gap">提交间隔（分钟）</label>
          <input id="sched-gap" v-model.number="gapMin" type="number" min="1" max="60" step="1" />
        </div>
        <div class="field">
          <label for="sched-grace">宽限（分钟）</label>
          <input id="sched-grace" v-model.number="graceMin" type="number" min="0" max="240" step="5" />
        </div>
        <label class="check">
          <input v-model="dryRun" type="checkbox" />
          干跑（只记计划，不提交）
        </label>
      </div>

      <div class="schedule-spread">
        <label for="sched-start">一键分散起始时刻</label>
        <input id="sched-start" v-model="spreadStart" type="time" />
        <button class="ghost small" :disabled="busy || !plans.length" @click="previewSpread">
          一键分散
        </button>
        <span v-if="spread" class="hint">
          窗口 {{ spread.commonWindow.start }}–{{ spread.commonWindow.end }} ·
          本次排入 {{ spread.placed.length }} 个（时段容量 {{ spread.capacity }}，贪心预览，可手动调整）
          <template v-if="spread.first"> · {{ spread.first }}–{{ spread.last }}</template>
        </span>
      </div>

      <div v-if="spread" class="schedule-preview">
        <div v-for="p in spread.placed" :key="p.uid" class="schedule-preview-row">
          <span>{{ p.uid }}</span><b>{{ p.slot }}</b>
        </div>
        <div v-for="d in spread.dropped" :key="d.uid" class="schedule-preview-row warn">
          <span>{{ d.uid }}</span><b>{{ d.reason }}</b>
        </div>
        <div class="schedule-preview-actions">
          <button class="small" @click="spread = null">取消</button>
          <button class="primary small" @click="applySpread">回填槽位</button>
        </div>
      </div>

      <div class="schedule-add">
        <select v-model="addUid">
          <option value="">选择账号…</option>
          <option v-for="a in available" :key="a.id" :value="a.id">
            {{ a.label || a.username || a.id }}{{ a.loggedIn ? '' : '（未登录）' }}
          </option>
        </select>
        <button class="ghost small" :disabled="!addUid" @click="addPlan">加入计划</button>
        <button class="ghost small" :disabled="busy || !plans.length" @click="resample">
          按历史重采样
        </button>
      </div>

      <div v-if="!plans.length" class="hint">还没有计划。先在上方选择账号加入。</div>

      <div v-for="plan in plans" :key="plan.uid" class="schedule-row">
        <div class="schedule-row-head">
          <label class="check">
            <input v-model="plan.enabled" type="checkbox" />
            启用
          </label>
          <b class="schedule-name">{{ accountLabel(plan) }}</b>
          <span class="hint">{{ plan.uid }}</span>
          <span class="hint">{{ windowText(plan.uid) }}</span>
          <span v-if="plan.today" class="schedule-status" :class="statusClass(plan.today.status)">
            {{ statusLabel(plan) }}
            <template v-if="plan.today.attempts">· 重试 {{ plan.today.attempts }} 次</template>
          </span>
          <span v-else class="schedule-status">今日未触发</span>
          <span class="schedule-row-actions">
            <button class="mini" :disabled="busy" @click="runNow(plan)">立即执行</button>
            <button class="mini ghost" :disabled="busy" @click="skip(plan)">今天跳过</button>
            <button class="mini ghost" :disabled="busy" @click="removePlan(plan.uid)">移出</button>
          </span>
        </div>
        <div v-if="plan.today?.reason || plan.today?.summary" class="schedule-note">
          {{ plan.today.summary || plan.today.reason }}
        </div>
        <div class="schedule-row-fields">
          <label>槽位<input v-model="plan.slot" type="time" /></label>
          <label>星期<input v-model="plan.daysOfWeek" type="text" placeholder="1-7" /></label>
          <label>目标 km<input v-model.number="plan.targetKm" type="number" min="0" step="1" /></label>
          <label>距离下界<input v-model.number="plan.distanceLo" type="number" min="0" step="0.01" /></label>
          <label>距离上界<input v-model.number="plan.distanceHi" type="number" min="0" step="0.01" /></label>
          <label>时长下界<input v-model.number="plan.durationLo" type="number" min="0" step="0.1" /></label>
          <label>时长上界<input v-model.number="plan.durationHi" type="number" min="0" step="0.1" /></label>
          <label>跑法
            <select v-model="plan.mode">
              <option value="stadium_spatial">操场</option>
              <option value="stadium">操场（简化）</option>
              <option value="free">自由路线</option>
              <option value="draw">手绘</option>
            </select>
          </label>
          <label>道次<input v-model.number="plan.lane" type="number" min="1" max="8" step="1" /></label>
        </div>
      </div>

      <div v-if="footer" class="schedule-footer" :class="{ bad: footer.bad }">
        <div>{{ footer.text }}</div>
        <div v-if="footer.hint" class="hint">{{ footer.hint }}</div>
      </div>
    </template>
  </section>
</template>

/* 控制台会话：解锁、身份、状态条与出口/版本自检。
 *
 * 硬性规则：
 *  - 身份只由 boot() 从 /api/me 写入；/api/accounts 里的 current 只作展示。
 *  - 切号时派发 `pace:session-reset`，各面板的请求代次据此递增。
 *  - 状态条全部由这里的响应式状态派生，不再直接改 DOM 文本。
 *  - 控制台口令存 sessionStorage 的 pace_console_token，请求头由 useConsole 注入。
 */
import { computed, ref } from 'vue';
import { km } from '../lib/format';
import type { ConsoleState, EgressIp, Me, RecordRow } from '../types/api';
import { api, currentConsoleToken, probeConsole, rememberConsoleToken } from './useConsole';

type Phase = 'booting' | 'unlock' | 'error' | 'ready';

// 旧版曾把控制台口令直接留在网址里，进入页面先清掉。
try {
  sessionStorage.removeItem('pf_token');
} catch {
  // 隐私模式读不到存储，忽略。
}

const entered = ref(false);
const phase = ref<Phase>('booting');
const bootError = ref('');
const unlockMessage = ref('');
const lockVisible = ref(false);

const sessionId = ref('');
const me = ref<Me | null>(null);
const scopeError = ref('');

const records = ref<RecordRow[] | null>(null);
const lastSubmitMs = ref(0);
const nowMs = ref(Date.now());

const anchorText = ref('配置锚点');
const semesterKm = ref('—');
const semesterGoal = ref('待查询');
const semesterBar = ref(0);
const egressText = ref('出口…');
const egressTitle = ref('');
const versionText = ref('本地控制台');

const hasScope = computed(() => sessionId.value !== '');
const displayName = computed(() => {
  if (!me.value) return '未选择数据范围';
  return me.value.name || me.value.username || '?';
});
const avatar = computed(() => (me.value ? displayName.value.slice(0, 1) : '·'));
const userInfo = computed(() => {
  if (!me.value) {
    return scopeError.value
      ? `当前账号加载失败：${scopeError.value}`
      : '在账号列表点「查看」，选一个账号';
  }
  return (
    [me.value.school ?? me.value.campus_name, me.value.depart, me.value.grade_class]
      .filter(Boolean)
      .join(' · ') || '—'
  );
});
const userInfoTitle = computed(() => (me.value ? '' : scopeError.value));

function fmtCountdown(sec: number): string {
  const s = Math.max(0, Math.ceil(sec));
  return `${String(Math.floor(s / 60)).padStart(2, '0')}:${String(s % 60).padStart(2, '0')}`;
}

/// 今日里程：startTime 服务端有秒和毫秒两种口径，跨过午夜按当前日期重算。
function sumTodayKm(rows: RecordRow[], now: number): number {
  const today = new Date(now);
  let sum = 0;
  for (const r of rows) {
    const st = Number(r.startTime ?? r.start_time) || 0;
    if (!st) continue;
    const d = new Date(st < 1e12 ? st * 1000 : st);
    if (
      d.getFullYear() !== today.getFullYear() ||
      d.getMonth() !== today.getMonth() ||
      d.getDate() !== today.getDate()
    ) {
      continue;
    }
    sum += km(r, 'totalDistance', 'totalDis', 'total_distance', 'distance');
  }
  return sum;
}

const todayKm = computed(() => (records.value ? sumTodayKm(records.value, nowMs.value) : -1));
const countdownLeft = computed(() =>
  lastSubmitMs.value ? 600 - (nowMs.value - lastSubmitMs.value) / 1000 : 0,
);
const countdownText = computed(() => {
  if (!lastSubmitMs.value) return '可提交';
  return countdownLeft.value > 0 ? `${fmtCountdown(countdownLeft.value)} 后可提交` : '可提交';
});
const todayText = computed(() => {
  if (todayKm.value > 0) return `已跑 ${todayKm.value.toFixed(2)} km`;
  if (todayKm.value < 0) return lastSubmitMs.value > 0 ? countdownText.value : '—';
  return countdownText.value;
});
const todayState = computed(() => {
  if (todayKm.value > 0) return 'done';
  // 记录还没回来且没有冷却信息时保持未知，不能先宣称「可提交」。
  if (todayKm.value < 0 && !lastSubmitMs.value) return '';
  if (!lastSubmitMs.value || countdownLeft.value <= 0) return 'ready';
  return '';
});

let clock: ReturnType<typeof setInterval> | null = null;

function startClock(): void {
  if (clock) return;
  nowMs.value = Date.now();
  clock = setInterval(() => {
    nowMs.value = Date.now();
    syncAnchor();
  }, 1000);
}

function stopClock(): void {
  if (clock) {
    clearInterval(clock);
    clock = null;
  }
}

/// 锚点文字只从输入框派生；地图点选、围栏切换与手动输入最终都反映到这里。
function syncAnchor(): void {
  const lat = (document.getElementById('llLat') as HTMLInputElement | null)?.value.trim() || '';
  const lng = (document.getElementById('llLng') as HTMLInputElement | null)?.value.trim() || '';
  anchorText.value = lat && lng ? `${lat}, ${lng}` : '配置锚点';
}

/// 唯一允许写锚点输入框的入口：地图点选、围栏切换都走它。
function setAnchor(lat: number, lng: number, coord?: string | null): void {
  if (!Number.isFinite(lat) || !Number.isFinite(lng)) return;
  const latEl = document.getElementById('llLat') as HTMLInputElement | null;
  const lngEl = document.getElementById('llLng') as HTMLInputElement | null;
  if (latEl) latEl.value = lat.toFixed(6);
  if (lngEl) lngEl.value = lng.toFixed(6);
  if (coord) {
    const coordEl = document.getElementById('llCoord') as HTMLInputElement | null;
    if (coordEl) coordEl.value = coord;
  }
  syncAnchor();
}

function clearAnchor(): void {
  const latEl = document.getElementById('llLat') as HTMLInputElement | null;
  const lngEl = document.getElementById('llLng') as HTMLInputElement | null;
  if (latEl) latEl.value = '';
  if (lngEl) lngEl.value = '';
  syncAnchor();
}

function reloadRecords(): void {
  document.dispatchEvent(new CustomEvent('pace:records-reload'));
}

function reloadAll(): void {
  reloadRecords();
  document.dispatchEvent(new CustomEvent('pace:accounts-reload', { detail: { force: true } }));
}

function setTodayRecords(rows: RecordRow[]): void {
  records.value = rows;
  nowMs.value = Date.now();
}

function setCountdown(ms: number): void {
  lastSubmitMs.value = Number(ms) || 0;
  nowMs.value = Date.now();
  startClock();
}

function setSemesterStatus(done: number, target: number): void {
  semesterKm.value = `${(done / 1000).toFixed(2)} km`;
  semesterGoal.value = target > 0 ? `/ ${(target / 1000).toFixed(1)} km` : '目标未下发';
  semesterBar.value = target > 0 ? Math.min(100, (done / target) * 100) : 0;
}

/// 账号切换时把状态条恢复成未知，避免查询失败仍显示上一账号的数据。
function resetAccountStatus(): void {
  records.value = null;
  lastSubmitMs.value = 0;
  nowMs.value = Date.now();
  semesterKm.value = '—';
  semesterGoal.value = '待查询';
  semesterBar.value = 0;
  // 学期与记录面板按这个事件递增代次并清空内容。
  document.dispatchEvent(new CustomEvent('pace:session-reset'));
}

function applySession(next: Me | null): void {
  const nextId = next?.id || next?.uid || '';
  if (nextId === sessionId.value) return;
  sessionId.value = nextId;
  resetAccountStatus();
}

/// 工作台有数据范围时：写身份、加载该账号的记录。
function enter(next: Me): void {
  applySession(next);
  me.value = next;
  scopeError.value = '';
  window.paceCloseRunReview?.();
  entered.value = true;
  phase.value = 'ready';
  reloadRecords();
  void loadEgress();
  syncAnchor();
  document.dispatchEvent(
    new CustomEvent('pace:session-entered', { detail: { id: sessionId.value } }),
  );
}

/// 工作台没有数据范围时：账号列表与提交表单仍在，只是数据面板空着。
function enterWorkspace(reason: string): void {
  applySession(null);
  me.value = null;
  scopeError.value = reason || '';
  window.paceCloseRunReview?.();
  entered.value = true;
  phase.value = 'ready';
  reloadRecords();
  void loadEgress();
  syncAnchor();
  document.dispatchEvent(new CustomEvent('pace:session-cleared'));
}

/// 出口 IP 自检：失败显示「出口未知」，不阻塞提交，也不弹错。
async function loadEgress(): Promise<void> {
  try {
    const r = await api.get<EgressIp>('/api/egress-ip');
    if (r?.ip) {
      egressText.value = `出口 ${r.ip}`;
      egressTitle.value = `提交出口 IP（探测源 ${r.source}）。归属地和学校不在同城时，记录的 IP 特征会异常——同类工具成片被封的直接原因。`;
    } else {
      egressText.value = '出口未知';
      egressTitle.value = '公网出口探测失败（不影响提交，可忽略；有代理或断外网时常见）';
    }
  } catch {
    egressText.value = '出口未知';
    egressTitle.value = '公网出口探测失败（不影响提交，可忽略）';
  }
}

/// 构建号以 /api/health 为准；纯静态预览拿不到时保持「本地控制台」。
async function loadVersion(): Promise<void> {
  try {
    const r = await api.get<{ version?: string }>('/api/health');
    if (r?.version) versionText.value = `v${r.version} · 本地控制台`;
  } catch {
    // 无后端：保留默认文案。
  }
}

function isConsoleAuthError(e: unknown): boolean {
  return (
    typeof e === 'object' &&
    e !== null &&
    (e as { status?: number }).status === 401 &&
    (e as { kind?: string }).kind === 'console_auth'
  );
}

function errorText(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}

function showUnlock(rejected: boolean): void {
  entered.value = false;
  phase.value = 'unlock';
  unlockMessage.value = rejected ? '控制台口令不正确，请重试' : '';
  rememberConsoleToken('');
}

function showBootError(message: string): void {
  entered.value = false;
  phase.value = 'error';
  bootError.value = message || '无法连接后端';
}

async function boot(candidate?: string): Promise<void> {
  let ws: ConsoleState;
  try {
    ws = await probeConsole(candidate);
  } catch (e) {
    if (isConsoleAuthError(e)) {
      showUnlock(!!(candidate || currentConsoleToken()));
      return;
    }
    showBootError(errorText(e));
    return;
  }
  if (candidate) rememberConsoleToken(candidate);
  lockVisible.value = !!ws.consoleAuth;
  entered.value = true;
  phase.value = 'ready';

  let next: Me | null = null;
  let reason = '';
  if (ws.current) {
    try {
      next = await api.get<Me>('/api/me');
    } catch (e) {
      // 控制台入口已经通过；当前账号的会话失效交给账号行显示「重登」，
      // 不能因此把整个工作台换成登录页。
      if (isConsoleAuthError(e)) {
        showUnlock(!!currentConsoleToken());
        return;
      }
      reason = errorText(e);
    }
  }
  if (next) enter(next);
  else enterWorkspace(reason);
  // 账号概况有 90 秒缓存；boot 只补列表状态，不逐个强刷上游。
  document.dispatchEvent(new CustomEvent('pace:accounts-reload', { detail: { force: false } }));
}

/// 退出当前账号：服务端可能没确认，调用方负责把后果告诉用户。
async function logoutAccount(): Promise<boolean> {
  const r = await api.post<{ remoteLogout?: boolean }>('/api/logout');
  await boot();
  return !!r.remoteLogout;
}

/// 锁定只清本机保存的口令；账号会话留在服务端，解锁后还在。
function lockConsole(): void {
  rememberConsoleToken('');
  location.reload();
}

function onRecordsLoaded(event: Event): void {
  const detail = (event as CustomEvent<{ rows?: RecordRow[] }>).detail;
  setTodayRecords(detail?.rows || []);
}

function onSemesterStatus(event: Event): void {
  const detail = (event as CustomEvent<{ done?: number; target?: number }>).detail;
  setSemesterStatus(Number(detail?.done) || 0, Number(detail?.target) || 0);
}

document.addEventListener('pace:records-loaded', onRecordsLoaded);
document.addEventListener('pace:semester-status', onSemesterStatus);

export function useConsoleSession() {
  return {
    entered,
    phase,
    bootError,
    unlockMessage,
    lockVisible,
    sessionId,
    me,
    hasScope,
    displayName,
    avatar,
    userInfo,
    userInfoTitle,
    todayText,
    todayState,
    anchorText,
    semesterKm,
    semesterGoal,
    semesterBar,
    egressText,
    egressTitle,
    versionText,
    sessionUid: (): string => sessionId.value,
    boot,
    logoutAccount,
    lockConsole,
    reloadAll,
    setCountdown,
    setTodayRecords,
    setSemesterStatus,
    syncAnchor,
    setAnchor,
    clearAnchor,
    startClock,
    stopClock,
    loadVersion,
  };
}

/// 供非组件模块按需取用；返回值与组件里的会话是同一份状态。
export const sessionUid = (): string => sessionId.value;
export const sessionDisplayName = (): string => displayName.value;

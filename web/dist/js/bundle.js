/* 基础工具、API 封装与登录。由 index.html 以 <script src="/js/core.js"> 引入，
 * 经 STATIC_ASSETS 静态路由下发。经典 script 按骨架里的引用顺序执行且共享
 * 全局词法作用域：后面文件的顶层语句直接引用这里的绑定（const/let 不提升），
 * 骨架里的引用顺序不能动。 */
/* 去掉旧书签里的口令参数，避免页面继续携带它。原来是 index.html 头部的
 * 内联 <script>，改成 CSP `script-src 'self'` 之后内联脚本会被拦，挪到这里
 * （bundle 在页尾执行，这一步只是一次 URL 清理，不依赖执行时机）。 */
(() => {
  const url = new URL(location.href);
  if (url.searchParams.has('token')) {
    url.searchParams.delete('token');
    try { history.replaceState(null, '', url.href); }
    catch (_) { location.replace(url.href); }
  }
})();
const $ = id => document.getElementById(id);
/* 地图和 Canvas 上的颜色也要走令牌，但 Leaflet 是把 color 写进 SVG 的属性里，
   那里 var() 不生效，所以在运行期把令牌解析成真实色值再传进去。 */
const tok = n => getComputedStyle(document.documentElement).getPropertyValue(n).trim();
/* 验证过的控制台口令保存在当前标签页，并通过 X-Pace-Token 请求头传递。 */
const CONSOLE_TOKEN_KEY = 'pace_console_token';
let consoleToken = '';
try {
  sessionStorage.removeItem('pf_token'); // 旧版曾直接保存网址中的口令
  consoleToken = sessionStorage.getItem(CONSOLE_TOKEN_KEY) || '';
} catch (_) {}
function rememberConsoleToken(token) {
  consoleToken = token;
  try {
    if (token) sessionStorage.setItem(CONSOLE_TOKEN_KEY, token);
    else sessionStorage.removeItem(CONSOLE_TOKEN_KEY);
  } catch (_) {}
}
const authHeaders = () => (consoleToken ? { 'X-Pace-Token': consoleToken } : {});
/* 单个请求的超时：上游挂起时 fetch 会一直挂着，按钮停在 busy 态无法恢复；
   到点主动 abort，抛出明确的超时文案，而不是无限等待。
   取值要盖住最慢的合法请求：批量跑/单场提交里包含路网与瓦片拉取，串行时
   可能几十秒才返回。定太短（60s）会把"服务端还在提交、前端已判超时"变成
   用户重试导致的重复提交。 */
const API_TIMEOUT_MS = 180000;
const api = async (url, opt) => {
  const ctrl = new AbortController();
  const timer = setTimeout(() => ctrl.abort(), API_TIMEOUT_MS);
  let r;
  try {
    r = await fetch(url, {
      ...(opt || {}),
      mode: 'same-origin',
      signal: ctrl.signal,
      headers: { ...authHeaders(), ...((opt && opt.headers) || {}) }
    });
  } catch (e) {
    clearTimeout(timer);
    if (e && e.name === 'AbortError') throw new Error('请求超时：后端长时间无响应，请刷新重试');
    throw new Error('网络请求失败：' + ((e && e.message) || e));
  }
  clearTimeout(timer);
  // 非 JSON 响应（网关错误页、空体、被代理截断）不能让 `r.json()` 抛
  // SyntaxError——那句 "Unexpected token u in JSON at position 0" 用户看不懂。
  // 把状态码和 content-type 带出来，至少能判断是「服务挂了」还是「路由错了」。
  const j = await r.json().catch(() => null);
  if (!j) {
    const error = new Error(`HTTP ${r.status}：响应不是 JSON（${r.headers.get('content-type') || '无 content-type'}）`);
    if (!r.ok) error.status = r.status;
    throw error;
  }
  if (!r.ok || !j.ok) {
    const error = new Error(j.error || '请求失败');
    error.status = r.status;
    error.kind = j.kind;
    throw error;
  }
  return j.data;
};
/* 按钮进入/退出「进行中」态：禁用 + 转圈，避免连点重复提交 */
const busy = (btn, on) => { if (btn) { btn.classList.toggle('busy', on); btn.disabled = on; } };

/* 构建号：从 /api/health 取真实版本号。
   原来这里写死 `9077a37 · 11-06 09:34`，早就和 HEAD 对不上了。
   纯静态预览（没起服务）时请求会失败，保持「本地控制台」不变。 */
(async () => {
  try {
    const r = await fetch('/api/health', { cache: 'no-store' });
    const j = await r.json();
    const v = j && (j.version || (j.data && j.data.version));
    if (!v) return;
    const text = `v${v} · 本地控制台`;
    ['buildTag', 'loginTag'].forEach(id => { const el = $(id); if (el) el.textContent = text; });
  } catch (_) { /* 无后端：留默认文案 */ }
})();

/* ---------- 密码显示开关 ---------- */
/* 浏览器自带的显示按钮只在输入框聚焦且非空时出现；换成常驻按钮，空密码也能先切换。 */
document.querySelectorAll('[data-pw-toggle]').forEach(btn => {
  const input = $(btn.dataset.pwToggle);
  if (!input) return;
  const sync = () => {
    const shown = input.type === 'text';
    const label = shown ? '隐藏密码' : '显示密码';
    btn.setAttribute('aria-pressed', String(shown));
    btn.setAttribute('aria-label', label);
    btn.title = label;
  };
  btn.addEventListener('click', () => {
    const show = input.type === 'password';
    input.type = show ? 'text' : 'password';
    sync();
    // 切换后把光标留在末尾，接着输入不会跳回开头。
    const end = input.value.length;
    input.focus({ preventScroll: true });
    try { input.setSelectionRange(end, end); } catch (_) {}
  });
  sync();
});

/* ---------- 深浅色主题 ---------- */
/* 首屏的 data-theme 已由 /js/theme-boot.js 在样式生效前写好；这里负责按钮、
 * 手动覆盖与「未手动选择时跟随系统变化」。KEY 与 theme-boot.js 保持一致。
 * 登录页、账号选择器和顶栏各有一个开关，图标只在这里写一份。 */
const THEME_KEY = 'pace.theme';
const THEME_ICONS =
  '<svg class="theme-sun" viewBox="0 0 24 24" aria-hidden="true"><path d="M12 7a5 5 0 1 0 0 10 5 5 0 0 0 0-10Zm0-5v2m0 16v2M2 12h2m16 0h2M4.9 4.9l1.4 1.4m11.4 11.4 1.4 1.4M19.1 4.9l-1.4 1.4M6.3 17.7l-1.4 1.4" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"/></svg>' +
  '<svg class="theme-moon" viewBox="0 0 24 24" aria-hidden="true"><path d="M20.5 14.3A8.5 8.5 0 0 1 9.7 3.5a8.5 8.5 0 1 0 10.8 10.8Z"/></svg>';
const savedTheme = () => {
  try {
    const v = localStorage.getItem(THEME_KEY);
    return v === 'light' || v === 'dark' ? v : '';
  } catch (_) { return ''; }
};
/* 账号选择器是登录后动态渲染的，按钮会晚于初始化出现；统一按属性同步。 */
function syncThemeButtons(light) {
  document.querySelectorAll('[data-theme-toggle]').forEach(btn => {
    if (!btn.querySelector('svg')) btn.innerHTML = THEME_ICONS;
    btn.setAttribute('aria-pressed', String(light));
    btn.setAttribute('aria-label', light ? '切换到深色主题' : '切换到浅色主题');
  });
}
function applyTheme(theme) {
  document.documentElement.setAttribute('data-theme', theme);
  syncThemeButtons(theme === 'light');
}
document.addEventListener('click', e => {
  const btn = e.target && e.target.closest && e.target.closest('[data-theme-toggle]');
  if (!btn) return;
  const next = document.documentElement.getAttribute('data-theme') === 'light' ? 'dark' : 'light';
  applyTheme(next);
  try { localStorage.setItem(THEME_KEY, next); } catch (_) {}
});
applyTheme(document.documentElement.getAttribute('data-theme') === 'light' ? 'light' : 'dark');
if (window.matchMedia) {
  const mq = window.matchMedia('(prefers-color-scheme: light)');
  const follow = e => { if (!savedTheme()) applyTheme(e.matches ? 'light' : 'dark'); };
  if (mq.addEventListener) mq.addEventListener('change', follow);
}

/* ---------- 进入主界面 ---------- */
/* 记录列表与详情由 Vue 渲染：这里只通知它刷新，拉完再把行数据回传给状态条。 */
const reloadRecords = () => document.dispatchEvent(new CustomEvent('pace:records-reload'));

/// 工作台有数据范围时：写身份、加载该账号的记录。
function enter(me) {
  // 身份只在这里落库；换号时 applySession 负责递增代次并清空上一账号的状态。
  applySession(me);
  // 账号变化后旧确认作废，避免弹层里的账号和实际提交账号不一致。
  window.paceCloseRunReview?.();
  $('login').style.display = 'none';
  $('app').style.display = 'block';
  $('ava').textContent = (me.name || me.username || '?').slice(0, 1);
  $('uname').textContent = me.name || me.username;
  const info = $('uinfo');
  info.textContent = [me.campus_name, me.depart, me.grade_class].filter(Boolean).join(' · ') || '—';
  info.title = '';
  window.paceInitMap?.();
  reloadRecords();
  loadEgress();
  // 身份变化时 applySession 已清空状态；这里统一重绘一次，避免各写入点自己记得同步。
  renderStatus();
  syncScopeControls();
  document.dispatchEvent(new CustomEvent('pace:session-entered', { detail: { id: sessionUid() } }));
}

/// 工作台没有数据范围时：账号列表和提交表单都在，只是数据面板空着。
/// `reason` 非空表示当前账号身份加载失败，把它露在状态条上，避免像按钮失灵。
function enterWorkspace(reason) {
  applySession(null);
  window.paceCloseRunReview?.();
  $('login').style.display = 'none';
  $('app').style.display = 'block';
  $('ava').textContent = '·';
  $('uname').textContent = '未选择数据范围';
  const info = $('uinfo');
  info.textContent = reason
    ? `当前账号加载失败：${reason}`
    : '在账号列表点「查看」，选一个账号';
  info.title = reason || '';
  reloadRecords();
  window.paceInitMap?.();
  loadEgress();
  renderStatus();
  syncScopeControls();
  document.dispatchEvent(new CustomEvent('pace:session-cleared'));
}

/// 数据范围决定退出账号、提交、查学期是否可用；账号管理不受它影响。
function syncScopeControls() {
  const out = $('logout');
  if (out) out.disabled = !sessionUid();
}

/// 数据面板的入口守卫：没有范围时先让用户选账号，而不是等上游返回 401。
function syncSemesterStatus(done, target) {
  const km = $('statKm');
  const goal = $('statGoal');
  const bar = $('statBar');
  if (km) km.textContent = `${(done / 1000).toFixed(2)} km`;
  if (goal) goal.textContent = target > 0 ? `/ ${(target / 1000).toFixed(1)} km` : '目标未下发';
  if (bar) bar.style.width = `${target > 0 ? Math.min(100, done / target * 100) : 0}%`;
}

/* 出口 IP 自检（#10）：亮出提交时服务端用的公网出口 IP，不伪造、不选路。
   IP 字符串来自外部接口，只走 textContent/title，不进 innerHTML。
   失败显示「出口未知」——它是自检项，不影响提交，也不弹错。 */
async function loadEgress() {
  const t = $('egressTag');
  if (!t) return;
  try {
    const j = await api('/api/egress-ip');
    if (j && j.ok) {
      t.textContent = '出口 ' + j.ip;
      t.title = '提交出口 IP（探测源 ' + j.source + '）。归属地和学校不在同城时，记录的 IP 特征会异常——同类工具成片被封的直接原因。';
    } else {
      t.textContent = '出口未知';
      t.title = '公网出口探测失败（不影响提交，可忽略；有代理或断外网时常见）';
    }
  } catch (_) {
    t.textContent = '出口未知';
    t.title = '公网出口探测失败（不影响提交，可忽略）';
  }
}
$('logout').onclick = async () => {
  // 退出账号 = 只结束当前账号的上游会话，保留密码与其他账号；控制台不退出。
  // 顶栏的「锁定」才是离开系统的动作（仅配置了控制台口令时出现）。
  if (!sessionUid() || $('logout').disabled) return;
  const btn = $('logout');
  btn.disabled = true;
  btn.textContent = '退出中…';
  try {
    const r = await api('/api/logout', {
      method: 'POST',
      cache: 'no-store'
    });
    // 服务端可能没确认（网络/接口失败）。本地照清，但得让用户知道会话
    // 还活着——不说一声，半小时内重登就会撞 10121 锁一小时。
    if (!r.remoteLogout) {
      alert('本地已退出，但服务端没有确认（网络或接口失败）。\n半小时内别重登，否则可能被锁一小时。');
    }
  } catch (e) {
    alert('退出账号失败：' + e.message);
    btn.disabled = false;
    btn.textContent = '退出账号';
    return;
  }
  btn.textContent = '退出账号';
  await boot();
};

$('lock').onclick = () => {
  // 只清本机保存的控制台口令；账号会话留在服务端，解锁后还在。
  rememberConsoleToken('');
  location.reload();
};

$('reload').onclick = () => {
  reloadRecords();
  document.dispatchEvent(new CustomEvent('pace:accounts-reload'));
};

/* ---------- 记分跑：学期进度（设置面板由 Vue 组件渲染） ---------- */
$('semBtn').onclick = () => {
  const btn = $('semBtn');
  if (!sessionUid()) {
    document.dispatchEvent(new CustomEvent('pace:semester-message', {
      detail: { text: '先在账号列表点「查看」，选择要查询的账号', error: true }
    }));
    return;
  }
  btn.disabled = true;
  document.dispatchEvent(new CustomEvent('pace:semester-query'));
};
// 组件查完学期后把结果交给状态条；状态条迁到 Vue 后这层桥接一起删除。
document.addEventListener('pace:semester-status', e => {
  syncSemesterStatus(e.detail.done, e.detail.target);
});
document.addEventListener('pace:semester-settled', () => {
  const btn = $('semBtn');
  if (btn) btn.disabled = false;
});

/* 「更多状态」是 details，默认点外面不会收起；点空白或按 Esc 关掉。 */
document.addEventListener('click', e => {
  const more = document.querySelector('.status-more');
  if (more && more.open && !more.contains(e.target)) more.open = false;
});
document.addEventListener('keydown', e => {
  if (e.key !== 'Escape') return;
  const more = document.querySelector('.status-more');
  if (more && more.open) more.open = false;
});


;
/* 会话核心：账号身份、异步代次与状态条派生。
 *
 * 硬性规则：
 *  - 身份只由 applySession() 从 /api/me 写入；/api/accounts 不得改写身份。
 *  - 账号相关异步先取 sessionToken()，写回前用 sessionIsCurrent() 校验。
 *  - 状态条只由 renderStatus() 重绘；锚点输入框只由 setAnchor()/clearAnchor() 写。
 * 加载顺序见 core.js 头注释：本文件排在 core 之后、业务脚本之前。
 */
let sessionId = '';
let sessionEpoch = 0;

/// 应用 /api/me 的身份。`me` 为空表示工作台没有数据范围：
/// 同样递增代次、清掉上一账号的状态，让在途响应全部作废。
function applySession(me) {
  const nextId = (me && (me.id || me.uid)) || '';
  if (nextId === sessionId) return;
  sessionId = nextId;
  sessionEpoch += 1;
  // 状态条、学期面板属于上一账号，先清空；查询失败时宁可显示未知。
  resetAccountStatus();
}

/// 发起账号相关请求时记下当前代次。
function sessionToken() {
  return sessionEpoch;
}

/// 响应回来时，账号是否仍是发起请求时的那个。
function sessionIsCurrent(token) {
  return token === sessionEpoch;
}

/// 当前账号 id。提交前核对、测试断言都走这里。
function sessionUid() {
  return sessionId;
}

/* ---------- 账号状态：全部由会话派生 ---------- */
let statusLastSubmitMs = 0;
// 今天已有记录的里程。-1 表示记录还没加载，0 表示今天没跑。
let statusTodayKm = -1;
let statusCountdownTimer = null;
// 记录缓存：跨过午夜后要按新日期重算「今日」，不能一直用加载时的结果。
let statusRows = null;

function fmtCountdown(sec) {
  const s = Math.max(0, Math.ceil(sec));
  return `${String(Math.floor(s / 60)).padStart(2, '0')}:${String(s % 60).padStart(2, '0')}`;
}

/// 状态条唯一的重绘入口：今日里程、提交冷却、锚点文字都从这里出。
function renderStatus() {
  const el = $('statCountdownValue');
  const box = $('statCountdown');
  if (!el) return;
  // 定时器会跨过午夜；按缓存的记录重算，避免昨天的里程挂到新的一天。
  if (statusRows) statusTodayKm = sumTodayKm(statusRows);
  box?.classList.remove('done');
  // 今日记录优先于 600 秒冷却：已经跑过就不该再显示「可提交」。
  if (statusTodayKm > 0) {
    el.textContent = `已跑 ${statusTodayKm.toFixed(2)} km`;
    box?.classList.add('done');
    box?.classList.remove('ready');
  } else if (statusTodayKm < 0) {
    // 记录还没回来。没有冷却信息时保持未知，不能先宣称「可提交」。
    if (statusLastSubmitMs > 0) renderCountdownText(el, box);
    else {
      el.textContent = '—';
      box?.classList.remove('ready');
    }
  } else {
    renderCountdownText(el, box);
  }
  renderAnchor();
}

/// 只画提交冷却这一行；调用方已经处理过「今天跑过」。
function renderCountdownText(el, box) {
  if (!statusLastSubmitMs) {
    el.textContent = '可提交';
    box?.classList.add('ready');
    return;
  }
  const left = 600 - (Date.now() - statusLastSubmitMs) / 1000;
  el.textContent = left > 0 ? `${fmtCountdown(left)} 后可提交` : '可提交';
  box?.classList.toggle('ready', left <= 0);
}

/// 今日里程：startTime 服务端有秒和毫秒两种口径。
function sumTodayKm(rows) {
  const now = new Date();
  let sum = 0;
  for (const r of rows || []) {
    const st = Number(r.startTime ?? r.start_time) || 0;
    if (!st) continue;
    const d = new Date(st < 1e12 ? st * 1000 : st);
    if (d.getFullYear() !== now.getFullYear() ||
        d.getMonth() !== now.getMonth() ||
        d.getDate() !== now.getDate()) continue;
    sum += km(r, 'totalDistance', 'totalDis', 'total_distance', 'distance');
  }
  return sum;
}

/// 由记录列表刷新「今天跑没跑」。
function setTodayRecords(rows) {
  statusRows = rows || [];
  statusTodayKm = sumTodayKm(statusRows);
  renderStatus();
}

// 记录面板由 Vue 渲染：它拉完当前代次的记录后，把行数据交回来算「今日」。
document.addEventListener('pace:records-loaded', e => {
  setTodayRecords(e.detail?.rows || []);
});

/// 停止状态条倒计时。换号或页面销毁时调用，避免定时器继续跑。
function stopSessionTimers() {
  if (statusCountdownTimer) {
    clearInterval(statusCountdownTimer);
    statusCountdownTimer = null;
  }
}

/// 账号切换时把状态条恢复成未知，避免查询失败仍显示上一账号的数据。
function resetAccountStatus() {
  statusRows = null;
  statusTodayKm = -1;
  statusLastSubmitMs = 0;
  stopSessionTimers();
  const cd = $('statCountdownValue');
  if (cd) cd.textContent = '—';
  $('statCountdown')?.classList.remove('done', 'ready');
  const kmEl = $('statKm');
  if (kmEl) kmEl.textContent = '—';
  const goal = $('statGoal');
  if (goal) goal.textContent = '待查询';
  const bar = $('statBar');
  if (bar) bar.style.width = '0%';
  // 学期面板由 Vue 组件渲染：通知它清空，同时递增它的请求代次。
  document.dispatchEvent(new CustomEvent('pace:session-reset'));
}

function setCountdown(lastSubmitMs) {
  statusLastSubmitMs = Number(lastSubmitMs) || 0;
  renderStatus();
  if (statusCountdownTimer) clearInterval(statusCountdownTimer);
  statusCountdownTimer = setInterval(renderStatus, 1000);
}

/// 锚点文字只从输入框派生；手动输入与程序赋值都走这里。
function renderAnchor() {
  const el = $('statAnchor');
  if (!el) return;
  const lat = ($('llLat')?.value || '').trim();
  const lng = ($('llLng')?.value || '').trim();
  el.textContent = lat && lng ? `${lat}, ${lng}` : '配置锚点';
}

/// 唯一允许写锚点输入框的入口：地图点选、围栏切换都走它。
function setAnchor(lat, lng, coord) {
  if (!Number.isFinite(lat) || !Number.isFinite(lng)) return;
  $('llLat').value = lat.toFixed(6);
  $('llLng').value = lng.toFixed(6);
  if (coord) $('llCoord').value = coord;
  renderAnchor();
}

function clearAnchor() {
  $('llLat').value = '';
  $('llLng').value = '';
  renderAnchor();
}
;
/* 坐标解析与通用格式化。记录面板迁到 Vue 后，这些函数仍被会话状态、
 * 生成、地图与禁区标注使用，所以单独留在这里给经典脚本调用。 */
/* 里程读数：统一成公里。
 * 服务端给米（totalDis=2000），个别接口给公里（2.5），单看数字分不清，
 * 用 200 做阈值：跑步记录不可能小于 0.2 km，小于它的一定是公里口径。
 * 后端已经补了 distanceKm，这里是第二道保险（后端没更新时前端也能显示对）。 */
function km(obj, ...keys) {
  if (obj && obj.distanceKm != null && keys[0] === 'totalDistance') return num(obj.distanceKm);
  for (const k of keys) {
    const v = num(obj?.[k]);
    if (v > 0) return v < 200 ? v : v / 1000;
  }
  return 0;
}

/* ---------- 轨迹自动探测 ----------
 * 服务端字段名不稳定，递归扫描 JSON：
 *   1. 形如 "lng,lat,lng,lat,..." 的字符串
 *   2. 形如 [[lng,lat], ...] 的数组
 *   3. 形如 [{lat,lng|lon|latitude,longitude}, ...] 的对象数组
 *      —— 真机那批点位是 {lat:-1, lng:-1, gLat, gLng}，字段名与占位值都由
 *      coordOf 处理（gLat/gLng 优先，-1/0 一律当占位丢弃）。
 * 取**有效点数最多**的那一个（parseCoordArray 只返回通过 valid() 的点，
 * 所以「数组很长但全是 -1」不会再赢过一段短的真轨迹）。
 */
function findTrack(obj) {
  let best = [];
  const visit = (v, depth) => {
    if (depth > 6 || v == null) return;
    if (typeof v === 'string') {
      const pts = parseCoordString(v);
      if (pts.length > best.length) best = pts;
      return;
    }
    if (Array.isArray(v)) {
      const pts = parseCoordArray(v);
      if (pts.length > best.length) best = pts;
      v.forEach(x => visit(x, depth + 1));
      return;
    }
    if (typeof v === 'object') {
      Object.values(v).forEach(x => visit(x, depth + 1));
    }
  };
  visit(obj, 0);
  return best;
}

/// 占位坐标的哨兵值。
///
/// 真机的点位对象长这样（OBS 里 25 个字段那份，见
/// re/zjwh740/evidence/obs_real_20261002.json）：
///   { lat: -1.0, lng: -1.0, gLat: "48.123456", gLng: "104.123456", ... }
/// `lat`/`lng` 固定填 -1，是 App 的「未定位」哨兵；真实坐标在 gLat/gLng。
/// 服务端另有一批响应把 lat/lon 填 0（api/coord.rs 顶部注释写了）。
/// 这两个值都不是坐标，不能拿来画图、也不能算「有点位」。
function isPlaceholderCoord(v) {
  return v === 0 || v === -1;
}

function valid(lat, lng) {
  return Number.isFinite(lat) && Number.isFinite(lng) &&
         Math.abs(lat) <= 90 && Math.abs(lng) <= 180 &&
         !isPlaceholderCoord(lat) && !isPlaceholderCoord(lng);
}

/// 取一个坐标字段的数值。空值给 NaN（不是 0，0 在这里是哨兵），字符串
/// "48.123456" 也认——真机把 gLat/gLng 序列化成字符串，这里必须能转。
function coordNum(v) {
  if (v === null || v === undefined || v === '') return NaN;
  return Number(v);
}

/// 从任意点位对象里取出 [lat, lng]（有效坐标）；取不到给 null。
///
/// 规则：**成对**按优先级找，第一对通过 valid() 的就是它——
///   ① gLat/gLng   真机与 OBS 的真实坐标（GCJ-02，可能是字符串）
///   ② gcjLat/gcjLng  /api/plan 的打卡点（GCJ-02，对得上高德瓦片）
///   ③ glat/glng、glat/glon   围栏 / 采样点的 GCJ-02 写法
///   ④ lat/lng、lat/lon、latitude/longitude   兜底（多为 BD-09，且常是占位）
/// 必须成对取：gLat 是 GCJ-02、lat 是 BD-09，跨套拼出来的点会差几百米。
/// 一对都过不了 valid()（比如全是 -1）就返回 null——这个点没有坐标。
/// 点是否在多边形内（射线法）。和 Rust 那边 `fence_route::contains`
/// 同一套判定，用于在**保存禁区时**就发现「这块盖住了打卡点」。
function pointInPoly(poly, lat, lng) {
  if (!Array.isArray(poly) || poly.length < 3) return false;
  let inside = false;
  for (let i = 0, j = poly.length - 1; i < poly.length; j = i++) {
    const yi = poly[i][0], xi = poly[i][1];
    const yj = poly[j][0], xj = poly[j][1];
    if (((yi > lat) !== (yj > lat)) && (lng < (xj - xi) * (lat - yi) / (yj - yi) + xi)) {
      inside = !inside;
    }
  }
  return inside;
}

function coordOf(p) {
  if (!p || typeof p !== 'object') return null;
  const pairs = [
    [p.gLat, p.gLng],
    [p.gcjLat, p.gcjLng],
    [p.glat, p.glng], [p.glat, p.glon],
    [p.lat, p.lng], [p.lat, p.lon],
    [p.latitude, p.longitude], [p.latitude, p.lon],
  ];
  for (const [a, b] of pairs) {
    const lat = coordNum(a), lng = coordNum(b);
    if (valid(lat, lng)) return [lat, lng];
  }
  return null;
}

function parseCoordString(s) {
  if (s.length < 20 || !/[\d.]/.test(s)) return [];
  // 常见：lng,lat,lng,lat,... 或 lng,lat;lng,lat
  const nums = s.split(/[;,\s]+/).map(Number).filter(n => Number.isFinite(n));
  if (nums.length < 4) return [];
  const out = [];
  for (let i = 0; i + 1 < nums.length; i += 2) {
    const a = nums[i], b = nums[i + 1];
    // 判断哪个是纬度：国内 lat 在 18~54，lng 在 73~136
    if (valid(b, a) && Math.abs(b) < 60) out.push([b, a]);
    else if (valid(a, b) && Math.abs(a) < 60) out.push([a, b]);
  }
  return out;
}

function parseCoordArray(arr) {
  if (!arr.length) return [];
  const first = arr[0];
  if (Array.isArray(first) && first.length >= 2) {
    const out = [];
    for (const p of arr) {
      const a = Number(p[0]), b = Number(p[1]);
      if (valid(b, a) && Math.abs(b) < 60) out.push([b, a]);
      else if (valid(a, b) && Math.abs(a) < 60) out.push([a, b]);
    }
    return out;
  }
  if (first && typeof first === 'object') {
    const out = [];
    for (const p of arr) {
      // 字段名交给 coordOf：gLat/gLng 优先，占位（-1/0）剔除。
      // 以前这里只认 lat/latitude + lng/lon/longitude，真机那批点位
      // lat=-1,lng=-1 全部通过 valid()，114 个假点照样当成有效轨迹。
      const ll = coordOf(p);
      if (ll) out.push(ll);
    }
    return out;
  }
  return [];
}

/* ---------- 格式化 ---------- */
const num = v => { const n = Number(v); return Number.isFinite(n) ? n : 0; };
const int = v => Math.round(num(v));
const esc = s => String(s).replace(/[&<>"']/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
function fmtDate(ms) {
  const n = num(ms);
  if (!n) return '—';
  const d = new Date(n < 1e12 ? n * 1000 : n);
  const p = x => String(x).padStart(2, '0');
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())} ${p(d.getHours())}:${p(d.getMinutes())}`;
}
function fmtDur(sec) {
  const s = int(sec);
  if (!s) return '—';
  const m = Math.floor(s / 60);
  return `${m}′${String(s % 60).padStart(2, '0')}″`;
}
function pace(km, sec) {
  if (!km || !sec) return '—';
  const p = sec / km;
  const m = Math.floor(p / 60), s = Math.round(p % 60);
  return `${m}′${String(s).padStart(2, '0')}″/km`;
}

/* 两点间距离（米），haversine。预演曲线按几何坐标反推配速时用。 */
function metersBetween(a, b) {
  const R = 6371000;
  const rad = d => d * Math.PI / 180;
  const dLat = rad(b[0] - a[0]);
  const dLng = rad(b[1] - a[1]);
  const x = dLng * Math.cos(rad((a[0] + b[0]) / 2));
  return R * Math.sqrt(x * x + dLat * dLat);
}


;
/* 启动入口：控制台解锁与工作台同步。
 *
 * 控制台会话是进入系统的凭证；账号只是工作台里管理的资源。没有当前账号时
 * 仍然进工作台，由账号列表选择数据范围，不再退回登录页。加载顺序约束见
 * js/core.js 头注释。
 */
/* ---------- 桌面外壳 ----------
 * Rust 侧在地址上带 ?shell=desktop。这里只做三件事：标记外壳、接管刷新与
 * 缩放快捷键（WebView2 的浏览器快捷键已关掉）、把缩放记住。网页版直接返回。
 */
(() => {
  if (new URLSearchParams(location.search).get('shell') !== 'desktop') return;
  document.documentElement.dataset.shell = 'desktop';

  const ZOOM_KEY = 'pace.zoom';
  const apply = (value) => {
    const zoom = Math.min(1.6, Math.max(0.8, Math.round(value * 10) / 10));
    document.documentElement.style.zoom = String(zoom);
    try { localStorage.setItem(ZOOM_KEY, String(zoom)); } catch (_) { /* 隐私模式 */ }
  };
  let saved = 1;
  try { saved = Number(localStorage.getItem(ZOOM_KEY)) || 1; } catch (_) { /* 隐私模式 */ }
  apply(saved);

  addEventListener('keydown', (event) => {
    const ctrl = event.ctrlKey || event.metaKey;
    const current = Number(document.documentElement.style.zoom) || 1;
    if (event.key === 'F5' || (ctrl && event.key.toLowerCase() === 'r')) {
      event.preventDefault();
      location.reload();
    } else if (ctrl && (event.key === '=' || event.key === '+')) {
      event.preventDefault();
      apply(current + 0.1);
    } else if (ctrl && event.key === '-') {
      event.preventDefault();
      apply(current - 0.1);
    } else if (ctrl && event.key === '0') {
      event.preventDefault();
      apply(1);
    }
  }, { capture: true });
})();

/* ---------- 启动 ---------- */
function showGate() {
  $('app').style.display = 'none';
  $('login').style.display = '';
  $('bootError').hidden = true;
}

function showConsoleUnlock(rejected) {
  showGate();
  $('consoleUnlock').hidden = false;
  $('consoleMsg').textContent = rejected ? '控制台口令不正确，请重试' : '';
  rememberConsoleToken('');
  $('consoleToken').focus();
}

function showBootError(message) {
  showGate();
  $('consoleUnlock').hidden = true;
  $('bootError').hidden = false;
  $('bootErrorText').textContent = message || '无法连接后端';
}

async function boot(candidate) {
  let ws;
  try {
    ws = await api('/api/console', candidate ? { headers: { 'X-Pace-Token': candidate } } : undefined);
  } catch (e) {
    if (e.status === 401 && e.kind === 'console_auth') {
      showConsoleUnlock(candidate || consoleToken);
      return;
    }
    showBootError(e.message);
    return;
  }
  if (candidate) rememberConsoleToken(candidate);
  const lock = $('lock');
  if (lock) lock.hidden = !ws.consoleAuth;
  $('login').style.display = 'none';
  $('bootError').hidden = true;
  $('app').style.display = 'block';

  let me = null;
  let scopeError = '';
  if (ws.current) {
    try {
      me = await api('/api/me');
    } catch (e) {
      // 控制台入口已经通过；当前账号的会话失效交给账号行显示「重登」，
      // 不能因此把整个工作台换成登录页。
      if (e.status === 401 && e.kind === 'console_auth') {
        showConsoleUnlock(consoleToken);
        return;
      }
      // 降级进空范围，但把原因露出来：否则「查看」后反复掉回空范围，
      // 看起来像按钮失灵。
      scopeError = e.message;
    }
  }
  if (me) enter(me); else enterWorkspace(scopeError);
  document.dispatchEvent(new CustomEvent('pace:accounts-reload'));
}

$('consoleUnlock').onsubmit = async (e) => {
  e.preventDefault();
  const input = $('consoleToken');
  const btn = $('consoleUnlockBtn');
  if (!input.value || btn.disabled) return;
  const candidate = input.value;
  input.value = '';
  $('consoleMsg').textContent = '';
  btn.disabled = true;
  try {
    await boot(candidate);
  } finally {
    btn.disabled = false;
  }
};

$('bootRetry').onclick = () => boot();

boot();

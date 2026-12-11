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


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
/// 工作台有数据范围时：写身份、加载该账号的记录。
function enter(me) {
  // 身份只在这里落库；换号时 applySession 负责递增代次并清空上一账号的状态。
  applySession(me);
  // 账号变化后旧确认作废，避免弹层里的账号和实际提交账号不一致。
  if (typeof closeRunReview === 'function') closeRunReview();
  $('login').style.display = 'none';
  $('app').style.display = 'block';
  $('ava').textContent = (me.name || me.username || '?').slice(0, 1);
  $('uname').textContent = me.name || me.username;
  const info = $('uinfo');
  info.textContent = [me.campus_name, me.depart, me.grade_class].filter(Boolean).join(' · ') || '—';
  info.title = '';
  initMap();
  loadRecords();
  loadEgress();
  // 身份变化时 applySession 已清空状态；这里统一重绘一次，避免各写入点自己记得同步。
  renderStatus();
  syncSubmitSummary();
  syncScopeControls();
}

/// 工作台没有数据范围时：账号列表和提交表单都在，只是数据面板空着。
/// `reason` 非空表示当前账号身份加载失败，把它露在状态条上，避免像按钮失灵。
function enterWorkspace(reason) {
  applySession(null);
  if (typeof closeRunReview === 'function') closeRunReview();
  $('login').style.display = 'none';
  $('app').style.display = 'block';
  $('ava').textContent = '·';
  $('uname').textContent = '未选择数据范围';
  const info = $('uinfo');
  info.textContent = reason
    ? `当前账号加载失败：${reason}`
    : '在账号列表点「查看」，选一个账号';
  info.title = reason || '';
  $('list').innerHTML = '<div class="empty">未选择数据范围 · 在账号列表点「查看」</div>';
  initMap();
  loadEgress();
  renderStatus();
  syncSubmitSummary();
  syncScopeControls();
}

/// 数据范围决定退出账号、提交、查学期是否可用；账号管理不受它影响。
function syncScopeControls() {
  const out = $('logout');
  if (out) out.disabled = !sessionUid();
}

/// 数据面板的入口守卫：没有范围时先让用户选账号，而不是等上游返回 401。
function requireScope(message) {
  if (sessionUid()) return true;
  setOut(message || '先在账号列表点「查看」，选择要操作的账号', true);
  return false;
}

function syncSubmitSummary() {
  const el = $('submitSummary');
  if (!el) return;
  const d = parseFloat($('rDist')?.value) || 0;
  const dur = parseFloat($('rDur')?.value) || 0;
  const [lo, hi] = paceRange();
  const auto = $('rAutoDur')?.checked;
  const durTxt = auto ? `${(d * lo).toFixed(1)}~${(d * hi).toFixed(1)} 分` : `${dur.toFixed(1)} 分`;
  const when = $('rWhen');
  const whenTxt = when ? when.options[when.selectedIndex].textContent : '现在';
  el.innerHTML = `<b>${d.toFixed(2)} km</b><i>·</i><b>${durTxt}</b><i>·</i><span>配速 ${fmtPaceMin(lo)}–${fmtPaceMin(hi)}</span><i>·</i><span>${whenTxt}</span>`;
}

function syncSemesterStatus(done, target) {
  const km = $('statKm');
  const goal = $('statGoal');
  const bar = $('statBar');
  if (km) km.textContent = `${(done / 1000).toFixed(2)} km`;
  if (goal) goal.textContent = target > 0 ? `/ ${(target / 1000).toFixed(1)} km` : '目标未下发';
  if (bar) bar.style.width = `${target > 0 ? Math.min(100, done / target * 100) : 0}%`;
}

function revealResult() {
  if (!window.matchMedia('(max-width: 1023px)').matches) return;
  $('resultPanel')?.scrollIntoView({ behavior: 'smooth', block: 'start' });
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
  if (sessionUid()) loadRecords();
  loadAccounts({ force: true });
};

$('rMode').onchange = () => {
  const v = $('rMode').value;
  $('laneWrap').style.display = v === 'stadium' ? '' : 'none';
  $('drawWrap').style.display = v === 'draw' ? '' : 'none';
  if (v === 'draw') {
    // 手绘必须看得见地图，滚过去并确保地图已初始化
    initMap();
    setTimeout(() => {
      initDrawing();
      $('map').scrollIntoView({ behavior: 'smooth', block: 'center' });
      if (map) map.invalidateSize();
    }, 60);
    setOut('已切到手绘：在地图上按住拖动画出路线，画完点「用这条轨迹」');
  } else {
    setDrawMode(false);
    if (v === 'stadium') {
      setOut('已切到操场绕圈：按服务端点位编号生成');
    } else if (v === 'stadium_spatial') {
      setOut('已切到空间顺序：沿操场周围的点位顺序绕圈；需在线预演，成绩可能受点位顺序规则影响');
    } else {
      setOut('已切到自动规划：算法按围栏和点位算路线');
    }
  }
};

/* ---------- 时长自动生成 ----------
 * 每次都 12:00 整，时长一模一样，一眼就是脚本。改成按配速区间随机：
 *   duration(分) = 距离(km) × 配速(分/km)，配速在 [min, max] 里均匀取
 * 5.5~6.6 分/km 跑 2 km 就是 11:00~13:12，天然浮动。
 */
function paceRange() {
  const a = parseFloat($('rPaceMin').value);
  const b = parseFloat($('rPaceMax').value);
  const lo = Number.isFinite(a) && a >= 2 && a <= 12 ? a : 5.5;
  const hi = Number.isFinite(b) && b >= 2 && b <= 12 ? b : 6.6;
  return [Math.min(lo, hi), Math.max(lo, hi)];
}

function autoDur(dist) {
  const [lo, hi] = paceRange();
  const pace = lo + Math.random() * (hi - lo);
  // 落到 1 秒粒度，看起来就是真跑出来的
  return Math.max(3, Math.round(dist * pace * 60) / 60);
}

function fmtPaceMin(v) {
  if (!(v > 0)) return '—';
  const m = Math.floor(v), sec = Math.round((v - m) * 60);
  return m + "'" + String(sec).padStart(2, '0') + '"';
}

/// 取本次要用的时长（分钟）。勾了自动就现随机一个并回填输入框。
function readDur(dist) {
  if (!$('rAutoDur').checked) return parseFloat($('rDur').value) || 0;
  const d = autoDur(dist);
  $('rDur').value = d.toFixed(2);
  return d;
}

/// 海拔区间：两个都填、且上界大于下界 1m 以上才发。
/// 后端 parse_alt_range 会再校验一次，这里只是不把明显没意义的请求发出去。
function altBody() {
  const lo = parseFloat($('rAltMin').value);
  const hi = parseFloat($('rAltMax').value);
  if (!isFinite(lo) || !isFinite(hi) || hi <= lo + 1) return {};
  return { altMin: lo, altMax: hi };
}

function syncDurHint() {
  const auto = $('rAutoDur').checked;
  $('rDur').readOnly = auto;
  if (auto) {
    const dist = parseFloat($('rDist').value) || 2;
    const [lo, hi] = paceRange();
    $('durHint').textContent = `（${fmtPaceMin(lo)}~${fmtPaceMin(hi)}/km → ${(dist * lo).toFixed(1)}~${(dist * hi).toFixed(1)} 分）`;
  } else {
    $('durHint').textContent = '';
  }
  syncSubmitSummary();
}

['rAutoDur', 'rPaceMin', 'rPaceMax', 'rDist', 'rDur'].forEach(id => {
  const el = $(id);
  if (el) {
    el.oninput = syncDurHint;
    el.onchange = syncDurHint;
    // 改目标距离时，手绘面板那行「还差 X m」也要跟着变，
    // 不然用户画完再去调距离，看到的还是旧差值。
    el.addEventListener('input', () => { if (strokes.length) redrawStrokes(); });
  }
});
['rWhen', 'rAt', 'rDays', 'rAgo'].forEach(id => {
  const el = $(id);
  if (el) el.addEventListener('change', syncSubmitSummary);
});
['llLat', 'llLng'].forEach(id => {
  const el = $(id);
  if (el) el.addEventListener('input', renderAnchor);
});
syncDurHint();

$('planBtn').onclick = async () => {
  if (!requireScope('先在账号列表点「查看」，选择要生成轨迹的账号')) return;
  let st = null;
  try { st = await resolveStartAt(); } catch (e) { if (e.message !== '已取消') setOut(e.message, true); return; }
  const dist = parseFloat($('rDist').value);
  const dur = readDur(dist);
  const stepsRaw = $('rSteps').value.trim();
  const steps = stepsRaw === '' ? null : parseInt(stepsRaw, 10);
  if (!(dist > 0) || !(dur > 0)) return setOut('距离和时长要填正数', true);

  const btn = $('planBtn');
  busy(btn, true);
  setOut('生成中…');
  try {
    const r = await api('/api/plan', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        distance: dist, duration: dur,
        steps: (Number.isFinite(steps) && steps > 0) ? steps : 0,
        mode: $('rMode').value, lane: parseInt($('rLane').value, 10) || 1,
        preferRoads: !$('rNoRoads').checked,
        sportType: parseInt($('rRunMode').value, 10) || 1,
        runMode: (parseInt($('rRunMode').value, 10) || 1) === 1 ? 1 : 2,
        startAtMs: (st ? st.startMs : undefined),
        ...locBody(),
        ...endBody(),
        customPath: $('rMode').value === 'draw'
          ? (() => { const m = useDrawing(); return m && m.length >= 2 ? m : undefined; })()
          : undefined
      })
    });
    setOut('');
    const modeTxt = {
      free: '自由路线', draw: '手绘轨迹',
      stadium: '操场绕圈（点位编号）',
      stadium_spatial: '操场绕圈（空间顺序）'
    }[$('rMode').value] || '自由路线';
    const acTxt = r.stepAutocorr != null
      ? `${r.stepAutocorr.toFixed(3)} ${r.stepAutocorr < 0.1 ? '(偏低)' : '(正常)'}`
      : '-';
    const issueHtml = (r.issues && r.issues.length)
      ? r.issues.map(t => {
          const cls = t.includes('致命') ? 'err' : (t.includes('警告') ? 'warn' : '');
          return `<div class="msg ${cls}" style="margin-top:4px">${esc(t)}</div>`;
        }).join('')
      : '<div class="msg" style="margin-top:6px">自检全部通过</div>';
    const policyHtml = r.policy
      ? `<div class="kv"><span>规则最小里程</span><b>${r.policy.minDistance} m</b></div>
         <div class="kv"><span>规则有效时长</span><b>${r.policy.validTime} s</b></div>`
      : '';
    const fenceHtml = r.fence
      ? `<div class="kv"><span>围栏</span><b class="${r.fence.fallback ? 'warn' : 'ok'}">${esc(r.fence.name)}${r.fence.fallback ? `（兜底 ${Math.round(r.fence.distance)}m）` : ''}</b></div>`
      : '<div class="kv"><span>围栏</span><b class="warn">未取到</b></div>';
    // 到底走没走路网，只看「实际路线」是看不出来的：几何规划也叫「围栏路线」。
    // 把日志里的结论提一行到界面上，省得为了找原因展开几十条日志。
    const roadHtml = (() => {
      const logs = r.logs || [];
      const joined = logs.join('\n');
      if (/\[tiles\] 沿瓦片道路/.test(joined)) {
        return '<div class="kv"><span>路网</span><b class="ok">按高德瓦片道路</b></div>';
      }
      if (/\[roads\] 路网 .*按真实道路规划/.test(joined)) {
        return '<div class="kv"><span>路网</span><b class="ok">按 OSM 真实道路</b></div>';
      }
      const reasons = logs.filter(l =>
        /^\[(roads|tiles|track)\]/.test(l) &&
        /(失败|没拿到|只有|改走|跳变|不连通|退回|不按)/.test(l));
      const why = reasons.length ? reasons[reasons.length - 1] : '没有路网数据';
      return `<div class="kv"><span>路网</span><b class="warn">未按路网</b></div>
        <div class="msg warn" style="margin-top:4px">${esc(why)}<br>几何规划只在围栏里铺线，不认道路和楼，轨迹会穿过去。</div>`;
    })();
    const spatialNote = $('rMode').value === 'stadium_spatial'
      ? '<div class="msg warn">空间顺序可能与服务端点位编号顺序不同；请核对预演地图与结果。</div>'
      : '';
    const cpHtml = r.checkpointTotal != null
      ? `<div class="kv"><span>打卡点</span><b class="${r.checkpointPassed === r.checkpointTotal ? 'ok' : 'err'}">${r.checkpointPassed || 0} / ${r.checkpointTotal} 经过</b></div>`
      : '';
    $('planOut').innerHTML = `
      <div class="kv"><span>模式</span><b>${r.online ? '已连服务端' : '本地合成'} · ${modeTxt}</b></div>
      ${fenceHtml}
      ${cpHtml}
      ${spatialNote}
      ${policyHtml}
      <div class="kv"><span>实际里程</span><b>${r.actualLength} m</b></div>
      <div class="kv"><span>轨迹点数</span><b>${r.pointCount}</b></div>
      <div class="kv"><span>地图</span><b class="ok">${r.coords && r.coords.length ? `已画 ${r.coords.length} 点（取消勾选「预览轨迹」可隐藏）` : '没有轨迹点可画'}</b></div>
      <div class="kv"><span>时间桶</span><b>${r.bucketCount}</b></div>
      <div class="kv"><span>平均步频</span><b>${(r.avgCadence ?? 0).toFixed(1)} 步/分</b></div>
      <div class="kv"><span>步数自相关</span><b>${acTxt}</b></div>
      ${(() => {
        // 实际走的支路。请求里选「操场绕圈」不代表真绕成操场——打卡点不像
        // 操场时算法会退回路线规划，不显示出来用户会以为自己跑的是标准跑道。
        if (!r.trackMode) return '';
        const m = { stadium: '操场绕圈（点位编号）', stadium_spatial: '操场绕圈（空间顺序）', route: '围栏路线', draw: '手绘轨迹' }[r.trackMode] || r.trackMode;
        const warn = r.stadiumFallback;
        return `<div class="kv"><span>实际路线</span><b class="${warn ? 'err' : 'ok'}">${esc(m)}${warn ? '（操场判定失败，已退回路线规划）' : ''}</b></div>`;
      })()}
      ${roadHtml}
      <div class="kv"><span>自检</span><b class="${r.blocked ? 'err' : 'ok'}">${esc(r.issueSummary)}</b></div>
      ${issueHtml}
      ${r.logs && r.logs.length ? `<details style="margin-top:8px"><summary style="cursor:pointer;color:var(--dim)">流程日志（${r.logs.length} 条）</summary><pre class="mono logpre" style="max-height:200px;overflow:auto;white-space:pre-wrap">${esc(r.logs.join('\n'))}</pre></details>` : ''}
      <div class="note">${esc(r.note)}</div>
      ${(() => {
        // 提交前先看一眼配速分布：plan 只回几何坐标，这里按等时间采样反推。
        // 提交阶段还会叠加 GPS 冻结仿真，所以预览比真实上报更平滑——注释里写明。
        const est = paceFromCoords(r.coords, r.duration * 60);
        if (!est) return '';
        return paceChartHtml(est, 'planPaceChart') +
          '<div class="note">预览曲线按几何轨迹估算，不含提交时叠加的 GPS 冻结仿真；实际上报会有少量点偏离。</div>';
      })()}`;
    drawPreview(r.coords, r.fence, r.checkpoints);
    renderPaceChart(paceChartData.get('planPaceChart'), 'planPaceChart');
    revealResult();
  } catch (e) {
    setOut(e.message, true);
  } finally {
    busy(btn, false);
  }
};
/* ---------- 记分跑：学期进度 ---------- */
$('semBtn').onclick = async () => {
  const btn = $('semBtn');
  if (!sessionUid()) {
    $('settingsPanel').open = true;
    $('semOut').innerHTML = '<div class="msg err">先在账号列表点「查看」，选择要查询的账号</div>';
    return;
  }
  // 查询期间可能切账号；响应回来时若代次已变，整段丢弃，避免写入上一账号的数据。
  const token = sessionToken();
  btn.disabled = true;
  $('settingsPanel').open = true;
  $('semOut').innerHTML = '<div class="hint"><span class="spin"></span> 查询中…</div>';
  try {
    const r = await api('/api/semester');
    if (!sessionIsCurrent(token)) return;
    if (r.summaryError) {
      $('semOut').innerHTML = `<div class="msg err">${esc(r.summaryError)}</div>`;
      return;
    }
    const sm = r.summary || {};
    const g = r.goal || {};
    const done = sm.semesterValidDis || 0;
    const target = g.targetDis || 0;
    syncSemesterStatus(done, target);
    const pct = target > 0 ? Math.min(100, done / target * 100) : 0;
    $('semOut').innerHTML = `
      <div class="kv"><span>学期</span><b>${esc(sm.sname || '—')}</b></div>
      <div class="kv"><span>有效里程</span><b>${(done/1000).toFixed(2)} km</b></div>
      <div class="kv"><span>累计里程</span><b>${((sm.semesterDis||0)/1000).toFixed(2)} km</b></div>
      ${(g.goalMethod === 2 && !(sm.semesterCount || 0)) ? `
      <div class="kv"><span>次数</span><b class="warn">本校按里程考核，服务端不统计次数</b></div>` : `
      <div class="kv"><span>有效次数</span><b>${sm.semesterValidCount || 0} 次</b></div>
      <div class="kv"><span>累计次数</span><b>${sm.semesterCount || 0} 次</b></div>`}
      <div class="kv"><span>有效率</span><b class="${(sm.validRatio||0) < 0.9 ? 'warn' : 'ok'}">${((sm.validRatio||0)*100).toFixed(1)}%</b></div>
      ${target > 0 ? `
        <div class="kv"><span>目标</span><b>${(target/1000).toFixed(1)} km / ${g.targetCount || 0} 次</b></div>
        <div class="kv"><span>还差</span><b class="${pct >= 100 ? 'ok' : 'warn'}">${Math.max(0, (target-done)/1000).toFixed(2)} km</b></div>
        <div class="kv"><span>学期剩余</span><b class="${g.daysLeft < 7 ? 'err' : ''}">${g.daysLeft >= 0 ? g.daysLeft + ' 天' : '已结束'}</b></div>
        <div style="margin-top:10px;height:8px;background:var(--line-soft);border-radius:4px;overflow:hidden">
          <div style="width:${pct}%;height:100%;background:${pct>=100?'var(--ok)':'var(--accent)'}"></div>
        </div>
        <div class="hint" style="margin-top:6px">完成 ${pct.toFixed(1)}%</div>
      ` : '<div class="hint" style="margin-top:8px">未取到学期目标</div>'}
      ${r.goalError ? `<div class="msg warn" style="margin-top:6px">${esc(r.goalError)}</div>` : ''}`;
  } catch (e) {
    if (!sessionIsCurrent(token)) return;
    $('semOut').innerHTML = `<div class="msg err">${esc(e.message)}</div>`;
  } finally {
    btn.disabled = false;
  }
};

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
  const semOut = $('semOut');
  // 首次进控制台也会走到这里，不能写「切换账号后」——用户根本没切过号。
  if (semOut) semOut.innerHTML = '<div class="hint">点顶部「查学期」加载</div>';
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
/* 真跑生成、账号管理、起点时间。加载顺序约束见 js/core.js 头注释。 */
/* ---------- 真跑 ---------- */
let pendingRun = null;
// 确认层状态：idle（关闭）/ review（等确认）/ submitting（请求已发出，不可取消）。
let reviewState = 'idle';

async function prepareRun() {
  const dist = parseFloat($('rDist').value);
  const dur = readDur(dist);
  if (!(dist > 0) || !(dur > 0)) { setOut('距离和时长要填正数', true); return null; }
  const mode = parseInt($('rRunMode').value, 10) || 1;
  const modeName = {1: '记分跑', 4: '户外跑'}[mode] || '记分跑';
  let st = null;
  try { st = await resolveStartAt(); } catch (e) {
    if (e.message !== '已取消') setOut(e.message, true);
    return null;
  }
  const when = st ? `${st.startText} ~ ${st.stopText}` : '现在';
  const caution = $('rMode').value === 'stadium_spatial'
    ? '空间顺序可能与点位编号顺序不同，记录可能无效。'
    : '';
  return { dist, dur, mode, modeName, st, when, caution };
}

function anchorText() {
  const lat = ($('llLat').value || '').trim();
  const lng = ($('llLng').value || '').trim();
  return lat && lng ? `${lat}, ${lng}` : '配置锚点';
}

function openRunReview(p) {
  if (!sessionUid()) {
    setOut('先在账号列表点「查看」，选择要提交的账号', true);
    return;
  }
  pendingRun = p;
  // 记下弹层展示的账号；提交时用它做服务端核对。
  p.accountId = sessionUid();
  $('reviewSummary').innerHTML = `
    <div><span>账号</span><b>${esc($('uname').textContent || '—')}</b></div>
    <div><span>跑法</span><b>${esc(p.modeName)}</b></div>
    <div><span>目标</span><b>${p.dist} km / ${p.dur.toFixed(1)} 分</b></div>
    <div><span>开始</span><b>${esc(p.when)}</b></div>
    <div><span>锚点</span><b class="mono">${esc(anchorText())}</b></div>
    ${p.caution ? `<div class="msg warn">${esc(p.caution)}</div>` : ''}`;
  const d = $('runReview');
  reviewState = 'review';
  if (!d.open) d.showModal();
  $('reviewConfirm').focus({ preventScroll: true });
}

/// 用户取消：请求已发出时无效，避免看起来像撤回了提交。
function closeRunReview() {
  if (reviewState === 'submitting') return;
  finishRunReview();
}

/// 强制收尾：请求结束或换号时清掉弹层与待提交数据。
function finishRunReview() {
  const d = $('runReview');
  if (d && d.open) d.close();
  pendingRun = null;
  reviewState = 'idle';
  $('runBtn')?.focus({ preventScroll: true });
}

async function submitRun(p) {
  const btn = $('runBtn');
  const okBtn = $('reviewConfirm');
  const cancelBtn = $('reviewCancel');
  reviewState = 'submitting';
  if (cancelBtn) cancelBtn.disabled = true;
  busy(btn, true);
  busy(okBtn, true);
  setOut('提交中，别关页面…');
  try {
    const r = await api('/api/run', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        distance: p.dist, duration: p.dur,
        // 让服务端核对会话账号；弹层打开后切了号就拒绝提交。
        expectUid: p.accountId || undefined,
        // 户外跑（自由跑）走 runMode=2 策略（无时段限制）；记分跑 runMode=1。
        runMode: p.mode === 1 ? 1 : 2,
        // 跑法选什么就发什么：1 记分跑 / 4 户外跑（自由跑，实测同一类）。
        sportType: p.mode,
        mode: $('rMode').value,
        lane: parseInt($('rLane').value, 10) || 1,
        preferRoads: !$('rNoRoads').checked,
        ...altBody(),
        startAtMs: (p.st ? p.st.startMs : undefined),
        ...locBody(),
        ...endBody(),
        // 手绘模式把坐标带上；后端按 WGS84 解析并转 BD-09
        customPath: $('rMode').value === 'draw'
          ? (() => {
              const m = useDrawing();
              return m && m.length >= 2 ? m : undefined;
            })()
          : undefined
      })
    });
    finishRunReview();
    $('planOut').innerHTML = `
      <div class="msg ok result-headline">
        ${r.submitted ? '✓ 提交成功' : '未提交'}</div>
      <div class="kv"><span>记录 id</span><b>${esc(r.recordId ?? '—')}</b></div>
      <div class="kv"><span>里程</span><b>${r.distance} m</b></div>
      <div class="kv"><span>步数</span><b>${r.steps}</b></div>
      <div class="kv"><span>步频</span><b>${(r.cadence||0).toFixed(1)} 步/分</b></div>
      <div class="kv"><span>明细 key</span><b>${r.obsKeys || 0} 个已上传</b></div>
      ${r.logs && r.logs.length ? `<details style="margin-top:8px"><summary style="cursor:pointer;color:var(--dim)">流程日志</summary><pre class="mono logpre" style="max-height:240px;overflow:auto;white-space:pre-wrap">${esc(r.logs.join('\n'))}</pre></details>` : ''}`;
    loadRecords();
    loadAccounts({ force: true });
    revealResult();
  } catch (e) {
    finishRunReview();
    $('planOut').innerHTML = `<div class="msg err">提交失败</div><pre class="mono logpre" style="white-space:pre-wrap;max-height:300px;overflow:auto">${esc(e.message)}</pre>`;
    revealResult();
  } finally {
    if (cancelBtn) cancelBtn.disabled = false;
    busy(btn, false);
    busy(okBtn, false);
  }
}

$('runBtn').onclick = async () => {
  const p = await prepareRun();
  if (p) openRunReview(p);
};
$('reviewCancel').onclick = () => closeRunReview();
$('reviewConfirm').onclick = async () => {
  if (reviewState !== 'review' || !pendingRun) return;
  await submitRun(pendingRun);
};
$('runReview').addEventListener('click', (e) => {
  if (e.target === $('runReview')) closeRunReview();
});
$('runReview').addEventListener('cancel', (e) => {
  e.preventDefault();
  closeRunReview();
});

function setOut(t, err) {
  const o = $('planOut');
  // 入参都是纯文本（静态提示或异常文案），在这里统一转义，避免调用方漏包
  o.innerHTML = t ? `<div class="msg ${err ? 'err' : ''}">${esc(t)}</div>` : '';
  // 窄屏结果区在地图之后；错误不滚过去就等于没有提示。
  if (err) revealResult();
}
let lastCheckpoints = [];
let lastFence = null;
// 预览轨迹单独一层，默认不上图（见 drawPreview）
let trackLayer = null;

/// 围栏环 → 底图坐标（GCJ-02）。
///
/// 后端 `Fence.ring` 统一是 **BD-09**（服务端下发 lat/lng 时按百度系解释，
/// 只有 `glat/glon` 那套会先转 BD-09）。而这里铺的是高德瓦片，Leaflet 的
/// latlng 数值就是 GCJ-02——直接把 BD-09 塞进去，整圈围栏会偏出去几百米，
/// 看着像「围栏飘了」。所以后端两个接口都额外给了 `ringGcj` /
/// `allPolygonsGcj`，这里优先用；老响应没有这个字段时才退回 `ring`
/// （那时会偏，但至少画得出来）。
function fenceRing(f) {
  if (!f) return [];
  if (Array.isArray(f.ringGcj) && f.ringGcj.length) return f.ringGcj;
  return f.ring || [];
}

/// 围栏是否已经从 BD-09 转到了底图坐标。用来在界面上区分
/// 「偏是因为数据没转」和「偏是因为围栏本身就这样」。
function fenceIsGcj(f) {
  return !!(f && Array.isArray(f.ringGcj) && f.ringGcj.length);
}

  // ── 网络出口（代理） ──────────────────────────────────────────────
  // 保存后重建所有 client，提交链路下一次请求就走新出口；探测接口本身仍直连。
  async function egLoad() {
    try {
      const d = await api('/api/egress-ip');
      $('egIp').textContent = d.ok ? `${d.ip}（${d.source}）` : '未知';
      $('egProxy').textContent = d.proxy || '未设置（直连）';
      $('egProxy').className = d.proxy ? 'ok' : 'hint';
    } catch (e) {
      $('egIp').textContent = '读取失败';
    }
  }
  async function egSave(proxy) {
    try {
      const d = await api('/api/egress', {
        method: 'POST', headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ proxy })
      });
      $('egMsg').className = 'msg ok';
      $('egMsg').textContent = `${d.note}（重建 ${d.rebuilt} 个会话）`;
      await egLoad();
    } catch (e) {
      $('egMsg').className = 'msg err';
      $('egMsg').textContent = '保存失败：' + e.message;
    }
  }
  if ($('egInput')) {
    $('egSave').onclick = () => {
      const v = $('egInput').value.trim();
      $('egMsg').textContent = '';
      egSave(v || null);
    };
    $('egProbe').onclick = () => { egLoad(); };
    egLoad();
  }

  // ── 硬跑闸门 ──────────────────────────────────────────────────────
  // 手机端改不了环境变量，这两道闸门必须在界面上能开关；状态存服务端，
  // 换浏览器也一致。
  function gateRender(d) {
    $('gateDaily').checked = !!d.ignoreDailyLimit;
    $('gateCheat').checked = !!d.ignoreCheatFlag;
    const cfg = d.fromConfig || {};
    $('gateDaily').disabled = !!cfg.ignoreDailyLimit;
    $('gateCheat').disabled = !!cfg.ignoreCheatFlag;
    $('gateDaily').title = cfg.ignoreDailyLimit ? 'config.toml 或环境变量已打开' : '';
    $('gateCheat').title = cfg.ignoreCheatFlag ? 'config.toml 或环境变量已打开' : '';
  }
  async function gateLoad() {
    try {
      gateRender(await api('/api/gates'));
    } catch (e) {
      $('gateMsg').className = 'msg err';
      $('gateMsg').textContent = '读取失败：' + e.message;
    }
  }
  if ($('gatePanel')) {
    $('gateSave').onclick = async () => {
      $('gateMsg').textContent = '';
      try {
        const d = await api('/api/gates', {
          method: 'POST', headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({
            ignoreDailyLimit: $('gateDaily').checked,
            ignoreCheatFlag: $('gateCheat').checked
          })
        });
        gateRender(d);
        $('gateMsg').className = 'msg ok';
        $('gateMsg').textContent = d.note || '已保存';
      } catch (e) {
        $('gateMsg').className = 'msg err';
        $('gateMsg').textContent = '保存失败：' + e.message;
      }
    };
    gateLoad();
  }

  // ── 设备机型（按品牌分组的两个下拉） ──────────────────────────────
  // 品牌 → 机型 两级联动，平台单独一个下拉（内置 17 条）。
  // 只改 cpuModel，不动 device_id；映射按账号落在本机。
  const DEV = { brands: [], platforms: [], model: '' };
  function devRender(d) {
    DEV.model = d.model || '';
    $('devCpu').textContent = d.cpuModel || 'arm64-v8a';
    const hit = d.catalogHit;
    $('devSrc').textContent = d.model
      ? `${d.model}${hit ? ` · ${hit.brand} ${hit.name}` : '（官方目录未收录）'}`
      : '未设置（ABI 兜底）';
    $('devSrc').className = d.abiFallback ? 'hint' : 'ok';
  }
  function devFillSelect(el, placeholder, items, labelOf, valueOf) {
    el.innerHTML = '';
    el.appendChild(new Option(placeholder, ''));
    for (const it of items) el.appendChild(new Option(labelOf(it), valueOf(it)));
  }
  async function devInit() {
    try {
      const d = await api('/api/device');
      DEV.brands = d.brands || [];
      DEV.platforms = d.platforms || [];
      devRender(d);
      devFillSelect($('devBrand'), '品牌…', DEV.brands,
        b => `${b.name}（${b.count}）`, b => b.name);
      devFillSelect($('devPlatformSel'), '平台（可选）', DEV.platforms,
        p => `${p.name}（${p.code} → ${p.soc}）`, p => p.code);
      // 当前机型所属品牌预选，省得每次重新找
      if (d.catalogHit) {
        const opt = [...$('devBrand').options].find(o => o.value.toLowerCase() === String(d.catalogHit.brand).toLowerCase());
        if (opt) { $('devBrand').value = opt.value; await devPickBrand(opt.value); }
      }
    } catch (e) {
      $('devMsg').className = 'msg err';
      $('devMsg').textContent = '读取机型列表失败：' + e.message;
    }
  }
  async function devPickBrand(brand) {
    const sel = $('devModel');
    if (!brand) { devFillSelect(sel, '先选品牌', [], () => '', () => ''); return; }
    sel.innerHTML = '';
    sel.appendChild(new Option('加载中…', ''));
    try {
      const d = await api('/api/device?brand=' + encodeURIComponent(brand));
      devFillSelect(sel, '机型…', d.results || [],
        r => `${r.name} · ${r.model}`, r => r.model);
    } catch (e) {
      devFillSelect(sel, '读取失败', [], () => '', () => '');
      $('devMsg').className = 'msg err';
      $('devMsg').textContent = e.message;
    }
  }
  async function devSave(model, platform) {
    try {
      const d = await api('/api/device', {
        method: 'POST', headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ model, platform: platform || undefined })
      });
      devRender(d);
      $('devMsg').className = 'msg ok';
      $('devMsg').textContent = d.note || '已保存';
    } catch (e) {
      $('devMsg').className = 'msg err';
      $('devMsg').textContent = '保存失败：' + e.message;
    }
  }
  if ($('devBrand')) {
    // 搜索直接用目录检索，输什么都在列表里出现；清空就回到按品牌浏览。
    let devTimer = null;
    $('devSearch').oninput = () => {
      clearTimeout(devTimer);
      const q = $('devSearch').value.trim();
      devTimer = setTimeout(async () => {
        if (!q) { await devPickBrand($('devBrand').value); return; }
        try {
          const d = await api('/api/device?q=' + encodeURIComponent(q));
          devFillSelect($('devModel'), '搜索结果', d.results || [],
            r => `${r.name} · ${r.model}`, r => r.model);
        } catch (e) {
          $('devMsg').className = 'msg err';
          $('devMsg').textContent = e.message;
        }
      }, 300);
    };
    $('devBrand').onchange = () => { $('devSearch').value = ''; devPickBrand($('devBrand').value); };
    $('devApply').onclick = () => {
      const model = $('devModel').value;
      if (!model) { $('devMsg').className = 'msg err'; $('devMsg').textContent = '先选一个机型'; return; }
      devSave(model, $('devPlatformSel').value);
    };
    $('devClear').onclick = () => {
      $('devMsg').textContent = '';
      devSave(null);
    };
    devInit();
  }

function drawPreview(coords, fence, checkpoints) {
  if (!map) return;
  // 后端在手绘、操场、部分预览分支返回的是 `checkpoints: []`——空数组在 JS 里
  // 是 truthy，原来这句会把「查围栏/点位」已经拿到的点位整个覆盖成空，
  // 图上点位全消失、手绘面板的「点位 N/M」也归零。只有非空点集才算新状态。
  if (Array.isArray(checkpoints) && checkpoints.length) lastCheckpoints = checkpoints;
  const cps = lastCheckpoints;
  if (fence) lastFence = fence;
  if (previewLayer) { map.removeLayer(previewLayer); previewLayer = null; }

  const group = L.featureGroup();

  // 围栏
  const fring = fenceRing(fence);
  if (fring.length >= 3) {
    const poly = L.polygon(fring, {
      color: tok('--warn'), weight: 2, fillOpacity: 0.05, dashArray: '6 4'
    }).bindPopup('围栏：' + esc(fence.name) +
      (fenceIsGcj(fence) ? '' : '<br><span style="color:var(--danger)">坐标系未转换，可能整体偏移</span>'));
    group.addLayer(poly);
  }

  // 轨迹单独一层，默认不显示。
  // 原来它跟围栏、打卡点挤在同一个 group 里，规划完就一直挂着，切记录也
  // 不消失，叠两三条就看不见底下的路。
  if (trackLayer) { map.removeLayer(trackLayer); trackLayer = null; }
  if (coords && coords.length) {
    trackLayer = L.layerGroup();
    L.polyline(coords, { color: tok('--accent'), weight: 4, opacity: 0.9 }).addTo(trackLayer);
    // 生成成功就把线亮出来：这个复选框默认不勾，用户点完「生成轨迹」只看到
    // 自检通过、地图上一片空白，会以为生成失败（#2 报的就是这个）。想隐藏
    // 再取消勾选即可，下一次生成会重新亮。
    const cbTrack = $('showTrack');
    if (cbTrack && !cbTrack.checked) cbTrack.checked = true;
    trackLayer.addTo(map);
  }

  // 打卡点
  if (cps && cps.length) {
    for (const c of cps) {
    
  // 高德瓦片是 GCJ-02 网格，所以打点要用 gcjLat/gcjLng（/api/plan 两个
      // 都给了：lat/lng 是 BD-09，gcjLat/gcjLng 是 GCJ-02）。字段名与有效性
      // 统一交给 coordOf，取不到有效坐标就跳过，不拿占位值往图上画。
      const ll = coordOf(c);
      if (!ll) continue;
      // passed 三态：true 经过、false 没经过、null 还没生成轨迹（「查围栏/点位」
      // 那条路进来时没有轨迹可比）。把 null 说成「未经过」是错的判断，
      // 用户会以为点位被算法漏掉了。
      const known = c.passed === true || c.passed === false;
      const color = c.passed === true ? tok('--ok') : (c.passed === false ? tok('--danger') : tok('--dim'));
      const state = c.passed === true ? '✓ 轨迹经过'
        : (c.passed === false ? `✗ 未经过（最近 ${c.nearest}m）` : '未生成轨迹，无法判断是否经过');
      group.addLayer(L.circleMarker(ll, {
        radius: 7, color: color, fillColor: color, fillOpacity: 0.85, weight: 2,
        // 没有轨迹时用虚线圈，跟「已判定」的点在图上区分开
        dashArray: known ? null : '3 3',
      }).bindPopup(
        `打卡点 #${c.index}${c.name ? ' ' + esc(c.name) : ''}<br>${state}`
      ));
    }
  }

  // 用户手填的中心点单独标出来。
  //
  // 规划器会往打卡点靠，所以轨迹中心常常离填的坐标有几百米。只画轨迹的话
  // 用户会觉得「坐标没生效」——把锚点也画上，一眼就能看出是「锚点在这、
  // 轨迹在那」，而不是「我的输入被忽略了」。
  const anchor = readLocInputs();
  if (anchor) {
    const ag = toGcj02(anchor.lat, anchor.lng, anchor.coord);
    group.addLayer(L.circleMarker(ag, {
      radius: 9, color: tok('--fg'), fillColor: tok('--fg'), fillOpacity: .18, weight: 3,
    }).bindPopup('你指定的中心点（' + anchor.coord.toUpperCase() + ' 数值）'));
  }

  previewLayer = group.addTo(map);
  try {
    const b = group.getBounds();
    if (b.isValid()) map.fitBounds(b, { padding: [30, 30] });
  } catch (e) {}
}


/* ---------- 账号管理 ---------- */

/* 每个账号的概况要各自打一次上游（记录 + 学期），列表每轮重渲染都重查会
   撞上游限频。按 id 缓存 90 秒，提交/刷新时强制重查。 */
const ACC_SUMMARY_TTL_MS = 90 * 1000;
const accSummaryCache = new Map();    // id -> { at, data }
const accSummaryInflight = new Map(); // id -> Promise<data>

async function loadAccounts(opts) {
  // 账号列表只负责展示；身份由 /api/me 经 enter() 写入。
  // 请求期间切号时，这份响应已经过期，不能改列表或倒计时。
  const token = sessionToken();
  try {
    const r = await api('/api/accounts');
    if (!sessionIsCurrent(token)) return;
    renderAccounts(r);
    // 倒计时挂在当前身份上，不跟响应里的 current 走——身份只认 /api/me。
    // 没有数据范围时保持未知，不能显示「可提交」。
    if (sessionUid()) {
      const cur = (r.accounts || []).find(a => a.id === sessionUid());
      setCountdown(cur ? cur.lastSubmitMs : 0);
    }
    loadAccountSummaries(r.accounts, opts && opts.force);
    return r;
  } catch (e) {
    if (!sessionIsCurrent(token)) return;
    $('accList').innerHTML = `<div class="msg err">${esc(e.message)}</div>`;
  }
}

/* 概况是账号列表本身的内容：没有数据范围也照常展示，用来挑账号。
   只查已登录账号，按 id 缓存 90 秒、并发压到 3，重复渲染不会重新打上游。 */
function loadAccountSummaries(accounts, force) {
  const queue = (accounts || []).filter(a => a.loggedIn);
  const worker = async () => {
    while (queue.length) await fillAccountSummary(queue.shift().id, force);
  };
  Promise.all([worker(), worker(), worker()]);
}

async function fillAccountSummary(id, force) {
  const hit = accSummaryCache.get(id);
  if (!force && hit && Date.now() - hit.at < ACC_SUMMARY_TTL_MS) {
    paintAccountSummary(id, hit.data, null);
    return;
  }
  let p = accSummaryInflight.get(id);
  if (!p) {
    p = api('/api/accounts/' + encodeURIComponent(id) + '/summary')
      .then(data => {
        accSummaryCache.set(id, { at: Date.now(), data });
        return data;
      })
      .finally(() => accSummaryInflight.delete(id));
    accSummaryInflight.set(id, p);
  }
  try {
    paintAccountSummary(id, await p, null);
  } catch (e) {
    // 查失败就沿用上一次成功的数据，不要把已经有数的行刷成占位符
    paintAccountSummary(id, hit ? hit.data : null, e.message);
  }
}

/* 账号行里的一行概况；`d` 为空时只显示占位符。 */
function summaryHtml(d) {
  if (!d) return '<span class="dimtxt">—</span>';
  const bits = [];
  if (d.todayKm != null) {
    bits.push(`<span><i>今日</i>${(Number(d.todayKm) || 0).toFixed(2)} km</span>`);
  } else {
    bits.push(`<span class="dimtxt" title="${esc(d.todayError || '')}"><i>今日</i>—</span>`);
  }
  const sm = d.semester || null;
  if (sm) {
    const done = (Number(sm.validDis) || 0) / 1000;
    const target = (Number(sm.targetDis) || 0) / 1000;
    if (target > 0) {
      const pct = Math.min(100, Math.round(done / target * 100));
      bits.push(`<span><i>学期有效</i>${done.toFixed(2)} / ${target.toFixed(2)} km · ${pct}%</span>`);
    } else {
      bits.push(`<span><i>学期有效</i>${done.toFixed(2)} km</span>`);
    }
    if (sm.daysLeft > 0) bits.push(`<span class="dimtxt"><i>剩</i>${sm.daysLeft} 天</span>`);
  } else {
    bits.push(`<span class="dimtxt" title="${esc(d.semesterError || '')}"><i>学期有效</i>—</span>`);
  }
  return bits.join('<span class="accsep">·</span>');
}

function paintAccountSummary(id, data, err) {
  const row = Array.from(document.querySelectorAll('#accList .accrow'))
    .find(el => el.dataset.id === id);
  const meter = row && row.querySelector('.accmeter');
  if (!meter) return; // 列表已重渲染，这一行已卸载
  meter.innerHTML = summaryHtml(data);
  meter.title = err ? '概况刷新失败：' + err : '';
}

function renderAccounts(r) {
  $('accCount').textContent = `${r.count} 个 · ${r.ready} 个就绪`;
  const list = $('accList');
  if (!r.accounts || !r.accounts.length) {
    list.innerHTML = '<div class="empty">还没有账号 · 在下面填手机号和密码，点「添加」；添加后即可查看数据</div>';
    return;
  }
    // 账号列表仅负责展示；当前范围只认 /api/me 写入的身份。
    // 不能读响应里的 `current`：/api/me 失败时那会标出一个「查看」被禁用的假范围。
    const curId = sessionUid();
    list.innerHTML = r.accounts.map(a => {
      const dot = a.loggedIn ? 'var(--ok)' : (a.enabled ? 'var(--warn)' : 'var(--dim)');
      const state = a.loggedIn ? '已登录'
        : (a.hasPassword ? (a.enabled ? '待登录' : '已停用') : '无密码');
      const hit = accSummaryCache.get(a.id);
      const meter = !a.loggedIn ? '<span class="dimtxt">—</span>'
        : (hit ? summaryHtml(hit.data) : '<span class="dimtxt">读取中…</span>');
      const cur = a.id === curId;
      return `<div class="accrow${cur ? ' current' : ''}" data-id="${esc(a.id)}">
        <span class="accdot" style="background:${dot}"></span>
        <div class="accname">
          <b>${esc(a.label)}${cur ? ' <span class="cur">数据范围</span>' : ''}</b>
          <div class="hint">${esc(a.username)} · ${esc(a.school || '—')} · ${state}</div>
          <div class="accmeter">${meter}</div>
        </div>
        <button class="ghost mini" data-act="switch"  data-id="${esc(a.id)}" title="把数据范围切到这个账号" ${cur ? 'disabled' : ''}>查看</button>
        <button class="ghost mini" data-act="login"   data-id="${esc(a.id)}" ${a.hasPassword ? '' : 'disabled'}>重登</button>
        <button class="ghost mini" data-act="logout"  data-id="${esc(a.id)}" ${a.loggedIn ? '' : 'disabled'}>退出登录</button>
        <button class="ghost mini" data-act="toggle"  data-id="${esc(a.id)}">${a.enabled ? '停用' : '启用'}</button>
        <button class="ghost mini" data-act="del"     data-id="${esc(a.id)}" style="color:var(--danger)">删除</button>
      </div>`;
    }).join('');

  list.querySelectorAll('button[data-act]').forEach(b => {
    b.onclick = () => accountAction(b.dataset.act, b.dataset.id);
  });
}

/* 账号写操作进行中标记：一次请求没结算前，连点其余写按钮直接忽略，
   避免切换/重登/退出/停用/删除并发打到后端。 */
let accActionBusy = false;
async function accountAction(act, id) {
  if (accActionBusy) return;
  accActionBusy = true;
  // 记下每个按钮原本的可用状态：失败或用户取消时按原样恢复，
  // 不能一律恢复成可用（「退出登录」对未登录账号本来就该是禁用的）。
  const btns = Array.from(document.querySelectorAll('#accList button[data-act]'));
  const prevDisabled = btns.map(b => b.disabled);
  btns.forEach(b => { b.disabled = true; });
  const m = $('accMsg');
  try {
    if (act === 'del') {
      if (!confirm('删除这个账号？\n\n会先退出登录再删（不然服务端会话留活，下次登要锁一小时），存盘的密码也会一起删掉。\n\n只是想停止使用某个账号的话，用旁边的「退出登录」——密码留着，随时重登。')) return;
      m.textContent = '退出登录中…';
      const url = '/api/accounts/' + encodeURIComponent(id);
      let r = await api(url, { method: 'DELETE' });
      // 服务端没确认退出时后端不会真删，先让用户知道后果再决定
      if (r.needConfirm) {
        if (!confirm((r.warning || '服务端未确认退出登录。') + '\n\n仍要删除这个账号？')) {
          m.textContent = '已取消删除，账号还在';
          m.className = 'msg';
          return;
        }
        r = await api(url + '?force=1', { method: 'DELETE' });
      }
      m.textContent = r.remoteLogout
        ? '已退出登录并删除'
        : (r.removed ? '已删除（服务端未确认退出，建议半小时内别重登）' : '已取消删除');
    } else if (act === 'switch') {
      await api('/api/accounts/' + encodeURIComponent(id) + '/switch', { method: 'POST' });
      m.textContent = '已切换数据范围';
      await boot();
    } else if (act === 'login') {
      m.textContent = '登录中…';
      const r = await api('/api/accounts/' + encodeURIComponent(id) + '/login', { method: 'POST' });
      m.textContent = '登录成功：' + (r.name || r.uid);
    } else if (act === 'logout') {
      // 退出登录：通知服务端让 token 失效，本地只清登录态，密码留着。
      // 不走这一步直接删账号的话，服务端会话还活着，账号仍被标记「已登录」，
      // 下次登录触发 10121 并锁一小时。
      const r = await api('/api/accounts/' + encodeURIComponent(id) + '/logout', { method: 'POST' });
      m.textContent = r.remoteLogout
        ? '已退出登录，密码已保留，随时可以重登'
        : '本地已退出，服务端未确认（半小时内别重登）';
    } else if (act === 'toggle') {
      await api('/api/accounts/' + encodeURIComponent(id) + '/toggle', { method: 'POST' });
      m.textContent = '';
    }
    m.className = 'msg';
    // 切换、退出当前账号、删除或首次登录都可能改变数据范围；统一走 boot()，
    // 让顶部身份、记录和账号列表一起刷新。
    await boot();
  } catch (e) {
    m.textContent = e.message;
    m.className = 'msg err';
  } finally {
    // 成功路径已经由 loadAccounts() 重渲染出新按钮，这里的旧按钮已脱落，
    // 恢复它们无副作用；失败/取消路径则靠这一步把按钮放回原状态。
    btns.forEach((b, i) => { b.disabled = prevDisabled[i]; });
    accActionBusy = false;
  }
}

/* ---------- 何时跑 ---------- */
$('rWhen').onchange = () => {
  const v = $('rWhen').value;
  $('wrapAt').style.display   = (v === 'at') ? '' : 'none';
  $('wrapDays').style.display = (v === 'at' || v === 'rand') ? '' : 'none';
  $('wrapAgo').style.display  = (v === 'ago') ? '' : 'none';
};

/** 问后端要补跑时刻。返回 {startMs, startText, stopText, clamped} 或 null（现在跑）。 */
async function resolveStartAt() {
  const mode = $('rWhen').value;
  if (mode === 'now') return null;
  const dur = Math.round(parseFloat($('rDur').value) * 60) || 720;
  const qs = new URLSearchParams({ mode, dur: String(dur) });
  if (mode === 'at') {
    qs.set('hhmm', $('rAt').value || '07:30');
    qs.set('days', $('rDays').value || '0');
  } else if (mode === 'ago') {
    qs.set('minutes', $('rAgo').value || '60');
  } else if (mode === 'rand') {
    qs.set('days', $('rDays').value || '0');
  }
  const r = await api('/api/starttimes?' + qs.toString());
  if (r.clamped) {
    if (!confirm(`你选的时间会让结束时刻落在未来。\n\n已自动提前到：${r.startText}\n结束：${r.stopText}\n\n继续？`)) {
      throw new Error('已取消');
    }
  }
  return r;
}

$('accAdd').onclick = async () => {
  const u = $('accUser').value.trim();
  const p = $('accPass').value;
  const m = $('accMsg');
  if (!u || !p) { m.textContent = '手机号和密码都要填'; m.className = 'msg err'; return; }
  const btn = $('accAdd');
  busy(btn, true);
  m.textContent = '登录中（极验本地求解，可能要几秒）…';
  m.className = 'msg';
  try {
    const r = await api('/api/accounts', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ username: u, password: p })
    });
    m.textContent = `已添加：${r.name || r.uid}`;
    $('accUser').value = '';
    $('accPass').value = '';
    // 添加成功即完成登录；没有数据范围时服务端会把新账号设为默认范围。
    // 先 boot 才能让 enter() 看到 id 变化并清空上一账号的状态。
    await boot();
  } catch (e) {
    m.textContent = e.message;
    m.className = 'msg err';
  } finally {
    busy(btn, false);
  }
};

$('accLoginAll').onclick = async () => {
  const m = $('accMsg');
  const btn = $('accLoginAll');
  busy(btn, true);
  m.textContent = '批量登录中…';
  m.className = 'msg';
  try {
    const r = await api('/api/accounts/login-all', { method: 'POST' });
    m.textContent = `完成：${r.ok}/${r.total} 个成功`;
    const bad = (r.results || []).filter(x => !x.ok);
    if (bad.length) {
      m.textContent += ' · 失败：' + bad.map(x => x.error).slice(0, 3).join('；');
      m.className = 'msg warn';
    }
    // 批量登录只补会话，不挪正在查看的数据范围；原来没有范围时用第一个成功的账号。
    if (r.ok > 0) await boot(); else await loadAccounts();
  } catch (e) {
    m.textContent = e.message;
    m.className = 'msg err';
  } finally {
    busy(btn, false);
  }
};

$('accBatch').onclick = async () => {
  const dist = parseFloat($('rDist').value);
  const dur = readDur(dist);
  const mode = parseInt($('rRunMode').value, 10) || 1;
  const modeName = {1: '记分跑', 4: '户外跑'}[mode] || '记分跑';
  if (!(dist > 0) || !(dur > 0)) { $('accMsg').textContent = '先在上面的表单填好距离和时长'; return; }
  let st = null;
  try { st = await resolveStartAt(); } catch (e) { if (e.message !== '已取消') return; }
  const when = st ? `${st.startText} ~ ${st.stopText}` : '现在开始';
  if (!confirm(`所有已登录账号都跑 ${dist} km / ${dur} 分钟（${modeName}）？\n时间：${when}\n\n账号之间间隔 8 秒，避免同 IP 高频。`)) return;

  const m = $('accMsg');
  const btn = $('accBatch');
  busy(btn, true);
  m.textContent = '批量提交中，别关页面…';
  m.className = 'msg';
  try {
    const r = await api('/api/batch', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        distance: dist, duration: dur,
        runMode: mode === 1 ? 1 : 2,
        // 跑法选什么就发什么：1 记分跑 / 4 户外跑（自由跑，实测同一类）。
        sportType: mode, gapMs: 8000,
        ...altBody(),
        // 批量跑同样要带中心点：不带的话后端只能用默认兜底坐标（成都），
        // 外地的打卡点会围出一个上千公里的闭环（#85）。
        ...locBody(),
        startAtMs: (st ? st.startMs : undefined)
      })
    });
    const lines = (r.results || []).map(x => {
      if (x.ok && x.submitted) return `✓ ${esc(x.id)} → 记录 #${esc(x.recordId)}`;
      if (x.ok) return `· ${esc(x.id)} 未提交`;
      return `✗ ${esc(x.id)} → ${esc(x.error)}`;
    });
    m.innerHTML = `<b>完成：${r.submitted}/${r.total} 个已提交</b><pre class="mono logpre" style="white-space:pre-wrap;max-height:240px;overflow:auto;margin-top:6px">${lines.join('\n')}</pre>`;
    m.className = r.submitted === r.total ? 'msg ok' : 'msg warn';
    await loadAccounts({ force: true });
  } catch (e) {
    m.textContent = e.message;
    m.className = 'msg err';
  } finally {
    busy(btn, false);
  }
};


;
/* 地图初始化、校区定位、选点与坐标系换算。加载顺序约束见 js/core.js 头注释。 */
/* ---------- 地图 ---------- */
let map, layer, marker, previewLayer;
function initMap() {
  if (map) return;
  // 和 App 用同一套底图：App 里就是高德（DEX 里 com/amap/api/ 2564 处、
  // autonavi 600 处，com/baidu/mapapi/ 是空的）。
  //
  // 关键：高德瓦片是按 GCJ-02 网格切的，Leaflet 会把传进去的经纬度直接
  // 当作瓦片坐标算 z/x/y。所以喂给 Leaflet 的必须是 GCJ-02——点位用
  // gcjLat/gcjLng，手绘出来的也是 GCJ-02，不能混用 BD-09。
  // 初始视野不能钉死任何一所学校。这里原来写的是开发时那所校区的坐标，
  // 别人一打开就看到自己没去过的城市。先给全国范围，登录后由
  // fitToAccountArea() 按真实围栏自动缩到本校。
  map = L.map('map', { zoomControl: true }).setView([34.5, 108.9], 4);

  const roadMap = L.tileLayer(
    'https://webrd0{s}.is.autonavi.com/appmaptile?lang=zh_cn&size=1&scale=1&style=8&x={x}&y={y}&z={z}',
    { subdomains: '1234', maxZoom: 18, attribution: '© 高德地图' }
  );
  const satellite = L.tileLayer(
    'https://webst0{s}.is.autonavi.com/appmaptile?style=6&x={x}&y={y}&z={z}',
    { subdomains: '1234', maxZoom: 18, attribution: '© 高德地图' }
  );
  // 卫星图叠加路网标注，看着更像 App
  const satelliteLabel = L.tileLayer(
    'https://webst0{s}.is.autonavi.com/appmaptile?style=8&x={x}&y={y}&z={z}',
    { subdomains: '1234', maxZoom: 18 }
  );
  const satLayer = L.layerGroup([satellite, satelliteLabel]);

  roadMap.addTo(map);
  L.control.layers({ '高德路网': roadMap, '高德卫星': satLayer }, null,
    { position: 'topright' }).addTo(map);
  layer = L.layerGroup();
  if (!$('showRec') || $('showRec').checked) layer.addTo(map);
  initDrawing();
  initBlockers();
  // 定位控件单独初始化：原先挂在 initDrawing 末尾，而 initDrawing 开头有
  // `map.__drawBound` 守卫，一旦地图被重复初始化就再也不执行，「定位」按钮
  // 的点击处理器根本没绑上，点了毫无反应。
  initLoc();
  fitToAccountArea();
}

// 把视野挪到当前账号真实所在的校区。
//
// 没有围栏的学校（issue #2 那种 geoFences=null）拿不到边界，这时保持全国
// 视图不动——宁可不缩放，也不要猜一个坐标。
/// 围栏中心（BD-09 的多边形 → 简单平均）。
function fenceCenter(f) {
  const ring = Array.isArray(f && f.ring) ? f.ring : [];
  if (!ring.length) return null;
  let la = 0, ln = 0;
  for (const p of ring) {
    const a = Array.isArray(p) ? p[0] : p && p[0];
    const b = Array.isArray(p) ? p[1] : p && p[1];
    if (!Number.isFinite(a) || !Number.isFinite(b)) continue;
    la += a; ln += b;
  }
  return [la / ring.length, ln / ring.length];
}

/// 把账号下发的围栏填进「校区/场地」下拉。
///
/// 一个学校有多个校区时服务端会下发多个围栏，但界面原来只把它们并成一个
/// 视野框（fitBounds），没有任何地方能选——用户看到的可用场地就只有锚点
/// 碰巧落在的那一个。这里列出来，选中就把锚点挪过去，让
/// `fence::select_by_anchor` 真的换到那个校区。
function fillFenceSelect(fences) {
  const sel = $('fenceSel');
  if (!sel) return;
  const cur = sel.value;
  sel.innerHTML = '<option value="">校区/场地（先查一次）</option>';
  fences.forEach((f, i) => {
    const o = document.createElement('option');
    o.value = String(i);
    const nm = (f.name || '').trim();
    o.textContent = nm ? `${i + 1}. ${nm}` : `${i + 1}. ${Math.round((f.ring || []).length)} 点多边形`;
    sel.appendChild(o);
  });
  // 只有一个场地时不打扰，直接选中
  if (fences.length === 1) sel.value = '0';
  else if (cur && sel.querySelector(`option[value="${cur}"]`)) sel.value = cur;
  sel.dataset.count = String(fences.length);
  window.__fences = fences;
  if (fences.length > 1) {
    $('llInfo').textContent = `账号下有 ${fences.length} 个校区/场地，可在左上角切换`;
  }
}

async function fitToAccountArea() {
  try {
    const r = await api('/api/fences');
    const fences = r.fences || [];
    fillFenceSelect(fences);
    if (!fences.length || !map) return;
    const g = L.featureGroup();
    let added = 0;
    for (const f of fences) {
      const ring = fenceRing(f);
      if (ring.length < 3) continue;
      g.addLayer(L.polygon(ring, { opacity: 0, fillOpacity: 0 }));
      added++;
    }
    if (!added) return;
    const b = g.getBounds();
    if (b.isValid()) map.fitBounds(b, { padding: [40, 40] });
  } catch (e) {
    // 没登录或接口异常都走这里，保持全国视图即可
  }
}


/* 选了校区/场地：把定位锚点挪到该围栏中心。
 *
 * 锚点决定 `fence::select_by_anchor` 选哪个围栏——所以这一步等效于
 * 「换到那个校区的田径场」。围栏是 BD-09，填给输入框要转成 GCJ-02
 * （底图是高德），否则又会偏几百米。 */
document.addEventListener('change', (e) => {
  if (!e.target || e.target.id !== 'fenceSel') return;
  const idx = e.target.value;
  if (idx === '') return;
  const f = (window.__fences || [])[Number(idx)];
  const c = f && fenceCenter(f);
  if (!c) return;
  const bd2gcj = (la, ln) => {
    // 和后端 bd09_to_gcj02 同一套参数（BD09 → GCJ02 的反算）
    const x = ln - 0.0065, y = la - 0.006;
    const z = Math.sqrt(x * x + y * y) - 0.00002 * Math.sin(y * Math.PI * 3000 / 180);
    const t = Math.atan2(y, x) - 0.000003 * Math.cos(x * Math.PI * 3000 / 180);
    return [z * Math.sin(t), z * Math.cos(t)];
  };
  const [gl, go] = bd2gcj(c[0], c[1]);
  setPickLocation(gl, go, false);
  $('llCoord').value = 'gcj02';
  $('llInfo').textContent = `已切到「${(f.name || '场地 ' + (Number(idx) + 1)).trim()}」`;
  if (map && Number.isFinite(gl) && Number.isFinite(go)) {
    map.setView([gl, go], Math.max(map.getZoom(), 16));
  }
});

/* ---------- 校区定位（围栏拿不到时手动指定） ----------
 * 服务端围栏接口对部分学校是空的，没有中心点就规划不了。这里让人自己
 * 说校门在哪儿：手输，或者直接在地图上点一下。
 *
 * 这一带的底图是高德瓦片，Leaflet 的 latlng 数值就是 GCJ-02，所以点选
 * 出来的坐标标成 GCJ-02，交给后端统一转 BD-09。
 */
let pickMode = false;
let locMarker = null;

function readLocInputs() {
  const lat = parseFloat($('llLat').value);
  const lng = parseFloat($('llLng').value);
  if (!Number.isFinite(lat) || !Number.isFinite(lng)) return null;
  if (lat < -90 || lat > 90 || lng < -180 || lng > 180) return null;
  // -1 / 0 是占位哨兵（和点位解析同一套规则），填进来等于没填
  if (isPlaceholderCoord(lat) || isPlaceholderCoord(lng)) return null;
  return { lat: lat, lng: lng, coord: $('llCoord').value };
}

// 终点：留空 = 保持原来的闭环（跑完回起点）；填了 = 收在这里。
// 服务端要 BD-09，前端输入是底图坐标（GCJ-02），转换在后端做（与锚点同一套）。
let endPickMode = false;
let endMarker = null;
function readEndInputs() {
  const lat = parseFloat($('endLat').value);
  const lng = parseFloat($('endLng').value);
  if (!Number.isFinite(lat) || !Number.isFinite(lng)) return null;
  if (lat < -90 || lat > 90 || lng < -180 || lng > 180) return null;
  if (isPlaceholderCoord(lat) || isPlaceholderCoord(lng)) return null;
  return { lat: lat, lng: lng };
}
function endBody() {
  const v = readEndInputs();
  return v ? { endLat: v.lat, endLng: v.lng } : {};
}
function drawEndMarker() {
  if (!map) return;
  if (endMarker) { map.removeLayer(endMarker); endMarker = null; }
  const v = readEndInputs();
  if (!v) { $('endInfo').textContent = '留空时跑完绕回起点'; return; }
  endMarker = L.circleMarker([v.lat, v.lng], {
    radius: 7, color: tok('--danger'), fillColor: tok('--danger'), fillOpacity: .85, weight: 2,
  }).addTo(map).bindTooltip('终点');
  $('endInfo').textContent = '终点已设：跑完收在这里';
}
function setEndPickMode(on) {
  endPickMode = !!on;
  $('endPick').textContent = endPickMode ? '点地图上的终点…' : '在地图上点终点';
  if (map) map.getContainer().style.cursor = (endPickMode || pickMode) ? 'crosshair' : '';
  if (endPickMode && drawMode) setDrawMode(false);
  if (endPickMode && pickMode) setPickMode(false);
  if (endPickMode && blockMode) setBlockMode(false);
}

// 只把有值的字段塞进请求体；留空时后端照旧走围栏
function locBody() {
  const v = readLocInputs();
  return v ? { lat: v.lat, lng: v.lng, coord: v.coord } : {};
}

function setPickMode(on) {
  pickMode = !!on;
  $('llPick').textContent = pickMode ? '点地图上的位置…' : '在地图上点选';
  if (map) map.getContainer().style.cursor = pickMode ? 'crosshair' : '';
  // 和手绘、禁区互斥：一次点击不能被两个模式抢
  if (pickMode && drawMode) setDrawMode(false);
  if (pickMode && blockMode) setBlockMode(false);
}

function setPickLocation(lat, lng, fromMap) {
  // 锚点输入框只由 setAnchor 写；状态条文字随这一次赋值一起重绘。
  setAnchor(lat, lng, fromMap ? 'gcj02' : null);
  if (map) {
    if (locMarker) map.removeLayer(locMarker);
    // 用十字 + 常显标签，**不要**再用圆圈：打卡点是圆圈（绿/红/灰），
    // 锚点也画圆圈的话，用户会把橙色的那个数成「第 5 个打卡点」。
    locMarker = L.marker([lat, lng], {
      icon: L.divIcon({
        className: 'anchor-icon',
        html: '<div class="anchor-cross"></div><div class="anchor-label">校区中心</div>',
        iconSize: [64, 40], iconAnchor: [32, 20],
      }),
      keyboard: false,
    }).addTo(map);
  }
  $('llInfo').textContent = fromMap ? '已取到地图点（GCJ-02），提交时自动换算' : '';
}

function clearLoc() {
  clearAnchor();
  if (locMarker && map) { map.removeLayer(locMarker); locMarker = null; }
  $('llInfo').textContent = '已清空，改回用围栏中心';
}

// 把输入框里的坐标同步到地图：画标记 + 把视野移过去。
// 少了这一步，用户填完坐标看地图还是原来那片区域，会以为没生效。
/* ---------- 坐标系换算（与 api/coord.rs 同一套公式） ----------
 * 地图用的是高德瓦片，Leaflet 的 latlng 必须按 GCJ-02 网格解释。用户在
 * 下拉里选百度（BD-09）或 GPS 原始（WGS-84）时，直接把数字丢给 setView
 * 会跳到偏几百米的地方——看着像「没跳到我说的地方」。所以先换算再定位。
 */
const COORD_PI = Math.PI;
const COORD_A = 6378245.0;
const COORD_EE = 0.00669342162296594323;
const COORD_X_PI = Math.PI * 3000.0 / 180.0;

function _outOfChina(lat, lng) {
  return lng < 72.004 || lng > 137.8347 || lat < 0.8293 || lat > 55.8271;
}
function _tLat(x, y) {
  let r = -100.0 + 2.0 * x + 3.0 * y + 0.2 * y * y + 0.1 * x * y + 0.2 * Math.sqrt(Math.abs(x));
  r += (20.0 * Math.sin(6.0 * x * COORD_PI) + 20.0 * Math.sin(2.0 * x * COORD_PI)) * 2.0 / 3.0;
  r += (20.0 * Math.sin(y * COORD_PI) + 40.0 * Math.sin(y / 3.0 * COORD_PI)) * 2.0 / 3.0;
  r += (160.0 * Math.sin(y / 12.0 * COORD_PI) + 320 * Math.sin(y * COORD_PI / 30.0)) * 2.0 / 3.0;
  return r;
}
function _tLng(x, y) {
  let r = 300.0 + x + 2.0 * y + 0.1 * x * x + 0.1 * x * y + 0.1 * Math.sqrt(Math.abs(x));
  r += (20.0 * Math.sin(6.0 * x * COORD_PI) + 20.0 * Math.sin(2.0 * x * COORD_PI)) * 2.0 / 3.0;
  r += (20.0 * Math.sin(x * COORD_PI) + 40.0 * Math.sin(x / 3.0 * COORD_PI)) * 2.0 / 3.0;
  r += (150.0 * Math.sin(x / 12.0 * COORD_PI) + 300.0 * Math.sin(x / 30.0 * COORD_PI)) * 2.0 / 3.0;
  return r;
}
function wgs84ToGcj02(lat, lng) {
  if (_outOfChina(lat, lng)) return [lat, lng];
  let dLat = _tLat(lng - 105.0, lat - 35.0);
  let dLng = _tLng(lng - 105.0, lat - 35.0);
  const radLat = lat / 180.0 * COORD_PI;
  let magic = Math.sin(radLat);
  magic = 1 - COORD_EE * magic * magic;
  const sqrtMagic = Math.sqrt(magic);
  dLat = (dLat * 180.0) / ((COORD_A * (1 - COORD_EE)) / (magic * sqrtMagic) * COORD_PI);
  dLng = (dLng * 180.0) / (COORD_A / sqrtMagic * Math.cos(radLat) * COORD_PI);
  return [lat + dLat, lng + dLng];
}
function gcj02ToBd09(lat, lng) {
  const z = Math.sqrt(lng * lng + lat * lat) + 0.00002 * Math.sin(lat * COORD_X_PI);
  const t = Math.atan2(lat, lng) + 0.000003 * Math.cos(lng * COORD_X_PI);
  return [z * Math.sin(t) + 0.006, z * Math.cos(t) + 0.0065];
}
function bd09ToGcj02(lat, lng) {
  const x = lng - 0.0065, y = lat - 0.006;
  const z = Math.sqrt(x * x + y * y) - 0.00002 * Math.sin(y * COORD_X_PI);
  const t = Math.atan2(y, x) - 0.000003 * Math.cos(x * COORD_X_PI);
  return [z * Math.sin(t), z * Math.cos(t)];
}

// 任意坐标系 → GCJ-02（地图能直接定位的那套）
function toGcj02(lat, lng, sys) {
  if (sys === 'bd09') return bd09ToGcj02(lat, lng);
  if (sys === 'wgs84') return wgs84ToGcj02(lat, lng);
  return [lat, lng];
}

function syncLocToMap() {
  if (!map) return;
  const v = readLocInputs();
  if (!v) {
    if (locMarker) { map.removeLayer(locMarker); locMarker = null; }
    $('llInfo').textContent = '';
    return;
  }
  // 换算到 GCJ-02 再定位：地图是高德瓦片，数值必须按 GCJ-02 解释
  try {
    const g = toGcj02(v.lat, v.lng, v.coord);
    if (locMarker) map.removeLayer(locMarker);
    locMarker = L.marker(g, {
      icon: L.divIcon({
        className: 'anchor-icon',
        html: '<div class="anchor-cross"></div><div class="anchor-label">校区中心</div>',
        iconSize: [64, 40], iconAnchor: [32, 20],
      }),
      keyboard: false,
    }).addTo(map);
    // 容器显示出来之前尺寸是 0，setView 会算错中心，先让它重新量一次
    map.invalidateSize();
    // 已经放大得比 15 级更近就别缩回去，避免每次都把手动缩放重置
    const z = Math.max(map.getZoom() || 15, 15);
    map.setView(g, z);
    $('llInfo').textContent = v.coord === 'gcj02'
      ? '已定位到 ' + g[0].toFixed(5) + ', ' + g[1].toFixed(5)
      : '已定位到 ' + g[0].toFixed(5) + ', ' + g[1].toFixed(5) +
        '（' + v.coord.toUpperCase() + ' 已换算到高德底图）';
  } catch (e) {
    $('llInfo').textContent = '定位失败：' + e.message;
  }
}

let locSyncTimer = null;

/// 查围栏 + 必到点（不生成轨迹）。
///
/// 锚点用「纬度/经度」里填的值（按「坐标来自」换算成 GCJ-02 传给后端），
/// 留空就让后端取围栏质心。
async function fetchFencesAndPoints() {
  const info = $('llInfo');
  const btn = $('llFetch');
  if (btn) { btn.disabled = true; btn.textContent = '查询中…'; }
  if (info) info.textContent = '正在拉围栏与点位…';
  try {
    const a = readLocInputs();
    const qs = new URLSearchParams();
    if (a) {
      const g = toGcj02(a.lat, a.lng, a.coord);
      qs.set('lat', g[0].toFixed(6));
      qs.set('lng', g[1].toFixed(6));
    }
    const d = $('rDist') ? $('rDist').value : '';
    if (d) qs.set('distance', String(d));
    const r = await api('/api/points?' + qs.toString());
    const points = (r.points || []).map(p => ({
      index: p.index,
      gcjLat: p.gcjLat,
      gcjLng: p.gcjLng,
      name: p.name,
      // 没跑轨迹，过没过不知道就别说「未经过」
      passed: null,
      nearest: null,
    }));
    drawPreview(null, r.fence, points);
    const bits = [];
    bits.push(r.fence && fenceRing(r.fence).length >= 3
      ? `围栏「${r.fence.name || r.fence.id}」`
      : '未取到围栏');
    // 说清楚「那一圈颜色是什么」，否则用户会把橙色的校区中心数成第 5 个点
    bits.push(`${points.length} 个必到点（灰虚线＝还没跑，不知道过没过）`);
    bits.push('橙十字＝校区中心');
    if (r.anchorFrom) bits.push('锚点：' + r.anchorFrom);
    if (info) info.textContent = bits.join(' · ');
    if (!points.length) {
      setOut('查到了围栏但服务端没下发必到点。这种校区（issue #2 那类）没有点位，只能手绘或让算法按围栏自由规划。');
    }
  } catch (e) {
    if (info) info.textContent = '查询失败：' + e.message;
  } finally {
    if (btn) { btn.disabled = false; btn.textContent = '查围栏/点位'; }
  }
}

function initLoc() {
  if (!map || map.__locBound) return;
  map.__locBound = true;

  // 明确的「定位」：填完数字点一下，地图立刻跳过去。
  // 防抖那套是打字时顺手跟着动，但用户要的是一个确定的动作，
  // 点下去必须立刻有反应，不能等 500 毫秒。
  $('llGo').onclick = () => {
    const v = readLocInputs();
    if (!v) {
      $('llInfo').textContent = '纬度和经度都要填，范围别越界';
      return;
    }
    syncLocToMap();
  };
  $('llPick').onclick = () => setPickMode(!pickMode);
  $('endPick').onclick = () => setEndPickMode(!endPickMode);
  $('endClear').onclick = () => {
    $('endLat').value = '';
    $('endLng').value = '';
    drawEndMarker();
  };
  ['endLat', 'endLng'].forEach(id => { $(id).onchange = drawEndMarker; });
  $('llClear').onclick = clearLoc;

  // 打字过程中不要每敲一位就跳一次地图，停下来再同步
  ['llLat', 'llLng'].forEach(id => {
    $(id).oninput = () => {
      $('llInfo').textContent = '';
      clearTimeout(locSyncTimer);
      locSyncTimer = setTimeout(syncLocToMap, 500);
    };
    // 回车等同点「定位」，输完直接敲回车最顺手
    $(id).onkeydown = ev => {
      if (ev.key === 'Enter') {
        ev.preventDefault();
        clearTimeout(locSyncTimer);
        $('llGo').click();
      }
    };
  });
  $('llCoord').onchange = () => syncLocToMap();

  // 点选改走 Leaflet 的 click：它自己区分了「拖动地图」和「点一下」，
  // 比在 pointerdown 上抢事件可靠——拖动结束时的 pointerdown 会被误判成点选。
  map.on('click', ev => {
    if (endPickMode) {
      const ll = ev.latlng;
      $('endLat').value = ll.lat.toFixed(6);
      $('endLng').value = ll.lng.toFixed(6);
      setEndPickMode(false);
      drawEndMarker();
      return;
    }
    if (!pickMode) return;
    setPickLocation(ev.latlng.lat, ev.latlng.lng, true);
    setPickMode(false);
  });

  // 绑定成功留个可见痕迹：看不到这句说明控件没初始化，别去猜别的原因
  const info = $('llInfo');
  // 只查围栏 + 必到点，不生成轨迹。
  //
  // 这按钮存在的理由：围栏和点位以前只出现在 /api/plan 的响应里，所以想
  // 看见自己学校的电子围栏，必须先画一条线、跑完一次规划——issue #3 里
  // 「得先在手绘图上生成轨迹之后才能看到点位」就是这件事。查询本身是只读
  // GET，不该绑在规划上。
  const fetchBtn = $('llFetch');
  if (fetchBtn && !fetchBtn.__bound) {
    fetchBtn.__bound = true;
    fetchBtn.addEventListener('click', fetchFencesAndPoints);
  }

  const ncBtn = $('netcheckBtn');
  if (ncBtn && !ncBtn.__bound) {
    ncBtn.__bound = true;
    ncBtn.addEventListener('click', runNetcheck);
  }

  if (info && !info.textContent) info.textContent = '填经纬度后点「定位」';
}

/* 网络自检：生成卡住时先点这个，确认是 Overpass 还是瓦片那条链路不通 */
async function runNetcheck() {
  const btn = $('netcheckBtn'), out = $('ncOut');
  busy(btn, true);
  out.style.display = 'block';
  out.textContent = '检测中…（Overpass 每项最多 8 秒，瓦片 6 秒）';
  try {
    const d = await api('/api/netcheck', { cache: 'no-store' });
    const lines = (d.items || []).map(it =>
      `${it.ok ? '✓' : '✗'} ${it.name}  ${it.ms}ms${it.ok ? '' : '  ' + (it.detail || '')}`);
    lines.push('');
    lines.push(d.hint || '');
    lines.push(`版本 ${d.version || '未知'}`);
    out.textContent = lines.join('\n');
  } catch (e) {
    out.textContent = '自检失败：' + ((e && e.message) || e);
  } finally {
    busy(btn, false);
  }
}


;
/* 手绘围栏与禁区标注。加载顺序约束见 js/core.js 头注释。 */
/* ---------- 手绘轨迹 ---------- */

// 手绘状态。strokes 是若干条独立笔画，用户可能分几次画完整个圈。
let drawMode = false;
let strokes = [];
let currentStroke = null;
let drawLayer = null;
let isPointerDown = false;

// 两点间距离（米），haversine。前端只用它显示里程，精度够。
function metersBetween(a, b) {
  const R = 6371000;
  const rad = d => d * Math.PI / 180;
  const dLat = rad(b[0] - a[0]);
  const dLng = rad(b[1] - a[1]);
  const x = dLng * Math.cos(rad((a[0] + b[0]) / 2));
  return R * Math.sqrt(x * x + dLat * dLat);
}
// 橡皮：按住划过的地方，删掉半径内的手绘点。
//
// 手绘最常见的修正是「某一段画歪了 / 穿进楼里了」。整笔撤销太粗（一笔就是
// 半圈），清空重画更亏。这里只删局部点，删断的地方按段拆成独立笔画，
// 用户补一笔接回去即可。
let eraseMode = false;
let isErasing = false;
const ERASE_RADIUS_M = 12;

function eraseAt(lat, lng) {
  let touched = false;
  for (let si = strokes.length - 1; si >= 0; si--) {
    const st = strokes[si];
    const pieces = [];
    let seg = [];
    for (const q of st) {
      if (metersBetween(q, [lat, lng]) <= ERASE_RADIUS_M) {
        touched = true;
        if (seg.length >= 2) pieces.push(seg);
        seg = [];
      } else {
        seg.push(q);
      }
    }
    if (seg.length >= 2) pieces.push(seg);
    // 没改动就别动这一笔（pieces 会等于原笔，但对象不同，比较段数+首尾更稳）
    if (!(pieces.length === 1 && pieces[0].length === st.length)) {
      strokes.splice(si, 1, ...pieces);
    }
  }
  if (touched) redrawStrokes();
}

function strokesLength() {
  let m = 0;
  for (const st of strokes) {
    for (let i = 1; i < st.length; i++) m += metersBetween(st[i - 1], st[i]);
  }
  return m;
}
function redrawStrokes() {
  if (!map) return;
  if (drawLayer) map.removeLayer(drawLayer);
  drawLayer = L.featureGroup().addTo(map);
  for (const st of strokes) {
    L.polyline(st, { color: tok('--accent'), weight: 4, opacity: 0.95 }).addTo(drawLayer);
    // 起点单独标一下，用户要知道从哪开跑
    L.circleMarker(st[0], {
      radius: 5, color: tok('--warn'), fillColor: tok('--warn'), fillOpacity: 0.9, weight: 2
    }).addTo(drawLayer).bindTooltip('起点');
  }
  const m = strokesLength();
  let txt = strokes.length
    ? `${strokes.length} 笔 · ${(m / 1000).toFixed(2)} km`
    : '还没画';

  // 记分跑要求顺序经过全部打卡点，画的时候就告诉用户漏了哪个
  if (strokes.length && lastCheckpoints.length) {
    const flat = [];
    for (const st of strokes) flat.push(...st);
    let hit = 0;
    const missed = [];
    for (const c of lastCheckpoints) {
      // 手绘点是 Leaflet 给的 GCJ-02，这里也必须拿打卡点的 GCJ-02 来算距离。
      // 原来写的是 [c.lat, c.lng]（BD-09），两套坐标系混算，500 米上下的偏差
      // 会让「经过/漏掉」判反。坐标拿不到的按「漏掉」计，分母保持一致。
      const ll = coordOf(c);
      if (!ll) { missed.push(`#${c.index}`); continue; }
      let best = Infinity;
      // 点位到任一采样点的距离；采样点本身就够密（3 m 一个）
      for (const q of flat) {
        const d = metersBetween(ll, q);
        if (d < best) best = d;
      }
      if (best < 25) hit++;
      else missed.push(`#${c.index}`);
    }
    txt += ` · 点位 ${hit}/${lastCheckpoints.length}`;
    if (missed.length) txt += `（漏 ${missed.join(',')}）`;
  }
  // 目标里程 vs 实际画了多长 —— 后端只会往日志写一句，界面上看不见。
  // 画短了照样能提交，但成绩按实际里程算，等于白画；这里当场告诉用户差多少。
  if (strokes.length) {
    const targetKm = parseFloat($('rDist') && $('rDist').value);
    const drawnKm = m / 1000;
    if (Number.isFinite(targetKm) && targetKm > 0) {
      const diff = targetKm - drawnKm;
      if (diff > targetKm * 0.1) {
        txt += ` · 目标 ${targetKm.toFixed(2)} km，还差 ${(diff * 1000).toFixed(0)} m`;
      } else if (diff < -targetKm * 0.3) {
        // 画多了不会报错，但成绩只看实际里程，多出来的白跑
        txt += ` · 比目标多 ${(-diff * 1000).toFixed(0)} m（成绩按 ${drawnKm.toFixed(2)} km 算）`;
      } else {
        txt += ` · 目标 ${targetKm.toFixed(2)} km ✓`;
      }
    }
    // 首尾没接上：后端只在 1~120m 之间自动补一段，超了就不补，
    // 提交时会被判「相邻点跳变」。这条比里程差更要紧，必须当场说。
    const flatAll = [];
    for (const st of strokes) flatAll.push(...st);
    if (flatAll.length >= 2) {
      const gap = metersBetween(flatAll[0], flatAll[flatAll.length - 1]);
      if (gap > 120) {
        txt += ` · ⚠ 起点和终点差 ${gap.toFixed(0)} m，超过 120 m 不会自动接上，`;
        txt += `提交会被判跳变，建议补一笔接回去`;
      }
    }
  }
  $('drawInfo').textContent = txt;
}

function setDrawMode(on) {
  drawMode = on;
  if (!map) return;
  if (on) {
    map.dragging.disable();
    map.getContainer().style.cursor = 'crosshair';
    $('drawStart').textContent = '绘制中…';
  } else {
    map.dragging.enable();
    map.getContainer().style.cursor = '';
    $('drawStart').textContent = '继续绘制';
  }
}
function clearDrawing() {
  strokes = [];
  currentStroke = null;
  isPointerDown = false;
  redrawStrokes();
}
function useDrawing() {
  const usable = strokes.filter(s => s.length >= 2);
  if (!usable.length) { alert('先画一条线'); return null; }
  // 多笔按顺序首尾拼成一条，供后端重采样
  const merged = [];
  for (const st of usable) {
    if (merged.length && metersBetween(merged[merged.length - 1], st[0]) < 30) {
      merged.push(...st.slice(1));
    } else {
      merged.push(...st);
    }
  }
  return merged;
}

/* ---------- 禁区标注 ----------
 * OSM 在国内校园基本是空白（实测这个校区整个 bbox 只有 15 个 way、76 个
 * node，一栋楼都没有），Overpass 拉不到建筑轮廓，轨迹就只能按几何直线走，
 * 从教学楼、宿舍楼中间穿过去。
 *
 * 这里让人在地图上圈一次：拖出矩形盖住楼，存到本地 blockers.json，
 * 之后所有规划都会绕开（fence_route::avoid_blockers）。
 */
let blockMode = false, blockStart = null, blockTemp = null, localBlockers = [];
let blockLayer = null;

function blockerRectFromBounds(b) {
  return [
    [b.getSouth(), b.getWest()],
    [b.getSouth(), b.getEast()],
    [b.getNorth(), b.getEast()],
    [b.getNorth(), b.getWest()],
  ];
}

function drawBlockers() {
  if (!blockLayer) return;
  blockLayer.clearLayers();
  localBlockers.forEach(poly => {
    L.polygon(poly, { color: tok('--bad'), weight: 2, dashArray: '5 3', fillOpacity: .18 })
      .addTo(blockLayer);
  });
  const n = localBlockers.length;
  $('blockInfo').textContent = blockMode
    ? (n ? `拖拽继续圈，共 ${n} 块；画完点「保存禁区」` : '在地图上按住拖出一个矩形，把楼盖住')
    : (n ? `已标注 ${n} 块禁区（轨迹会绕开）` : '还没标注禁区');
}

function setBlockMode(v) {
  blockMode = v;
  $('blockStart').textContent = v ? '停止标注' : '标注禁区（画楼）';
  if (map) map.getContainer().style.cursor = v ? 'crosshair' : '';
  if (!v && blockTemp) { blockTemp.remove(); blockTemp = null; }
  blockStart = null;
  drawBlockers();
}

async function loadBlockers() {
  try {
    const r = await api('/api/blockers');
    localBlockers = (r.polys || []).map(p => p.map(q => [q[0], q[1]]));
    drawBlockers();
  } catch (e) {
    $('blockInfo').textContent = '读取已存禁区失败：' + e.message;
  }
}

function initBlockers() {
  if (!map || map.__blockBound) return;
  map.__blockBound = true;
  blockLayer = L.layerGroup().addTo(map);
  $('blockStart').onclick = () => setBlockMode(!blockMode);
  $('blockUndo').onclick = () => {
    if (!localBlockers.length) return;
    localBlockers.pop();
    drawBlockers();
  };
  $('blockSave').onclick = async () => {
    const btn = $('blockSave');
    if (btn.disabled) return;
    // 打卡点回钉会撤销避让（`pin_checkpoints` 无条件把点插回路径），所以
    // 一块盖住打卡点的禁区等于对那个点无效——绕出去又被钉回来。审计链是
    // 「先推再钉」三步互相打架，更彻底的做法是路图求解时就把必经点当输入，
    // 做不到就直接报错，不留静默穿墙。
    // 这里至少在保存那一刻就把话说清楚，别等生成完才发现墙上有个洞。
    if (lastCheckpoints.length && localBlockers.length) {
      const covered = [];
      lastCheckpoints.forEach((c, i) => {
        const ll = coordOf(c);
        if (!ll) return;
        if (localBlockers.some(poly => pointInPoly(poly, ll[0], ll[1]))) {
          const name = (c.pointName || c.name || '').trim();
          covered.push(name ? `#${i + 1} ${name}` : `#${i + 1}`);
        }
      });
      if (covered.length && !confirm(
        `${covered.length} 个打卡点落在你要保存的禁区里：\n\n${covered.join('\n')}\n\n` +
        `这些点必须经过（服务端按轨迹是否到过点位判定），而绕行会被打卡点回钉撤销——` +
        `所以这几块禁区对它们无效，轨迹仍会穿过去。\n\n` +
        `想真正绕开就把禁区缩小、或者挪开不要压住打卡点。\n\n仍然保存？`
      )) return;
    }
    busy(btn, true);
    try {
      const r = await api('/api/blockers', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ polys: localBlockers }),
      });
      $('blockInfo').textContent = `已保存 ${r.saved} 块禁区，之后的轨迹会绕开`;
      setBlockMode(false);
    } catch (e) {
      $('blockInfo').textContent = '保存失败：' + e.message;
    } finally {
      busy(btn, false);
    }
  };
  loadBlockers();
}

function initDrawing() {
  if (!map || map.__drawBound) return;
  map.__drawBound = true;
  const el = map.getContainer();

  const toLatLng = ev => {
    const r = el.getBoundingClientRect();
    return map.containerPointToLatLng(L.point(ev.clientX - r.left, ev.clientY - r.top));
  };

  el.addEventListener('pointerdown', ev => {
    if (blockMode) {
      ev.preventDefault();
      blockStart = toLatLng(ev);
      blockTemp = L.rectangle(L.latLngBounds(blockStart, blockStart), {
        color: '#f85149', weight: 2, fillOpacity: .2,
      }).addTo(map);
      return;
    }
    if (!drawMode) return;
    if (eraseMode) {
      ev.preventDefault();
      isErasing = true;
      try { el.setPointerCapture(ev.pointerId); } catch (e) {}
      const p = toLatLng(ev);
      eraseAt(p.lat, p.lng);
      return;
    }
    ev.preventDefault();
    isPointerDown = true;
    el.setPointerCapture(ev.pointerId);
    const ll = toLatLng(ev);
    currentStroke = [[ll.lat, ll.lng]];
    strokes.push(currentStroke);
    redrawStrokes();
  });

  el.addEventListener('pointermove', ev => {
    if (blockMode && blockStart && blockTemp) {
      blockTemp.setBounds(L.latLngBounds(blockStart, toLatLng(ev)));
      return;
    }
    if (isErasing) {
      ev.preventDefault();
      const p = toLatLng(ev);
      eraseAt(p.lat, p.lng);
      return;
    }
    if (!drawMode || !isPointerDown || !currentStroke) return;
    ev.preventDefault();
    const ll = toLatLng(ev);
    const last = currentStroke[currentStroke.length - 1];
    // 太密的点丢掉，不然一条线几千个点，报文会爆
    if (metersBetween(last, [ll.lat, ll.lng]) < 3) return;
    currentStroke.push([ll.lat, ll.lng]);
    redrawStrokes();
  });

  const finish = ev => {
    if (blockMode && blockStart && blockTemp) {
      const b = blockTemp.getBounds();
      blockTemp.remove();
      blockTemp = null;
      blockStart = null;
      // 太小的当成误点，不记
      const dN = metersBetween([b.getSouth(), b.getWest()], [b.getNorth(), b.getEast()]);
      if (dN >= 8) {
        localBlockers.push(blockerRectFromBounds(b));
        drawBlockers();
      }
      return;
    }
    if (isErasing) {
      isErasing = false;
      try { el.releasePointerCapture(ev.pointerId); } catch (e) {}
      redrawStrokes();
      return;
    }
    if (!isPointerDown) return;
    isPointerDown = false;
    currentStroke = null;
    try { el.releasePointerCapture(ev.pointerId); } catch (e) {}
    redrawStrokes();
  };
  el.addEventListener('pointerup', finish);
  el.addEventListener('pointercancel', finish);
  el.addEventListener('pointerleave', finish);

  $('drawStart').onclick = () => setDrawMode(!drawMode);
  $('drawUndo').onclick = () => { strokes.pop(); redrawStrokes(); };
  $('drawErase').onclick = () => {
    eraseMode = !eraseMode;
    $('drawErase').textContent = eraseMode ? '橡皮（开）' : '橡皮';
    // 没有现成的按钮激活类，直接用强调色标一下，省得改一套 CSS
    $('drawErase').style.color = eraseMode ? 'var(--accent)' : '';
    $('drawErase').style.borderColor = eraseMode ? 'var(--accent)' : '';
    setOut(eraseMode ? '橡皮已开：按住划过要删的那一段（12m 内）' : '橡皮已关，回到绘制');
  };
  $('drawClear').onclick = clearDrawing;
  $('drawUse').onclick = () => {
    const merged = useDrawing();
    if (!merged) return;
    setDrawMode(false);
    $('drawInfo').textContent =
      `已采用 ${(strokesLength() / 1000).toFixed(2)} km，点“生成轨迹”或直接提交`;
  };
}

/* 两个轨迹开关：勾上立刻上图，取消立刻摘下来，不用重新规划 */
document.addEventListener('change', (e) => {
  const id = e.target && e.target.id;
  if (id === 'showTrack' && trackLayer) {
    e.target.checked ? trackLayer.addTo(map) : map.removeLayer(trackLayer);
  }
  if (id === 'showRec' && layer) {
    e.target.checked ? layer.addTo(map) : map.removeLayer(layer);
  }
});


;
/* 记录列表、OBS 轨迹、单条详情与坐标探测。加载顺序约束见 js/core.js 头注释。 */
/* ---------- 记录列表 ---------- */
async function loadRecords() {
  if (!sessionUid()) {
    $('list').innerHTML = '<div class="empty">未选择数据范围 · 在账号列表点「查看」</div>';
    return;
  }
  // 请求期间可能切账号；代次变化说明响应已过期，直接丢弃，不能写进新账号的列表和状态条。
  const token = sessionToken();
  $('list').innerHTML = '<div class="empty"><span class="spin"></span> 加载中…</div>';
  try {
    const data = await api('/api/records?page=1&size=20&type=1');
    if (!sessionIsCurrent(token)) return;
    const rows = pickRows(data);
    setTodayRecords(rows);
    if (!rows.length) {
      $('list').innerHTML = '<div class="empty">这个学期还没有跑步记录</div>';
      return;
    }
    $('list').innerHTML = rows.map((r, i) => recHtml(r, i)).join('');
    [...document.querySelectorAll('.rec')].forEach((el, i) => {
      el.onclick = () => selectRec(rows[i], el);
      // 键盘用户也要能开记录：原来是纯 div + onclick，Tab 根本走不到
      el.onkeydown = (ev) => {
        if (ev.key === 'Enter' || ev.key === ' ') {
          ev.preventDefault();
          selectRec(rows[i], el);
        }
      };
    });
    // rrid 点一下复制。它挂在 .rec 里面，不拦一下的话点它也会选中整条记录。
    [...document.querySelectorAll('.rec .rid')].forEach(el => {
      el.onclick = async (ev) => {
        ev.stopPropagation();
        const id = el.dataset.rrid;
        try {
          await navigator.clipboard.writeText(id);
          const t = el.textContent;
          el.textContent = '已复制 ' + id;
          setTimeout(() => { el.textContent = t; }, 1200);
        } catch {
          // 非 https 或没权限时 clipboard 不可用，退回选中文本让用户手动复制
          const r = document.createRange();
          r.selectNodeContents(el);
          const sel = getSelection();
          sel.removeAllRanges();
          sel.addRange(r);
        }
      };
    });
    selectRec(rows[0], document.querySelector('.rec'));
  } catch (e) {
    if (!sessionIsCurrent(token)) return;
    $('list').innerHTML = '<div class="empty" style="color:var(--bad)">' + esc(e.message) + '</div>';
  }
}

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

/* 列表响应结构在不同版本里可能是 {records:[...]} / {list:[...]} / 直接数组 */
function pickRows(d) {
  if (Array.isArray(d)) return d;
  for (const k of ['records', 'list', 'rows', 'data', 'items']) {
    if (Array.isArray(d?.[k])) return d[k];
  }
  return [];
}

function recHtml(r, i) {
  // 服务端字段是 totalDis（米），后端已归一化出 totalDistance/distanceKm；
  // 这里再兜一层并做量级判断，免得哪天出口改名又变回 0.00 km。
  const dist = km(r, 'totalDistance', 'totalDis', 'total_distance', 'distance');
  const secs = int(r.totalTime ?? r.total_time ?? r.runTime);
  // 服务端判定字段是 complete（bool）。以前读 isValid / status===1，
  // 而服务端根本不给这两个 —— undefined 恒为假，于是每条都显示「未达标」，
  // 哪怕 complete=true、statusInfo 写着「太棒了，恭喜您完成了跑步」。
  const valid = r.complete ?? r.completed ?? r.isValid ?? r.is_valid ?? false;
  const start = r.startTime ?? r.start_time;
  // rrid 必须显示出来。之前它只在代码里当参数用，界面上从来没有过——
  // 结果让用户「把那条记录的 rrid 发我」时，他根本没有任何地方能看到它。
  // 报 issue 时这是唯一能把一条记录指认出来的东西。
  const rid = r.rrid ?? r.id ?? r.recordId;
  return `<div class="rec" data-i="${i}" role="button" tabindex="0"
    aria-label="${dist.toFixed(2)} 公里，${fmtDur(secs)}，${valid ? '有效' : '未达标'}">
    <div class="r1">
      <span class="dist">${dist.toFixed(2)} km</span>
      <span class="tag ${valid ? 'ok' : 'bad'}">${valid ? '有效' : '未达标'}</span>
    </div>
    <div class="r2">
      <span>${fmtDate(start)}</span>
      <span>${fmtDur(secs)}</span>
      <span>${pace(dist, secs)}</span>
    </div>
    ${rid ? `<div class="rid" data-rrid="${esc(rid)}" title="点击复制 rrid">rrid ${esc(rid)}</div>` : ''}
  </div>`;
}

/* ---------- 从 OBS 拉轨迹 ----------
 * 服务端详情接口对工具提交的记录不返回坐标（jsonFromObs=1 → App 查本地库），
 * 但轨迹对象确实在对象存储里，key 规则是 run_data/{rrid/1000000}/{rrid}.json。
 * 用后端 /api/obs/fetch 换 Get 签名下载，浏览器侧用 DecompressionStream('gzip')
 * 解压，再取 run_data.allLocJson。
 */
async function ungzipB64(b64) {
  const bin = Uint8Array.from(atob(b64), c => c.charCodeAt(0));
  const out = new Blob([bin]).stream().pipeThrough(new DecompressionStream('gzip'));
  return await new Response(out).text();
}

/// 把毫秒戳按给定时区偏移格成 YYYYMMDDHH，用来拼 objectKey。
function stampHour(ms, offSec) {
  const d = new Date(ms + offSec * 1000);
  const p = n => String(n).padStart(2, '0');
  return d.getUTCFullYear() + p(d.getUTCMonth() + 1) + p(d.getUTCDate()) + p(d.getUTCHours());
}

/// 从对象存储拉轨迹。**候选 key 逐个试**。
///
/// 这里原来只试 `run_data/{rrid/1000000}/{rrid}.json` 一种，但上传侧用的
/// 是 `run_data/{YYYYMMDDHH}/{uuid}.json`——两套根本不是同一个东西。
/// 一个用 rrid 当文件名、拿前 4 位当「小时段」；另一个用时间戳当小时段、
/// uuid 当文件名。只试一种，另一边传上去就等于白传。
///
/// 所以按可能性从高到低排一串候选，命中就停。真机记录的 key 规则始终
/// 没有硬证据（obs.rs 和前端注释各说一套，都说自己是实测），穷举比我
/// 们继续猜便宜——每个对象才几 KB。
async function obsTrack(rrid, detail) {
  const d = detail || {};
  const uuid = d.uuid || d.runUuid || d.run_uuid || d.fileId;
  const st = num(d.startTime) || num(d.start_time);

  const cands = [];
  // ① 真机格式（前端注释的说法）：rrid 前 4 位当小时段
  cands.push('run_data/' + Math.floor(rrid / 1000000) + '/' + rrid + '.json');
  // ② 我们上传的格式：本地时区（UTC+8）小时段 + uuid
  if (uuid && st) cands.push('run_data/' + stampHour(st, 8 * 3600) + '/' + uuid + '.json');
  // ③ 同一套的 UTC 版本（上传时两份都传了）
  if (uuid && st) cands.push('run_data/' + stampHour(st, 0) + '/' + uuid + '.json');
  // ④ rrid 前 6 位（万一小时段是 YYYYMM 而不是 YYYYMMDD）
  cands.push('run_data/' + Math.floor(rrid / 10000) + '/' + rrid + '.json');
  // ⑤ 兜底目录
  if (uuid && st) cands.push('runData/' + (d.uid || '') + '/' + (d.sportType || 1) + '/' + Math.floor(st / 1000) + '_' + uuid + '.txt');

  for (const key of cands) {
    try {
      const j = await api('/api/obs/fetch', { method: 'POST', body: JSON.stringify({ key }) });
      const obj = j.data ?? j;
      if (!obj || !obj.run_data) continue;
      const wrap = JSON.parse(await ungzipB64(obj.run_data));
      const raw = wrap.allLocJson;
      const arr = typeof raw === 'string' ? JSON.parse(raw) : raw;
      if (!Array.isArray(arr) || arr.length < 2) continue;
      // 走和 findTrack 同一个解析器：gLat/gLng 优先、占位（-1/0）剔除、
      // 输出 [lat, lng]。
      // 原来这里是 `num(p.gLat) || num(p.lat)` + `.filter(p => p.lat && p.lng)`：
      // 判的是「有没有值」，而 -1 是真值，于是 -1,-1 全留下来，整条轨迹
      // 又被画回几内亚湾——兜底路径本身也是坏的。
      const pts = parseCoordArray(arr);
      if (pts.length > 1) {
        console.log('[obs] 命中 key:', key, '点数', pts.length);
        // 一并把原始点带出去：轨迹图只要坐标，但配速曲线要逐点的
        // `speed` / `totalTime`（见 renderPaceChart），重复下载一次不值当。
        return { pts, arr };
      }
    } catch (e) {
      // 404 就是没这个对象，继续试下一个
    }
  }
  console.warn('[obs] 全部候选 key 都没取到轨迹:', cands);
  return null;
}

/* ---------- 单条详情 ---------- */
async function selectRec(r, el) {
  document.querySelectorAll('.rec').forEach(x => x.classList.remove('sel'));
  if (el) el.classList.add('sel');
  const rrid = r.rrid ?? r.id ?? r.recordId;
  layer.clearLayers();
  $('detail').innerHTML = '<span class="spin"></span> 加载轨迹…';
  if (!rrid) { $('detail').textContent = '这条记录没有 rrid'; return; }

  try {
    const d = await api('/api/record/' + rrid);
    let pts = findTrack(d);
    let obsItems = null;
    // 服务端详情不带轨迹点（jsonFromObs=1 时 App 也去查手机本地库），
    // 但轨迹对象一直在 OBS 里：key 是 run_data/{rrid/1000000}/{rrid}.json。
    // 拉下来 → gzip 解压 → 取 run_data.allLocJson → 就能画线。
    //
    // 兜底判据是「**有没有有效点位**」，不是「数组里有没有东西」：
    // findTrack → parseCoordArray 只会吐出通过 valid() 的点，所以 pts.length
    // 就是有效点数，0 才代表接口真的没带坐标。以前写的是 pts.length <= 1，
    // 而 -1,-1 也算有效点（|-1| ≤ 90 当然过），114 个假点把数组塞满，
    // 这里永远判不出「没点位」，OBS 兜底就再也走不到了。
    if (pts.length === 0) {
      $('detail').innerHTML = '<span class="spin"></span> 从 OBS 拉轨迹…';
      const obs = await obsTrack(rrid, d);
      if (obs && obs.pts.length) { pts = obs.pts; obsItems = obs.arr; }
    }
    if (pts.length > 1) {
      const line = L.polyline(pts, { color: '#4493f8', weight: 4, opacity: .9 }).addTo(layer);
      L.circleMarker(pts[0], { radius: 6, color: '#3fb950', fillOpacity: 1 }).addTo(layer);
      L.circleMarker(pts[pts.length - 1], { radius: 6, color: '#f85149', fillOpacity: 1 }).addTo(layer);
      map.fitBounds(line.getBounds(), { padding: [24, 24] });
      map.invalidateSize();
      $('detail').innerHTML = detailHtml(d, pts.length) + paceChartHtml(obsItems, 'recPaceChart');
      renderPaceChart(obsItems, 'recPaceChart');
    } else {
      // 画不出线时**不要移动地图**。这里原来 setView 到成都 (30.5,104.0)，
      // 一个东北某平原校区的记录点进去，地图直接跳到四川，比不画线更迷惑。
      // 保持当前视图即可，用户自己知道这条记录在哪跑的。
      $('detail').innerHTML = detailHtml(d, pts.length) +
        (pts.length === 1
          ? '<div style="margin-top:8px;color:var(--dim)">这条记录只有 1 个有效点位，连不成线。' +
            '（按「有有效点位就不去 OBS」的规则，这里不再兜底。）</div>'
          : '<div style="margin-top:8px;color:var(--dim)">OBS 里也没有这条记录的轨迹对象：' +
            '要么当时上传失败，要么 objectKey 对不上（旧版时区不稳，实测 11-07 那批 ' +
            'UTC+8 的 key 全是 404）。这条记录在哪儿都画不出线。</div>');
    }
  } catch (e) {
    $('detail').innerHTML = '<span style="color:var(--bad)">' + esc(e.message) + '</span>';
  }
}

function detailHtml(d, n) {
  const g = (k, alt) => d[k] ?? alt;
  const dist = km(d, 'totalDistance', 'totalDis', 'total_distance');
  const vdist = km(d, 'validDistance', 'validDis', 'valid_distance');
  const secs = int(g('totalTime', g('total_time')));
  const vsecs = int(g('validTime', g('valid_time')));
  const cal = int(g('calorie'));
  const freq = int(g('avgStepFreq', g('avg_step_freq', g('stepFreq'))));
  const reason = g('unCompleteReason', g('uncomplete_reason'));
  // reasonList 是逐条规则的判定：complete=false 的那几条就是没达标的原因
  const reasons = Array.isArray(d.reasonList)
    ? d.reasonList.filter(x => x && x.complete === false && x.reason).map(x => x.reason)
    : [];
  // rrid 放第一行：报 issue 时它是最常被要的东西，藏在列表里翻起来麻烦
  const rid = g('rrid', g('recordId', g('id')));
  const rows = [
    ...(rid ? [['rrid', String(rid), 'mono']] : []),
    ['总距离', dist.toFixed(2) + ' km'],
    ['有效距离', vdist.toFixed(2) + ' km'],
    ['总时长', fmtDur(secs)],
    ['有效时长', fmtDur(vsecs)],
    ['配速', pace(dist, secs)],
    ['步频', freq ? freq + ' 步/分' : '—'],
    ['消耗', cal ? cal + ' 千卡' : '—'],
    ['轨迹点', n ? n + ' 个' : '无'],
  ];
  if (reasons.length) rows.push(['未通过规则', reasons.join('、')]);
  else if (reason) rows.push(['未达标原因', String(reason)]);
  // jsonFromObs=1 表示这条记录的轨迹在 App 本地库里，服务端不存点——详情页
  // 拉不到坐标是正常的，不是上传失败（见 docs/notes/TRAJECTORY-DISPLAY.md）。
  if (d.jsonFromObs === 1 && n === 0) {
    rows.push(['轨迹来源', 'App 本地库（服务端不存轨迹点）']);
  }
  const wide = new Set(['未通过规则', '未达标原因', '轨迹来源']);
  const mono = new Set(['rrid']);
  return '<div class="detail-grid">' + rows.map(([k, v]) =>
    `<div class="stat${wide.has(k) ? ' wide' : ''}"><span>${k}</span><b${mono.has(k) ? ' class="mono"' : ''}>${esc(String(v))}</b></div>`
  ).join('') + '</div>';
}

/* ---------- 配速曲线 ----------
 * 对标 App「跑步数据总览」里的配速图，但纵轴不再被极端值撑爆：
 * 只画到合理上限（区间上限的 1.6 倍，至少 20 分/公里），超出的点压到顶端
 * 并标红——既能一眼看出「有没有超出学校区间」，又不至于整张图被一个
 * 4000+ 的孤点压成贴顶直线（真机记录最慢也只到 364）。
 *
 * 数据来自 OBS 明细的逐点 `speed`（分/公里）与 `totalTime`（秒）；起步窗口
 * 里 speed 写 0，那是「还没进测速窗口」而不是真配速，直接跳过。
 */
const PACE_FLOOR = 4.0; // 学校要求的配速区间下限（分/公里）
const PACE_CEIL = 10.0; // 上限
const PACE_BODY_MAX = 20.0; // 细节视图主体刻度上限；更高的值进顶端压缩带
// 两种视图：
//   detail —— 0~20 断轴，看清区间分布（默认）
//   full   —— 纵轴跟随最大值，看极端值到底有多深（对齐 App 的观感）
let paceChartMode = 'detail';
// 每张图各自持有数据：记录详情和预演面板可能同时存在，共用一个变量会串。
const paceChartData = new Map();

function paceChartHtml(items, id) {
  if (!Array.isArray(items) || items.length < 3) return '';
  const cid = id || ('paceChart-' + Math.random().toString(36).slice(2, 8));
  paceChartData.set(cid, items);
  return '<div class="pace-chart"><div class="pace-chart-hd">' +
    '<span class="pace-summary">配速（分/公里）</span>' +
    '<button type="button" class="pace-mode" data-pace-toggle="' + cid + '">' +
    (paceChartMode === 'detail' ? '看全览' : '看细节') + '</button>' +
    '</div><canvas id="' + cid + '"></canvas></div>';
}

/* 预览用：plan 只给几何坐标，没有逐点速度。
 * 等时间采样下 dt = 总时长 / 段数，相邻点距离除以它就是这个点的瞬时速度。
 * 这条曲线不含提交阶段叠加的 GPS 冻结仿真，比真实上报更平滑——界面上要写明。 */
function paceFromCoords(coords, durationSec) {
  const n = Array.isArray(coords) ? coords.length : 0;
  if (n < 3 || !(durationSec > 0)) return null;
  const dt = durationSec / (n - 1);
  const items = [];
  for (let i = 0; i < n; i++) {
    let v = 0;
    if (i > 0) {
      const a = coords[i - 1], b = coords[i];
      // 坐标是 [lat, lng]，直接用 draw.js 里那套 haversine。
      // 不用「度数 × 固定米数」的近似：经度每度的实际长度随纬度变化，
      // 固定系数在东北/新疆会把距离算偏一成以上，配速跟着一起偏。
      v = metersBetween(a, b) / dt;
    }
    items.push({ totalTime: i * dt, speed: v > 0 ? 1000 / (60 * v) : 0 });
  }
  return items;
}

// 切换按钮统一用事件委托：两张图共用一个处理器，重绘时不必重新绑定。
document.addEventListener('click', ev => {
  const btn = ev.target.closest('[data-pace-toggle]');
  if (!btn) return;
  const cid = btn.getAttribute('data-pace-toggle');
  const items = paceChartData.get(cid);
  if (!items) return;
  paceChartMode = paceChartMode === 'detail' ? 'full' : 'detail';
  btn.textContent = paceChartMode === 'detail' ? '看全览' : '看细节';
  renderPaceChart(items, cid);
});

function renderPaceChart(items, id) {
  const canvas = document.getElementById(id || 'paceChart');
  if (!canvas || !Array.isArray(items)) return;
  if (!paceChartData.has(canvas.id)) paceChartData.set(canvas.id, items);

  const pts = [];
  let t0 = null;
  for (const p of items) {
    const t = Number(p.totalTime ?? 0);
    if (t0 === null) t0 = t;
    const sp = Number(p.speed);
    if (!Number.isFinite(sp) || sp <= 0) continue;
    pts.push([t - t0, sp]);
  }
  if (pts.length < 3) { canvas.parentElement.remove(); return; }

  const dpr = window.devicePixelRatio || 1;
  const cssW = canvas.parentElement.clientWidth || 480;
  const cssH = 148;
  canvas.style.height = cssH + 'px';
  canvas.width = cssW * dpr;
  canvas.height = cssH * dpr;
  const ctx = canvas.getContext('2d');
  ctx.scale(dpr, dpr);

  const padL = 40, padR = 10, padT = 10, padB = 18;
  const w = cssW - padL - padR, h = cssH - padT - padB;
  const maxT = Math.max(...pts.map(p => p[0])) || 1;
  const maxV = Math.max(...pts.map(p => p[1]));
  const fullView = paceChartMode === 'full';
  const yMax = fullView ? Math.max(maxV, PACE_CEIL) : PACE_BODY_MAX;
  // 压缩带放在**底部**：纵轴配速越大越靠下，>20' 的收纳区自然接在 20' 下面。
  // 放顶部会把 76' 画到 0' 之上，看起来比 0 还快，连曲线方向都会读反。
  const hasTail = !fullView && maxV > PACE_BODY_MAX;
  const tailH = hasTail ? Math.max(12, h * 0.16) : 0;
  const bodyH = h - tailH;
  const X = t => padL + (t / maxT) * w;
  const Y = v => {
    if (fullView) return padT + (Math.min(v, yMax) / yMax) * h;
    if (v <= PACE_BODY_MAX) return padT + (v / PACE_BODY_MAX) * bodyH;
    const span = Math.max(1e-6, maxV - PACE_BODY_MAX);
    const t = Math.min(1, (v - PACE_BODY_MAX) / span);
    return padT + bodyH + tailH * (0.3 + t * 0.7); // 压缩带内越慢越靠下
  };

  const cs = getComputedStyle(document.documentElement);
  const c = n => cs.getPropertyValue(n).trim();

  // 压缩带底色：放在主体下方，标出「20' 以上」的收纳区
  if (hasTail) {
    ctx.fillStyle = 'rgba(210,153,34,.09)';
    ctx.fillRect(padL, padT + bodyH, w, tailH);
    ctx.strokeStyle = 'rgba(210,153,34,.35)';
    ctx.beginPath();
    ctx.moveTo(padL, padT + bodyH); ctx.lineTo(padL + w, padT + bodyH);
    ctx.stroke();
  }

  // 区间带：一眼能看出曲线有没有跑出去
  ctx.fillStyle = 'rgba(74,158,255,.10)';
  ctx.fillRect(padL, Y(PACE_FLOOR), w, Y(PACE_CEIL) - Y(PACE_FLOOR));

  // 横向网格与刻度
  ctx.font = '10px system-ui, sans-serif';
  ctx.lineWidth = 1;
  const ticks = fullView
    ? [0, PACE_FLOOR, PACE_CEIL, Math.round(yMax / 2), yMax]
    : [0, PACE_FLOOR, PACE_CEIL, PACE_BODY_MAX];
  for (const v of ticks) {
    const y = Y(v);
    ctx.strokeStyle = c('--line-soft') || '#21262d';
    ctx.beginPath(); ctx.moveTo(padL, y); ctx.lineTo(padL + w, y); ctx.stroke();
    ctx.fillStyle = c('--dim') || '#8b93a1';
    ctx.fillText(v.toFixed(0) + "'", 2, y + 3);
  }

  // 断轴只在细节视图里有意义
  if (hasTail) {
    const yb = Y(PACE_BODY_MAX);
    ctx.save();
    ctx.setLineDash([4, 3]);
    ctx.strokeStyle = c('--warn') || '#d29922';
    ctx.beginPath(); ctx.moveTo(padL, yb); ctx.lineTo(padL + w, yb); ctx.stroke();
    ctx.restore();
    ctx.fillStyle = c('--warn') || '#d29922';
    ctx.fillText(`↑ 最慢 ${maxV.toFixed(0)}'`, padL + 4, padT + h - 3);
    ctx.textAlign = 'right';
    ctx.fillText(`＞${PACE_BODY_MAX.toFixed(0)}'`, padL + w - 4, padT + bodyH + 11);
    ctx.textAlign = 'left';
  }

  // 曲线：逐段判色，超区间的段标红用细线——满屏红线会让「正不正常」更难判断，
  // 真正要一眼看到的是「红的有多少」，所以同时把点数统计写进标题。
  for (let i = 1; i < pts.length; i++) {
    const [t1, v1] = pts[i - 1], [t2, v2] = pts[i];
    const out = v1 > PACE_CEIL || v2 > PACE_CEIL || v1 < PACE_FLOOR || v2 < PACE_FLOOR;
    ctx.strokeStyle = out ? (c('--bad') || '#f85149') : (c('--accent') || '#4a9eff');
    ctx.lineWidth = out ? 0.8 : 1.6;
    ctx.beginPath(); ctx.moveTo(X(t1), Y(v1)); ctx.lineTo(X(t2), Y(v2)); ctx.stroke();
  }

  // 统计写进标题：偏快/偏慢分开数，合在一起给个百分比看不出问题性质。
  // 最慢值单独列出来——细节视图里它被断轴压缩过，需要文字补足。
  const fast = pts.filter(([, v]) => v < PACE_FLOOR).length;
  const slow = pts.filter(([, v]) => v > PACE_CEIL).length;
  const summary = canvas.parentElement.querySelector('.pace-summary');
  if (summary) {
    const inRange = pts.length - fast - slow;
    summary.textContent = `配速（分/公里）· 区间内 ${inRange}/${pts.length}` +
      (fast ? ` · 偏快 ${fast}` : '') +
      (slow ? ` · 偏慢 ${slow}（最慢 ${maxV.toFixed(0)}'）` : '');
  }

  // 时间轴
  ctx.fillStyle = c('--dim') || '#8b93a1';
  const mins = Math.round(maxT / 60);
  const step = Math.max(1, Math.round(mins / 4));
  for (let m = 0; m <= mins; m += step) {
    ctx.fillText(m + '′', X(m * 60) - 6, cssH - 4);
  }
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
  await loadAccounts();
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

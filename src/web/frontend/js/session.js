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
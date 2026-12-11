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

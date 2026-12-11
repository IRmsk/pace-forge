/* 控制台行为测试的启动器：在 jsdom 里加载真实构建产物，替掉网络与地图。 */
import { readFileSync } from 'node:fs';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { JSDOM } from 'jsdom';

const HERE = dirname(fileURLToPath(import.meta.url));
const WEB = resolve(HERE, '..');
const REPO = resolve(WEB, '..');

const html = readFileSync(resolve(REPO, 'src/web/frontend/index.html'), 'utf8');
const bundle = readFileSync(resolve(WEB, 'dist/js/bundle.js'), 'utf8');

/// 构造一个 fetch 响应，形状与 api() 的读取方式一致。
function respond(data, status = 200) {
  return {
    ok: status >= 200 && status < 300,
    status,
    headers: { get: () => 'application/json' },
    json: async () => data,
  };
}

/// 可手动放行的请求队列：同 URL 的多次请求按先来后到排队。
function deferred(route) {
  const waiting = [];
  const early = [];
  const entry = {
    /// 放行一条响应；data 即接口的 data 字段。
    respond(data) {
      const payload = respond({ ok: true, data });
      if (waiting.length) waiting.shift()(payload);
      else early.push(payload);
    },
    get pending() { return waiting.length; },
  };
  route(() => new Promise((done) => {
    if (early.length) done(early.shift());
    else waiting.push(done);
  }));
  return entry;
}

export async function createConsole() {
  const dom = new JSDOM(html, {
    url: 'http://localhost/',
    runScripts: 'outside-only',
    pretendToBeVisual: true,
  });
  const { window } = dom;
  const routes = [];

  const route = (match, handler) => routes.push({ match, handler });
  window.fetch = (url, opt) => {
    const u = String(url);
    for (const r of routes) {
      const hit = typeof r.match === 'string' ? u.startsWith(r.match) : r.match.test(u);
      if (hit) return Promise.resolve(r.handler(u, opt)).then((x) => x);
    }
    return Promise.resolve(respond({ ok: false, error: '未配置路由：' + u }, 404));
  };

  window.confirm = () => true;
  window.matchMedia = () => ({ matches: false, addEventListener() {}, removeEventListener() {} });

  route('/api/health', () => respond({ ok: true, data: { version: 'test' } }));
  // 默认没有当前账号：boot() 直接进工作台，账号由用例自行 enter。
  let meValue = null;
  // 单独模拟服务端 current 与 /api/me 不一致的情况（T11）。
  let consoleCurrent = null;
  route('/api/console', () => respond({
    ok: true,
    data: { consoleAuth: false, current: consoleCurrent },
  }));
  let meResponse = respond({ ok: false, error: '未登录', kind: 'auth' }, 401);
  route('/api/me', () => meResponse);

  const records = deferred(route.bind(null, '/api/records'));
  const semester = deferred(route.bind(null, '/api/semester'));
  // 账号概况单独匹配，别让它落进账号列表的队列里。
  route(/\/api\/accounts\/[^/]+\/summary$/, () => respond({ ok: true, data: {} }));
  const accounts = deferred(route.bind(null, '/api/accounts'));
  const run = deferred(route.bind(null, '/api/run'));

  window.eval(bundle);

  // 地图、外网探测与轨迹绘制与本次测试无关；保留记录列表与学期的真实逻辑。
  window.initMap = () => {};
  window.loadEgress = () => {};
  window.drawPreview = () => {};
  window.selectRec = () => {};

  // jsdom 未实现 <dialog> 的模态方法；T4 只关心我们自己的开关状态。
  const dialog = window.HTMLDialogElement?.prototype;
  if (dialog && !dialog.showModal) {
    dialog.showModal = function showModal() { this.open = true; };
    dialog.close = function close(value) {
      this.open = false;
      this.returnValue = value ?? '';
      this.dispatchEvent(new window.Event('close'));
    };
  }

  const doc = window.document;
  const RealDate = window.Date;
  const enter = (id, name = id) => {
    window.enter({ id, uid: id, name });
  };

  // 初始 boot 会拉一次账号列表；先结算它，用例里的队列从 0 开始。
  await new Promise((r) => setTimeout(r, 20));
  if (accounts.pending) accounts.respond({ count: 0, ready: 0, accounts: [] });

  return {
    window,
    document: doc,
    /// 追加一条接口路由（T8 这类一次性场景用），与内置 deferred 路由同权。
    route,
    /// 构造与 api() 读取方式一致的响应体。
    respond,
    records,
    semester,
    accounts,
    run,
    enter,
    /// 设置 /api/me 的返回；传 null 恢复未登录。
    setMe: (me) => {
      meValue = me;
      consoleCurrent = me ? (me.id || me.uid) : null;
      meResponse = me
        ? respond({ ok: true, data: me })
        : respond({ ok: false, error: '未登录', kind: 'auth' }, 401);
    },
    /// 只设置 /api/console 的 current，保留 /api/me 原返回（T11 用）。
    setConsoleCurrent: (id) => { consoleCurrent = id; },
    /// 让 /api/me 返回指定错误，模拟身份接口故障（T12 用）。
    setMeError: (message, status = 500) => {
      meResponse = respond({ ok: false, error: message, kind: 'auth' }, status);
    },
    /// 读取控制台里的全局状态（sessionUid() 等），只用于断言。
    read: (expr) => window.eval(expr),
    /// 固定页面里的“现在”，用来模拟定时器跨过午夜；传 null 恢复真实时间。
    setNow: (ms) => {
      if (ms == null) { window.Date = RealDate; return; }
      window.Date = class extends RealDate {
        constructor(...args) {
          if (args.length === 0) super(ms);
          else super(...args);
        }
        static now() { return ms; }
      };
    },
    /// 等一轮微任务与定时器回调，让请求链推进到下一次 await。
    flush: (ms = 10) => new Promise((r) => setTimeout(r, ms)),
    text: (id) => doc.getElementById(id)?.textContent || '',
    /// 关掉页面：清理状态条定时器与未结算请求的计时器。
    dispose: () => {
      try { window.stopSessionTimers(); } catch (_) {}
      window.close();
    },
  };
}
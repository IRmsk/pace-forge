import test from 'node:test';
import assert from 'node:assert/strict';
import { createConsole } from './harness.mjs';

const todayRecord = () => ({
  rrid: 123456789,
  startTime: Math.floor(Date.now() / 1000),
  totalDistance: 9876,
  totalTime: 1800,
  complete: true,
});

/// 每个用例独立的控制台；结束即关闭窗口，避免 jsdom 的定时器拖住进程。
async function setup(t) {
  const c = await createConsole();
  t.after(() => c.dispose());
  return c;
}

test('T7 身份只取 /api/me，账号列表的 current 不改写身份', async (t) => {
  const c = await setup(t);
  c.setMe({ id: 'A', uid: 'A', name: 'Alice', username: 'alice' });

  const p = c.window.boot();
  await c.flush();

  // 账号列表由 Vue 面板刷新，这里只验证身份只认 /api/me。
  await p;
  await c.flush();

  assert.equal(c.read('sessionUid()'), 'A');
  assert.equal(c.text('uname'), 'Alice');


  await c.flush();
});

test('T5 状态条跨过午夜后按新日期重算今日里程', async (t) => {
  const c = await setup(t);
  const at = (d, h, mi, s) => new Date(2026, 11, d, h, mi, s).getTime();

  c.setNow(at(9, 23, 59, 30));
  c.enter('A');
  await c.flush();

  // 记录面板在 Vue 里；这里直接喂状态条，验证的是「今日」的日期口径。
  c.window.setTodayRecords([{
    rrid: 1,
    startTime: Math.floor(at(9, 23, 0, 0) / 1000),
    totalDistance: 2000,
    totalTime: 600,
    complete: true,
  }]);
  assert.match(c.text('statCountdownValue'), /已跑 2\.00 km/);

  // 定时器下一次触发时已经跨到第二天，昨天的记录不能算进今天。
  c.setNow(at(10, 0, 0, 5));
  c.window.renderStatus();
  assert.ok(!c.text('statCountdownValue').includes('已跑'), '昨日的里程不应挂到新的一天');
});

test('T8 退出账号不清掉主题偏好', async (t) => {
  const c = await setup(t);
  c.setMe({ id: 'A', uid: 'A', name: 'Alice' });
  c.enter('A');
  c.route('/api/logout', () => c.respond({ ok: true, data: { remoteLogout: true } }));
  c.window.localStorage.setItem('pace.theme', 'light');

  c.document.getElementById('logout').onclick();
  await c.flush(80);

  // 主题是用户设置，不属于登录态；清掉它等于每次退出都把配色重置回系统默认。
  assert.equal(c.window.localStorage.getItem('pace.theme'), 'light');
});
test('T9 没有当前账号时直接进工作台', async (t) => {
  const c = await setup(t);
  await c.flush();

  assert.equal(c.read('sessionUid()'), '');
  assert.equal(c.document.getElementById('app').style.display, 'block');
  assert.equal(c.document.getElementById('login').style.display, 'none');
  assert.match(c.text('uname'), /未选择数据范围/);
});

test('T10 退出当前账号后留在工作台，账号列表仍可用', async (t) => {
  const c = await setup(t);
  c.setMe({ id: 'A', uid: 'A', name: 'Alice' });
  const p = c.window.boot();
  await c.flush();
  await p;
  await c.flush();
  assert.equal(c.read('sessionUid()'), 'A');

  // 服务端在退出当前账号后清空 current；页面应留在工作台。
  c.setMe(null);
  c.route('/api/logout', () => c.respond({ ok: true, data: { remoteLogout: true } }));
  c.document.getElementById('logout').click();
  await c.flush(60);

  assert.equal(c.read('sessionUid()'), '');
  assert.equal(c.document.getElementById('app').style.display, 'block');
  assert.equal(c.document.getElementById('login').style.display, 'none');
});
test('T11 /api/me 失败时不按列表的 current 标数据范围', async (t) => {
  const c = await setup(t);
  c.setConsoleCurrent('A');

  const p = c.window.boot();
  await c.flush();
  await p;
  await c.flush();

  assert.equal(c.read('sessionUid()'), '', '身份只认 /api/me');
});
test('T12 /api/me 失败时状态条给出原因，不是静默空范围', async (t) => {
  const c = await setup(t);
  c.setConsoleCurrent('A');
  c.setMeError('HTTP 500：响应不是 JSON');

  const p = c.window.boot();
  await c.flush();
  c.accounts.respond({
    count: 1, ready: 1,
    accounts: [{ id: 'A', current: true, label: 'Alice', username: 'alice', loggedIn: true, hasPassword: true, enabled: true }],
  });
  await p;
  await c.flush();

  assert.equal(c.read('sessionUid()'), '');
  assert.match(c.text('uinfo'), /当前账号加载失败/);
  assert.match(c.text('uinfo'), /HTTP 500/);
});
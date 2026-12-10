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

test('T1 切号后，旧账号的迟到记录响应被丢弃', async (t) => {
  const c = await setup(t);

  c.enter('A');
  await c.flush();
  c.enter('B');
  await c.flush();
  assert.equal(c.records.pending, 2);

  c.records.respond({ records: [todayRecord()] }); // A 的响应，此时已经是 B
  await c.flush();
  assert.ok(!c.text('list').includes('9.88 km'), '旧账号记录不应写进新账号列表');
  assert.match(c.text('list'), /加载中/);

  c.records.respond({ records: [] }); // B 的正常响应
  await c.flush();
  assert.match(c.text('list'), /还没有跑步记录/);
});

test('T1b 同一账号的正常记录响应仍会写入', async (t) => {
  const c = await setup(t);

  c.enter('A');
  await c.flush();
  c.records.respond({ records: [todayRecord()] });
  await c.flush();

  assert.match(c.text('list'), /9\.88 km/);
});

test('T2 切号后，旧账号的迟到学期响应被丢弃', async (t) => {
  const c = await setup(t);

  c.enter('A');
  await c.flush();
  c.document.getElementById('semBtn').click();
  await c.flush();

  c.enter('B');
  await c.flush();
  assert.equal(c.semester.pending, 1);

  c.semester.respond({
    summary: { semesterValidDis: 500000 },
    goal: { targetDis: 1000000 },
  });
  await c.flush();

  assert.equal(c.text('statKm'), '—', '旧账号的学期里程不应写入状态条');
  // 首次进入也走同一段清理，文案不假定「用户切过号」。
  assert.match(c.text('semOut'), /查学期/);

  c.records.respond({ records: [] }); // A 的记录
  c.records.respond({ records: [] }); // B 的记录
  await c.flush();
});

test('T2b 同一账号的学期响应仍会写入状态条', async (t) => {
  const c = await setup(t);

  c.enter('A');
  await c.flush();
  c.document.getElementById('semBtn').click();
  await c.flush();

  c.semester.respond({
    summary: { semesterValidDis: 500000 },
    goal: { targetDis: 1000000 },
  });
  await c.flush();

  assert.match(c.text('statKm'), /500\.00 km/);
  assert.match(c.text('statGoal'), /1000\.0 km/);

  c.records.respond({ records: [] });
  await c.flush();
});

test('T3 切号后，旧账号的账号列表响应不改身份与倒计时', async (t) => {
  const c = await setup(t);

  c.enter('A');
  await c.flush();
  c.window.loadAccounts();
  await c.flush();
  assert.equal(c.accounts.pending, 1);

  c.enter('B');
  await c.flush();

  // 这份响应属于 A（current=A），此时页面已经是 B。
  c.accounts.respond({
    current: 'A',
    count: 1,
    ready: 1,
    accounts: [{ id: 'A', current: true, label: 'A', lastSubmitMs: Date.now() }],
  });
  await c.flush();

  assert.equal(c.read('sessionUid()'), 'B');
  assert.equal(c.text('statCountdownValue'), '—', '旧账号的提交冷却不应挂到新账号');

  c.records.respond({ records: [] });
  c.records.respond({ records: [] });
  await c.flush();
});

test('T3b 同一账号的账号列表响应仍会更新倒计时', async (t) => {
  const c = await setup(t);

  c.enter('A');
  await c.flush();
  c.window.loadAccounts();
  await c.flush();

  c.accounts.respond({
    current: 'A',
    count: 1,
    ready: 1,
    accounts: [{ id: 'A', current: true, label: 'A', lastSubmitMs: Date.now() }],
  });
  await c.flush();

  assert.equal(c.read('sessionUid()'), 'A');
  assert.match(c.text('statCountdownValue'), /后可提交/);

  c.records.respond({ records: [] });
  await c.flush();
});

test('T7 身份只取 /api/me，账号列表的 current 不改写身份', async (t) => {
  const c = await setup(t);
  c.setMe({ id: 'A', uid: 'A', name: 'Alice', username: 'alice' });

  const p = c.window.boot();
  await c.flush();
  assert.equal(c.accounts.pending, 1, 'boot 应在取到 /api/me 后刷新账号列表');

  // 服务端账号列表里的 current 与 /api/me 不一致时，以 /api/me 为准。
  c.accounts.respond({
    current: 'B', count: 1, ready: 1,
    accounts: [{ id: 'B', current: true, label: 'Bob', lastSubmitMs: Date.now() }],
  });
  await p;
  await c.flush();

  assert.equal(c.read('sessionUid()'), 'A');
  assert.equal(c.text('uname'), 'Alice');

  // 确认层展示的账号与提交携带的身份一致。
  c.window.openRunReview({
    dist: 1, dur: 6, mode: 1, modeName: '记分跑',
    st: null, when: '现在', caution: '',
  });
  assert.match(c.text('reviewSummary'), /Alice/);

  c.records.respond({ records: [] });
  await c.flush();
});

test('T4 提交进行中关闭确认层无效，请求结束后才关闭', async (t) => {
  const c = await setup(t);

  c.enter('A');
  await c.flush();

  c.window.openRunReview({
    dist: 2, dur: 12, mode: 1, modeName: '记分跑',
    st: null, when: '现在', caution: '',
  });
  const d = c.document.getElementById('runReview');
  assert.equal(d.open, true);

  c.document.getElementById('reviewConfirm').click();
  await c.flush();
  assert.equal(c.run.pending, 1, '提交请求应已发出');

  // 请求还没回来，关闭按钮不应生效。
  c.document.getElementById('reviewCancel').click();
  await c.flush();
  assert.equal(d.open, true, '请求未结算前不能关闭');

  c.run.respond({
    submitted: true, recordId: 1, distance: 2000, steps: 2500,
    cadence: 175, obsKeys: 3, logs: [],
  });
  await c.flush();

  assert.equal(d.open, false, '请求结束后由成功路径关闭');
  assert.match(c.text('planOut'), /提交成功/);

  // submitRun 成功后刷新记录与账号列表。
  c.records.respond({ records: [] });
  c.accounts.respond({ current: 'A', count: 1, ready: 1, accounts: [] });
  await c.flush();
});

test('T5 定时器跨过午夜后按新日期重算今日里程', async (t) => {
  const c = await setup(t);
  const at = (d, h, mi, s) => new Date(2026, 11, d, h, mi, s).getTime();

  c.setNow(at(9, 23, 59, 30));
  c.enter('A');
  await c.flush();

  c.records.respond({
    records: [{
      rrid: 1,
      startTime: Math.floor(at(9, 23, 0, 0) / 1000),
      totalDistance: 2000,
      totalTime: 600,
      complete: true,
    }],
  });
  await c.flush();
  assert.match(c.text('statCountdownValue'), /已跑 2\.00 km/);

  // 定时器下一次触发时已经跨到第二天，昨天的记录不能算进今天。
  c.setNow(at(10, 0, 0, 5));
  c.window.renderStatus();
  assert.ok(!c.text('statCountdownValue').includes('已跑'), '昨日的里程不应挂到新的一天');
});

test('T6 地图点选与清空锚点同步状态条和输入框', async (t) => {
  const c = await setup(t);
  c.enter('A');
  await c.flush();

  c.window.setPickLocation(31.2304, 121.4737, true);
  assert.equal(c.document.getElementById('llLat').value, '31.230400');
  assert.equal(c.document.getElementById('llLng').value, '121.473700');
  assert.equal(c.document.getElementById('llCoord').value, 'gcj02');
  assert.equal(c.text('statAnchor'), '31.230400, 121.473700');

  c.window.clearLoc();
  assert.equal(c.document.getElementById('llLat').value, '');
  assert.equal(c.text('statAnchor'), '配置锚点');

  // 手动输入走 input 事件，锚点文字立即跟上，不依赖地图。
  c.document.getElementById('llLat').value = '30.5';
  c.document.getElementById('llLng').value = '114.3';
  c.document.getElementById('llLat').dispatchEvent(new c.window.Event('input'));
  assert.equal(c.text('statAnchor'), '30.5, 114.3');

  c.records.respond({ records: [] });
  await c.flush();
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
test('T9 没有当前账号时直接进工作台，不请求记录', async (t) => {
  const c = await setup(t);
  await c.flush();

  assert.equal(c.read('sessionUid()'), '');
  assert.equal(c.document.getElementById('app').style.display, 'block');
  assert.equal(c.document.getElementById('login').style.display, 'none');
  assert.match(c.text('uname'), /未选择数据范围/);
  assert.match(c.text('list'), /未选择数据范围/);
  assert.equal(c.records.pending, 0, '没有数据范围时不该请求记录');
});

test('T10 退出当前账号后留在工作台，账号列表仍可用', async (t) => {
  const c = await setup(t);
  c.setMe({ id: 'A', uid: 'A', name: 'Alice' });
  const p = c.window.boot();
  await c.flush();
  c.records.respond({ records: [] });
  c.accounts.respond({
    count: 1, ready: 1,
    accounts: [{ id: 'A', current: true, label: 'Alice', loggedIn: true, hasPassword: true }],
  });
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
  assert.match(c.text('list'), /未选择数据范围/);

  c.accounts.respond({
    count: 1, ready: 0,
    accounts: [{ id: 'A', current: false, label: 'Alice', username: 'alice', loggedIn: false, hasPassword: true, enabled: true }],
  });
  await c.flush();
  assert.match(c.text('accList'), /待登录/);
});
test('T11 /api/me 失败时不按列表的 current 标数据范围', async (t) => {
  const c = await setup(t);
  c.setConsoleCurrent('A');

  const p = c.window.boot();
  await c.flush();
  c.accounts.respond({
    count: 1, ready: 1,
    accounts: [{ id: 'A', current: true, label: 'Alice', username: 'alice', loggedIn: true, hasPassword: true, enabled: true }],
  });
  await p;
  await c.flush();

  assert.equal(c.read('sessionUid()'), '', '身份只认 /api/me');
  assert.equal(c.document.querySelectorAll('.accrow.current').length, 0);
  assert.ok(!c.text('accList').includes('数据范围'), '列表不能自己标数据范围');
  const view = c.document.querySelector('button[data-act="switch"]');
  assert.equal(view.disabled, false, '「查看」必须可用，否则用户被卡住');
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
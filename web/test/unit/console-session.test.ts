/* 控制台会话的行为测试：身份只认 /api/me、没有范围仍进工作台、口令失效回解锁层、
 * 今日里程跨午夜重算、锚点写回。模块状态是单例，每个用例用 resetModules 取新实例。 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const mocks = vi.hoisted(() => ({
  get: vi.fn(),
  post: vi.fn(),
  token: { value: '' },
}));

vi.mock('../../../src/web/frontend/composables/useConsole', () => ({
  api: { get: mocks.get, post: mocks.post },
  probeConsole: (candidate?: string) => mocks.get('/api/console', candidate),
  rememberConsoleToken: (value: string) => {
    mocks.token.value = value;
  },
  currentConsoleToken: () => mocks.token.value,
}));

async function loadSession() {
  vi.resetModules();
  const mod = await import('../../../src/web/frontend/composables/useConsoleSession');
  return mod.useConsoleSession();
}

function consoleAuthError() {
  return Object.assign(new Error('需要控制台口令'), { status: 401, kind: 'console_auth' });
}

function prepareDom() {
  document.body.innerHTML = `
    <input id="llLat" />
    <input id="llLng" />
    <input id="llCoord" />
  `;
  sessionStorage.clear();
}

describe('useConsoleSession', () => {
  beforeEach(() => {
    mocks.get.mockReset();
    mocks.post.mockReset();
    mocks.token.value = '';
    prepareDom();
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it('身份取 /api/me 并进入工作台', async () => {
    mocks.get.mockImplementation((url: string) => {
      if (url === '/api/console') return Promise.resolve({ consoleAuth: false, current: 'A' });
      if (url === '/api/me') return Promise.resolve({ id: 'A', name: 'Alice' });
      if (url === '/api/egress-ip') return Promise.resolve({ ok: true, ip: '1.2.3.4' });
      throw new Error(`未配置路由：${url}`);
    });

    const session = await loadSession();
    await session.boot();

    expect(session.sessionId.value).toBe('A');
    expect(session.displayName.value).toBe('Alice');
    expect(session.entered.value).toBe(true);
  });

  it('没有当前账号时直接进工作台，身份为空', async () => {
    mocks.get.mockImplementation((url: string) => {
      if (url === '/api/console') return Promise.resolve({ consoleAuth: false, current: null });
      if (url === '/api/egress-ip') return Promise.resolve({ ip: '1.2.3.4' });
      throw new Error(`未配置路由：${url}`);
    });

    const session = await loadSession();
    await session.boot();

    expect(session.sessionId.value).toBe('');
    expect(session.entered.value).toBe(true);
    expect(session.displayName.value).toBe('未选择数据范围');
  });

  it('/api/me 失败时状态条给出原因，不把列表的 current 当身份', async () => {
    mocks.get.mockImplementation((url: string) => {
      if (url === '/api/console') return Promise.resolve({ consoleAuth: false, current: 'A' });
      if (url === '/api/me') return Promise.reject(new Error('HTTP 500：响应不是 JSON'));
      if (url === '/api/egress-ip') return Promise.resolve({});
      throw new Error(`未配置路由：${url}`);
    });

    const session = await loadSession();
    await session.boot();

    expect(session.sessionId.value).toBe('');
    expect(session.userInfo.value).toContain('当前账号加载失败');
    expect(session.userInfo.value).toContain('HTTP 500');
  });

  it('口令失效回到解锁层，并清掉本机保存的口令', async () => {
    mocks.get.mockRejectedValue(consoleAuthError());

    const session = await loadSession();
    mocks.token.value = 'stale';
    await session.boot();

    expect(session.entered.value).toBe(false);
    expect(session.phase.value).toBe('unlock');
    expect(session.unlockMessage.value).toContain('控制台口令不正确');
    expect(mocks.token.value).toBe('');
  });

  it('候选口令通过后记住它，后续请求继续使用', async () => {
    mocks.get.mockImplementation((url: string) => {
      if (url === '/api/console') return Promise.resolve({ consoleAuth: true, current: null });
      if (url === '/api/egress-ip') return Promise.resolve({});
      throw new Error(`未配置路由：${url}`);
    });

    const session = await loadSession();
    await session.boot('good-token');

    expect(mocks.get).toHaveBeenCalledWith('/api/console', 'good-token');
    expect(mocks.token.value).toBe('good-token');
    expect(session.lockVisible.value).toBe(true);
  });

  it('今日里程跨过午夜后按新日期重算', async () => {
    vi.useFakeTimers();
    vi.setSystemTime(new Date(2026, 11, 9, 23, 59, 30));
    mocks.get.mockResolvedValue({});

    const session = await loadSession();
    session.startClock();
    session.setTodayRecords([
      {
        startTime: Math.floor(new Date(2026, 11, 9, 23, 0, 0).getTime() / 1000),
        totalDistance: 2000,
        totalTime: 600,
      },
    ]);
    expect(session.todayText.value).toBe('已跑 2.00 km');

    vi.setSystemTime(new Date(2026, 11, 10, 0, 0, 5));
    vi.advanceTimersByTime(1000);

    expect(session.todayText.value).not.toContain('已跑');
    session.stopClock();
  });

  it('锚点写回输入框并同步状态条，清空后回到占位文案', async () => {
    mocks.get.mockResolvedValue({});
    const session = await loadSession();

    session.setAnchor(30.1234567, 104.5, 'gcj02');

    expect((document.getElementById('llLat') as HTMLInputElement).value).toBe('30.123457');
    expect((document.getElementById('llLng') as HTMLInputElement).value).toBe('104.500000');
    expect((document.getElementById('llCoord') as HTMLInputElement).value).toBe('gcj02');
    expect(session.anchorText.value).toBe('30.123457, 104.500000');

    session.clearAnchor();
    expect(session.anchorText.value).toBe('配置锚点');
  });

  it('退出账号后重新 boot，服务端未确认时把结果交回调用方', async () => {
    mocks.get.mockImplementation((url: string) => {
      if (url === '/api/console') return Promise.resolve({ consoleAuth: false, current: null });
      if (url === '/api/egress-ip') return Promise.resolve({});
      throw new Error(`未配置路由：${url}`);
    });
    mocks.post.mockResolvedValue({ remoteLogout: false });

    const session = await loadSession();
    const confirmed = await session.logoutAccount();

    expect(mocks.post).toHaveBeenCalledWith('/api/logout');
    expect(confirmed).toBe(false);
    expect(session.sessionId.value).toBe('');
  });
});

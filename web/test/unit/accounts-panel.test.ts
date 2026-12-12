/* 账号面板的行为测试：列表与概况、切号代次、切换后调 boot、删除走对话框确认。 */
import { flushPromises, mount } from '@vue/test-utils';
import { beforeEach, afterEach, describe, expect, it, vi } from 'vitest';

const mocks = vi.hoisted(() => ({
  get: vi.fn(),
  post: vi.fn(),
  del: vi.fn(),
  warning: vi.fn(),
  boot: vi.fn(),
  sessionUid: vi.fn(),
  setCountdown: vi.fn(),
}));

vi.mock('../../../src/web/frontend/composables/useConsole', () => ({
  api: { get: mocks.get, post: mocks.post, del: mocks.del },
}));
vi.mock('../../../src/web/frontend/composables/useConsoleSession', () => ({
  useConsoleSession: () => ({
    boot: mocks.boot,
    sessionUid: mocks.sessionUid,
    setCountdown: mocks.setCountdown,
  }),
}));
vi.mock('naive-ui', () => ({
  useDialog: () => ({ warning: mocks.warning }),
}));

import AccountPanel from '../../../src/web/frontend/components/AccountPanel.vue';

const accountA = {
  id: 'A',
  label: 'Alice',
  username: 'alice',
  school: 'S',
  loggedIn: true,
  hasPassword: true,
  enabled: true,
  lastSubmitMs: 111,
};
const accountB = {
  id: 'B',
  label: 'Bob',
  username: 'bob',
  school: 'S',
  loggedIn: false,
  hasPassword: true,
  enabled: true,
};

function routeAccounts(url: string) {
  if (url === '/api/accounts') {
    return Promise.resolve({ count: 2, ready: 2, accounts: [accountA, accountB] });
  }
  if (url === '/api/accounts/A/summary') {
    return Promise.resolve({
      todayKm: 1.2,
      semester: { validDis: 5000, targetDis: 10000, daysLeft: 3 },
    });
  }
  throw new Error(`未配置路由：${url}`);
}

describe('AccountPanel', () => {
  beforeEach(() => {
    mocks.get.mockReset();
    mocks.post.mockReset();
    mocks.del.mockReset();
    mocks.warning.mockReset();
    mocks.boot.mockReset().mockResolvedValue(undefined);
    mocks.sessionUid.mockReset().mockReturnValue('A');
    mocks.setCountdown.mockReset();
    mocks.get.mockImplementation(routeAccounts);
  });

  afterEach(() => {
    for (const key of ['readDur', 'resolveStartAt', 'paceLocBody']) {
      delete (window as unknown as Record<string, unknown>)[key];
    }
  });

  it('渲染账号列表与概况，并用当前身份的 lastSubmitMs 驱动倒计时', async () => {
    const wrapper = mount(AccountPanel);
    await flushPromises();
    await flushPromises();

    expect(wrapper.text()).toContain('Alice');
    expect(wrapper.text()).toContain('Bob');
    expect(wrapper.text()).toContain('已登录');
    expect(wrapper.text()).toContain('待登录');
    expect(wrapper.text()).toContain('1.20 km');
    expect(mocks.setCountdown).toHaveBeenCalledWith(111);
    wrapper.unmount();
  });

  it('切换数据范围后重新同步会话', async () => {
    mocks.post.mockResolvedValue({});
    const wrapper = mount(AccountPanel);
    await flushPromises();
    await flushPromises();

    const bobRow = wrapper.findAll('.accrow')[1];
    await bobRow.findAll('button')[0].trigger('click');
    await flushPromises();

    expect(mocks.post).toHaveBeenCalledWith('/api/accounts/B/switch');
    expect(mocks.boot).toHaveBeenCalled();
    wrapper.unmount();
  });

  it('删除账号先走对话框确认，确认后才发 DELETE', async () => {
    mocks.warning.mockImplementation((opts: { onPositiveClick?: () => void }) => {
      opts.onPositiveClick?.();
    });
    mocks.del.mockResolvedValue({ remoteLogout: true });

    const wrapper = mount(AccountPanel);
    await flushPromises();
    await flushPromises();

    const aliceRow = wrapper.findAll('.accrow')[0];
    const buttons = aliceRow.findAll('button');
    await buttons[buttons.length - 1].trigger('click');
    await flushPromises();

    expect(mocks.warning).toHaveBeenCalled();
    expect(mocks.del).toHaveBeenCalledWith('/api/accounts/A');
    expect(mocks.boot).toHaveBeenCalled();
    wrapper.unmount();
  });

  it('切号后迟到的账号列表响应不渲染', async () => {
    let resolveAccounts: ((value: unknown) => void) | undefined;
    mocks.get.mockImplementation((url: string) => {
      if (url === '/api/accounts') {
        return new Promise((resolve) => {
          resolveAccounts = resolve;
        });
      }
      return routeAccounts(url);
    });

    const wrapper = mount(AccountPanel);
    await flushPromises();
    document.dispatchEvent(new CustomEvent('pace:session-reset'));
    resolveAccounts?.({ count: 1, ready: 1, accounts: [accountA] });
    await flushPromises();

    expect(wrapper.text()).not.toContain('Alice');
    wrapper.unmount();
  });

  it('删除确认框按 Esc 或点遮罩关闭后释放忙碌状态', async () => {
    let opts: { onEsc?: () => void; onMaskClick?: () => void } | undefined;
    mocks.warning.mockImplementation((o: typeof opts) => {
      opts = o;
      return { destroy: vi.fn() };
    });

    const wrapper = mount(AccountPanel);
    await flushPromises();
    await flushPromises();

    const aliceRow = wrapper.findAll('.accrow')[0];
    const buttons = aliceRow.findAll('button');
    await buttons[buttons.length - 1].trigger('click');
    await flushPromises();

    expect(typeof opts?.onEsc).toBe('function');
    expect(typeof opts?.onMaskClick).toBe('function');
    opts?.onMaskClick?.();
    await flushPromises();
    expect(mocks.del).not.toHaveBeenCalled();

    // 忙碌状态已释放：切号按钮仍然可用。
    mocks.post.mockResolvedValue({});
    const bobRow = wrapper.findAll('.accrow')[1];
    await bobRow.findAll('button')[0].trigger('click');
    await flushPromises();
    expect(mocks.post).toHaveBeenCalledWith('/api/accounts/B/switch');
    wrapper.unmount();
  });

  it('accounts-reload 默认不绕过 90 秒概况缓存', async () => {
    const summaryCalls = () =>
      mocks.get.mock.calls.filter((c) => String(c[0]).includes('/summary')).length;

    const wrapper = mount(AccountPanel);
    await flushPromises();
    await flushPromises();
    expect(summaryCalls()).toBe(1);

    document.dispatchEvent(new CustomEvent('pace:accounts-reload'));
    await flushPromises();
    await flushPromises();
    expect(summaryCalls()).toBe(1);

    document.dispatchEvent(new CustomEvent('pace:accounts-reload', { detail: { force: true } }));
    await flushPromises();
    await flushPromises();
    expect(summaryCalls()).toBe(2);
    wrapper.unmount();
  });

  it('批量刷把同一个时长传给补跑时刻与 /api/batch', async () => {
    document.body.insertAdjacentHTML(
      'beforeend',
      '<input id="rDist" value="2" /><select id="rRunMode"><option value="1">1</option></select>',
    );
    const resolveStartAt = vi.fn(async () => null);
    (window as unknown as Record<string, unknown>).readDur = () => 20;
    (window as unknown as Record<string, unknown>).resolveStartAt = resolveStartAt;
    (window as unknown as Record<string, unknown>).paceLocBody = () => ({});
    mocks.warning.mockImplementation((opts: { onPositiveClick?: () => void }) => {
      opts.onPositiveClick?.();
    });
    mocks.post.mockResolvedValue({ submitted: 1, total: 1, results: [] });

    const wrapper = mount(AccountPanel);
    await flushPromises();
    await flushPromises();
    const btn = wrapper.findAll('button').find((b) => b.text() === '批量刷');
    await btn?.trigger('click');
    await flushPromises();

    expect(resolveStartAt).toHaveBeenCalledWith(20);
    const call = mocks.post.mock.calls.find((c) => c[0] === '/api/batch');
    expect((call?.[1] as { duration: number }).duration).toBe(20);
    wrapper.unmount();
  });
});

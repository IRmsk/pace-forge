/* 账号面板的行为测试：列表与概况、切号代次、切换后调 boot、删除走对话框确认。 */
import { flushPromises, mount } from '@vue/test-utils';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const mocks = vi.hoisted(() => ({
  get: vi.fn(),
  post: vi.fn(),
  del: vi.fn(),
  warning: vi.fn(),
}));

vi.mock('../../../src/web/frontend/composables/useConsole', () => ({
  api: { get: mocks.get, post: mocks.post, del: mocks.del },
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
    mocks.get.mockImplementation(routeAccounts);
    (window as unknown as { boot?: unknown }).boot = vi.fn().mockResolvedValue(undefined);
    (window as unknown as { sessionUid?: unknown }).sessionUid = () => 'A';
    (window as unknown as { setCountdown?: unknown }).setCountdown = vi.fn();
  });

  afterEach(() => {
    delete (window as unknown as { boot?: unknown }).boot;
    delete (window as unknown as { sessionUid?: unknown }).sessionUid;
    delete (window as unknown as { setCountdown?: unknown }).setCountdown;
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
    expect(window.setCountdown).toHaveBeenCalledWith(111);
    wrapper.unmount();
  });

  it('切换数据范围后调用经典脚本的 boot()', async () => {
    mocks.post.mockResolvedValue({});
    const wrapper = mount(AccountPanel);
    await flushPromises();
    await flushPromises();

    const bobRow = wrapper.findAll('.accrow')[1];
    await bobRow.findAll('button')[0].trigger('click');
    await flushPromises();

    expect(mocks.post).toHaveBeenCalledWith('/api/accounts/B/switch');
    expect(window.boot).toHaveBeenCalled();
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
    expect(window.boot).toHaveBeenCalled();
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
});

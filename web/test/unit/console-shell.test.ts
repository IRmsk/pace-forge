/* 外壳的可见性回归：退出账号只清当前数据范围，页面仍留在工作台，主题偏好不被清掉。
 * 面板用替身，避免地图、ECharts 与账号请求干扰；StatusStrip 保留真实实现，
 * 用来断言用户能看到的文案。 */
import { flushPromises, mount } from '@vue/test-utils';
import { beforeEach, describe, expect, it, vi } from 'vitest';

const mocks = vi.hoisted(() => ({
  get: vi.fn(),
  post: vi.fn(),
  current: { value: 'A' as string | null },
}));

vi.mock('../../../src/web/frontend/composables/useConsole', () => ({
  api: { get: mocks.get, post: mocks.post },
  probeConsole: () => mocks.get('/api/console'),
  rememberConsoleToken: () => {},
  currentConsoleToken: () => '',
}));

vi.mock('../../../src/web/frontend/components/AccountPanel.vue', () => ({
  default: { name: 'AccountPanel', setup: () => () => null },
}));
vi.mock('../../../src/web/frontend/components/RunPanel.vue', () => ({
  default: { name: 'RunPanel', setup: () => () => null },
}));
vi.mock('../../../src/web/frontend/components/MapView.vue', () => ({
  default: { name: 'MapView', setup: () => () => null },
}));
vi.mock('../../../src/web/frontend/components/RecordsPanel.vue', () => ({
  default: { name: 'RecordsPanel', setup: () => () => null },
}));
vi.mock('../../../src/web/frontend/components/SettingsPanel.vue', () => ({
  default: { name: 'SettingsPanel', setup: () => () => null },
}));
vi.mock('../../../src/web/frontend/components/TopBar.vue', () => ({
  default: { name: 'TopBar', setup: () => () => null },
}));
vi.mock('../../../src/web/frontend/components/LoginGate.vue', () => ({
  default: { name: 'LoginGate', setup: () => () => null },
}));

import App from '../../../src/web/frontend/App.vue';
import { useConsoleSession } from '../../../src/web/frontend/composables/useConsoleSession';

describe('App 外壳', () => {
  beforeEach(() => {
    mocks.get.mockReset();
    mocks.post.mockReset();
    mocks.current.value = 'A';
    localStorage.clear();
    mocks.get.mockImplementation((url: string) => {
      if (url === '/api/console')
        return Promise.resolve({ consoleAuth: false, current: mocks.current.value });
      if (url === '/api/me')
        return Promise.resolve({ id: 'A', name: 'Alice', username: 'alice' });
      if (url === '/api/health') return Promise.resolve({ version: 'test' });
      if (url === '/api/egress-ip') return Promise.resolve({});
      throw new Error(`未配置路由：${url}`);
    });
    mocks.post.mockImplementation((url: string) => {
      if (url === '/api/logout') {
        mocks.current.value = null;
        return Promise.resolve({ remoteLogout: true });
      }
      throw new Error(`未配置路由：${url}`);
    });
  });

  it('中栏只承载一个当前对象，右栏只剩记录列表', async () => {
    const wrapper = mount(App, { global: { stubs: { teleport: true } } });
    await flushPromises();

    const panels = wrapper.findAll('section.result-panel');
    expect(panels).toHaveLength(1);
    expect(panels[0].find('#vue-map').exists()).toBe(true);
    expect(panels[0].find('#vue-result').exists()).toBe(true);
    expect(panels[0].find('#detail').exists()).toBe(true);

    // 归属栏可在两种对象间切换；没选过记录时记录一侧不可点。
    const tabs = panels[0].findAll('.view-tab');
    expect(tabs.map((t) => t.text())).toEqual(['预演', '历史记录']);
    expect(tabs[1].attributes('disabled')).toBeDefined();

    const right = wrapper.find('.col-right');
    expect(right.find('#vue-result').exists()).toBe(false);
    expect(right.find('#vue-records').exists()).toBe(true);
    expect(right.findAll('section.panel')).toHaveLength(1);

    wrapper.unmount();
  });

  it('退出账号后仍在工作台，且不清主题偏好（T8/T10）', async () => {
    const wrapper = mount(App, { global: { stubs: { teleport: true } } });
    await flushPromises();

    const app = wrapper.find('#app');
    const login = wrapper.find('#login');
    expect(app.attributes('style') || '').not.toContain('display: none');
    expect(login.attributes('style') || '').toContain('display: none');
    expect(wrapper.text()).toContain('Alice');

    localStorage.setItem('pace.theme', 'light');
    const session = useConsoleSession();
    await session.logoutAccount();
    await flushPromises();

    // 退出只结束当前账号的上游会话；控制台入口没有退出，页面仍在工作台。
    expect(session.sessionId.value).toBe('');
    expect(wrapper.find('#app').attributes('style') || '').not.toContain('display: none');
    expect(wrapper.find('#login').attributes('style') || '').toContain('display: none');
    expect(wrapper.text()).toContain('未选择数据范围');
    // 主题是用户设置，不属于账号会话。
    expect(localStorage.getItem('pace.theme')).toBe('light');

    wrapper.unmount();
  });
});

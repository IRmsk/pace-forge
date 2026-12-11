/* 刷跑面板的行为测试：预演请求体、提交前确认、取消不发请求。
 * 地图与曲线由各自的组件测试覆盖，这里替掉 MapView 的桥接与 ECharts。 */
import { flushPromises, mount } from '@vue/test-utils';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const mocks = vi.hoisted(() => ({
  get: vi.fn(),
  post: vi.fn(),
  warning: vi.fn(),
  uid: 'A',
}));

vi.mock('../../../src/web/frontend/composables/useConsole', () => ({
  api: { get: mocks.get, post: mocks.post, del: vi.fn() },
}));
vi.mock('../../../src/web/frontend/composables/useConsoleSession', () => ({
  sessionUid: () => mocks.uid,
  sessionDisplayName: () => 'Alice',
}));
vi.mock('naive-ui', () => ({
  useDialog: () => ({ warning: mocks.warning }),
}));
vi.mock('vue-echarts', () => ({
  default: { name: 'VChart', props: ['option'], template: '<div class="vchart-stub" />' },
}));

import RunPanel from '../../../src/web/frontend/components/RunPanel.vue';

function prepareDom() {
  document.body.innerHTML = `
    <div id="vue-run"></div>
    <div id="vue-result"></div>
    <span id="uname">Alice</span>
    <section id="resultPanel"></section>
  `;
}

describe('RunPanel', () => {
  beforeEach(() => {
    mocks.get.mockReset();
    mocks.post.mockReset();
    mocks.warning.mockReset();
    prepareDom();
    mocks.uid = 'A';
    (window as unknown as { paceLocBody?: unknown }).paceLocBody = () => ({
      lat: 30,
      lng: 104,
      coord: 'gcj02',
    });
    (window as unknown as { paceEndBody?: unknown }).paceEndBody = () => ({});
    (window as unknown as { useDrawing?: unknown }).useDrawing = () => null;
    (window as unknown as { paceDrawPreview?: unknown }).paceDrawPreview = vi.fn();
    (window as unknown as { paceInitDrawing?: unknown }).paceInitDrawing = vi.fn();
    (window as unknown as { paceSetDrawMode?: unknown }).paceSetDrawMode = vi.fn();
    window.matchMedia = () => ({
      matches: false,
      addEventListener() {},
      removeEventListener() {},
    }) as MediaQueryList;
  });

  afterEach(() => {
    for (const key of [
      'paceLocBody',
      'paceEndBody',
      'useDrawing',
      'paceDrawPreview',
      'paceInitDrawing',
      'paceSetDrawMode',
    ]) {
      delete (window as unknown as Record<string, unknown>)[key];
    }
  });

  it('生成轨迹：提交距离、跑法与中心点，自动时长现算', async () => {
    mocks.post.mockResolvedValue({
      online: true,
      fence: { name: '操场', ring: [] },
      coords: [],
      checkpointTotal: 0,
      logs: [],
      note: '',
    });

    const wrapper = mount(RunPanel, { global: { stubs: { teleport: true } } });
    await flushPromises();
    const planBtn = wrapper.findAll('button').find((b) => b.text() === '生成轨迹');
    await planBtn?.trigger('click');
    await flushPromises();

    expect(mocks.post).toHaveBeenCalledTimes(1);
    const [url, body] = mocks.post.mock.calls[0] as [string, Record<string, unknown>];
    expect(url).toBe('/api/plan');
    expect(body).toMatchObject({
      distance: 2,
      mode: 'free',
      sportType: 1,
      runMode: 1,
      preferRoads: true,
      lat: 30,
      lng: 104,
      coord: 'gcj02',
    });
    expect(typeof body.duration).toBe('number');
    expect(Number(body.duration)).toBeGreaterThan(0);
    wrapper.unmount();
  });

  it('提交记录：确认后带 expectUid 与当前参数发 /api/run', async () => {
    mocks.warning.mockImplementation((opts: { onPositiveClick?: () => void }) => {
      opts.onPositiveClick?.();
    });
    mocks.post.mockResolvedValue({
      submitted: true,
      recordId: 9,
      distance: 2000,
      steps: 2500,
      cadence: 175,
      obsKeys: 3,
      logs: [],
    });

    const wrapper = mount(RunPanel, { global: { stubs: { teleport: true } } });
    await flushPromises();
    const runBtn = wrapper.findAll('button').find((b) => b.text() === '提交记录');
    await runBtn?.trigger('click');
    await flushPromises();

    const [url, body] = mocks.post.mock.calls[0] as [string, Record<string, unknown>];
    expect(url).toBe('/api/run');
    expect(body).toMatchObject({
      distance: 2,
      expectUid: 'A',
      sportType: 1,
      runMode: 1,
      mode: 'free',
      lat: 30,
      lng: 104,
    });
    wrapper.unmount();
  });

  it('提交前取消：不发出 /api/run', async () => {
    mocks.warning.mockImplementation(() => {
      // 用户点取消：不调用 onPositiveClick。
    });

    const wrapper = mount(RunPanel, { global: { stubs: { teleport: true } } });
    await flushPromises();
    const runBtn = wrapper.findAll('button').find((b) => b.text() === '提交记录');
    await runBtn?.trigger('click');
    await flushPromises();

    expect(mocks.warning).toHaveBeenCalled();
    expect(mocks.post).not.toHaveBeenCalled();
    wrapper.unmount();
  });

  it('切号时关闭未确认的提交对话框', async () => {
    const destroy = vi.fn();
    mocks.warning.mockImplementation(() => ({ destroy }));

    const wrapper = mount(RunPanel, { global: { stubs: { teleport: true } } });
    await flushPromises();
    const runBtn = wrapper.findAll('button').find((b) => b.text() === '提交记录');
    await runBtn?.trigger('click');
    await flushPromises();

    expect(mocks.warning).toHaveBeenCalled();
    window.paceCloseRunReview?.();
    await flushPromises();

    expect(destroy).toHaveBeenCalled();
    expect(mocks.post).not.toHaveBeenCalled();
    wrapper.unmount();
  });
});

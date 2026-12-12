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
import { useViewMode } from '../../../src/web/frontend/composables/useViewMode';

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
    useViewMode().resetView();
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
    (window as unknown as { paceRedrawStrokes?: unknown }).paceRedrawStrokes = vi.fn();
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
      'paceRedrawStrokes',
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
    const { mode, meta } = useViewMode();
    expect(mode.value).toBe('preview');
    expect(meta.value.badge).toBe('未提交');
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
    expect(useViewMode().meta.value.badge).toBe('已提交');
    wrapper.unmount();
  });

  it('提交接口返回未提交时，归属栏按实际结果显示', async () => {
    mocks.warning.mockImplementation((opts: { onPositiveClick?: () => void }) => {
      opts.onPositiveClick?.();
    });
    mocks.post.mockResolvedValue({ submitted: false, logs: [] });

    const wrapper = mount(RunPanel, { global: { stubs: { teleport: true } } });
    await flushPromises();
    const runBtn = wrapper.findAll('button').find((b) => b.text() === '提交记录');
    await runBtn?.trigger('click');
    await flushPromises();

    expect(useViewMode().mode.value).toBe('preview');
    expect(useViewMode().meta.value.badge).toBe('未提交');
    wrapper.unmount();
  });

  it('记录视角下点生成轨迹立即切回预演', async () => {
    let resolvePlan: ((value: unknown) => void) | undefined;
    mocks.post.mockImplementation(
      () =>
        new Promise((resolve) => {
          resolvePlan = resolve;
        }),
    );
    useViewMode().setView('record', {
      detail: '2026-12-12 06:56 · rrid 111',
      badge: '有效',
    });

    const wrapper = mount(RunPanel, { global: { stubs: { teleport: true } } });
    await flushPromises();
    const planBtn = wrapper.findAll('button').find((b) => b.text() === '生成轨迹');
    await planBtn?.trigger('click');

    const { mode, meta } = useViewMode();
    expect(mode.value).toBe('preview');
    expect(meta.value.detail).toBe('生成中…');

    resolvePlan?.({ coords: [], logs: [], note: '' });
    await flushPromises();

    // 记录本身仍在：归属栏切回记录时不需要重新拉详情。
    const view = useViewMode();
    view.switchTo('record');
    expect(view.mode.value).toBe('record');
    expect(view.meta.value.detail).toContain('rrid 111');
    wrapper.unmount();
  });

  it('预演在途时切去记录，响应回来不把视角抢回去', async () => {
    let resolvePlan: ((value: unknown) => void) | undefined;
    mocks.post.mockImplementation(
      () =>
        new Promise((resolve) => {
          resolvePlan = resolve;
        }),
    );

    const wrapper = mount(RunPanel, { global: { stubs: { teleport: true } } });
    await flushPromises();
    const planBtn = wrapper.findAll('button').find((b) => b.text() === '生成轨迹');
    await planBtn?.trigger('click');
    await flushPromises();

    // 请求还没回来，用户点了一条记录。
    useViewMode().setView('record', { detail: 'rrid 222', badge: '有效' });
    resolvePlan?.({ coords: [], logs: [], note: '' });
    await flushPromises();

    const view = useViewMode();
    expect(view.mode.value).toBe('record');
    expect(view.meta.value.detail).toContain('rrid 222');

    view.switchTo('preview');
    expect(view.meta.value.badge).toBe('未提交');
    wrapper.unmount();
  });

  it.each(['生成轨迹', '提交记录'])('切号后迟到的起点时间错误不写入新账号：%s', async (label) => {
    let rejectStart: ((e: Error) => void) | undefined;
    mocks.get.mockImplementation((url: string) => {
      if (url.startsWith('/api/starttimes')) {
        return new Promise((_, reject) => {
          rejectStart = reject;
        });
      }
      throw new Error(`未配置路由：${url}`);
    });

    const wrapper = mount(RunPanel, { global: { stubs: { teleport: true } } });
    await flushPromises();
    await wrapper.find('#rWhen').setValue('at');
    const btn = wrapper.findAll('button').find((b) => b.text() === label);
    await btn?.trigger('click');
    await flushPromises();

    // 切号：代次递增，中栏复位。
    document.dispatchEvent(new CustomEvent('pace:session-reset'));
    useViewMode().resetView();
    rejectStart?.(new Error('需要控制台口令'));
    await flushPromises();

    const view = useViewMode();
    expect(view.mode.value).toBe('preview');
    expect(view.meta.value).toEqual({ detail: '尚未生成', badge: '' });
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

  it('步数框填 2500 时请求体是数字，留空发 0', async () => {
    mocks.post.mockResolvedValue({ coords: [], logs: [], note: '' });
    const wrapper = mount(RunPanel, { global: { stubs: { teleport: true } } });
    await flushPromises();

    await wrapper.find('#rSteps').setValue('2500');
    const planBtn = wrapper.findAll('button').find((b) => b.text() === '生成轨迹');
    await planBtn?.trigger('click');
    await flushPromises();
    expect((mocks.post.mock.calls[0][1] as { steps: number }).steps).toBe(2500);

    await wrapper.find('#rSteps').setValue('');
    await planBtn?.trigger('click');
    await flushPromises();
    expect((mocks.post.mock.calls[1][1] as { steps: number }).steps).toBe(0);
    wrapper.unmount();
  });

  it('只填海拔最高值时整段海拔都不发', async () => {
    mocks.warning.mockImplementation((opts: { onPositiveClick?: () => void }) => {
      opts.onPositiveClick?.();
    });
    mocks.post.mockResolvedValue({ submitted: false, logs: [] });
    const wrapper = mount(RunPanel, { global: { stubs: { teleport: true } } });
    await flushPromises();

    await wrapper.find('#rAltMax').setValue('500');
    const runBtn = wrapper.findAll('button').find((b) => b.text() === '提交记录');
    await runBtn?.trigger('click');
    await flushPromises();

    const body = mocks.post.mock.calls[0][1] as Record<string, unknown>;
    expect('altMin' in body).toBe(false);
    expect('altMax' in body).toBe(false);
    wrapper.unmount();
  });

  it('连点两次提交只开一个确认框', async () => {
    mocks.warning.mockImplementation(() => ({ destroy: vi.fn() }));
    const wrapper = mount(RunPanel, { global: { stubs: { teleport: true } } });
    await flushPromises();

    const runBtn = wrapper.findAll('button').find((b) => b.text() === '提交记录');
    await runBtn?.trigger('click');
    await runBtn?.trigger('click');
    await flushPromises();

    expect(mocks.warning).toHaveBeenCalledTimes(1);
    wrapper.unmount();
  });

  it('预演请求在途时不再发第二个请求', async () => {
    let resolvePlan: ((value: unknown) => void) | undefined;
    mocks.post.mockImplementation(
      () =>
        new Promise((resolve) => {
          resolvePlan = resolve;
        }),
    );
    const wrapper = mount(RunPanel, { global: { stubs: { teleport: true } } });
    await flushPromises();

    const planBtn = wrapper.findAll('button').find((b) => b.text() === '生成轨迹');
    await planBtn?.trigger('click');
    await planBtn?.trigger('click');
    await flushPromises();
    expect(mocks.post).toHaveBeenCalledTimes(1);

    resolvePlan?.({ coords: [], logs: [], note: '' });
    await flushPromises();
    await planBtn?.trigger('click');
    await flushPromises();
    expect(mocks.post).toHaveBeenCalledTimes(2);
    wrapper.unmount();
  });

  it('自动时长只算一次，补跑时刻与请求体用同一个时长', async () => {
    mocks.get.mockResolvedValue({ startMs: 1, startText: '07:20', stopText: '07:40' });
    mocks.warning.mockImplementation((opts: { onPositiveClick?: () => void }) => {
      opts.onPositiveClick?.();
    });
    mocks.post.mockResolvedValue({ submitted: true, logs: [] });
    const wrapper = mount(RunPanel, { global: { stubs: { teleport: true } } });
    await flushPromises();

    await wrapper.find('#rWhen').setValue('ago');
    const runBtn = wrapper.findAll('button').find((b) => b.text() === '提交记录');
    await runBtn?.trigger('click');
    await flushPromises();

    const startUrl = mocks.get.mock.calls[0][0] as string;
    const durSec = Number(new URLSearchParams(startUrl.split('?')[1]).get('dur'));
    const body = mocks.post.mock.calls[0][1] as { duration: number };
    expect(Math.round(body.duration * 60)).toBe(durSec);
    wrapper.unmount();
  });

  it('距离无效时不请求补跑时刻', async () => {
    const wrapper = mount(RunPanel, { global: { stubs: { teleport: true } } });
    await flushPromises();

    await wrapper.find('#rWhen').setValue('ago');
    await wrapper.find('#rDist').setValue('');
    const runBtn = wrapper.findAll('button').find((b) => b.text() === '提交记录');
    await runBtn?.trigger('click');
    await flushPromises();

    expect(mocks.get).not.toHaveBeenCalled();
    expect(mocks.post).not.toHaveBeenCalled();
    wrapper.unmount();
  });

  it('手绘为空时中断提交并弹出必看提示', async () => {
    (window as unknown as { useDrawing?: unknown }).useDrawing = () => {
      mocks.warning({ title: '先画一条线' });
      return null;
    };
    const wrapper = mount(RunPanel, { global: { stubs: { teleport: true } } });
    await flushPromises();

    await wrapper.find('#rMode').setValue('draw');
    const runBtn = wrapper.findAll('button').find((b) => b.text() === '提交记录');
    await runBtn?.trigger('click');
    await flushPromises();

    expect(mocks.warning).toHaveBeenCalledWith(expect.objectContaining({ title: '先画一条线' }));
    expect(mocks.post).not.toHaveBeenCalled();
    wrapper.unmount();
  });

  it('切跑法清掉上一次结果并给出提示', async () => {
    const wrapper = mount(RunPanel, { global: { stubs: { teleport: true } } });
    await flushPromises();

    await wrapper.find('#rMode').setValue('stadium');
    await flushPromises();

    const out = wrapper.find('#planOut');
    expect(out.text()).toContain('已切到操场绕圈');
    wrapper.unmount();
  });

  it('切到手绘不自动进入绘制模式，改距离会刷新手绘差值', async () => {
    const wrapper = mount(RunPanel, { global: { stubs: { teleport: true } } });
    await flushPromises();

    await wrapper.find('#rMode').setValue('draw');
    await flushPromises();
    const setDrawMode = window.paceSetDrawMode as unknown as ReturnType<typeof vi.fn>;
    expect(setDrawMode).not.toHaveBeenCalledWith(true);

    await wrapper.find('#rDist').setValue('3');
    await flushPromises();
    const redraw = window.paceRedrawStrokes as unknown as ReturnType<typeof vi.fn>;
    expect(redraw).toHaveBeenCalled();
    wrapper.unmount();
  });

  it('失败时清掉上一次成功的配速曲线', async () => {
    mocks.post.mockResolvedValueOnce({
      online: true,
      fence: { name: '操场', ring: [] },
      coords: [
        [30, 104],
        [30.001, 104.001],
        [30.002, 104.002],
      ],
      duration: 12,
      checkpointTotal: 0,
      logs: [],
      note: '',
    });
    const wrapper = mount(RunPanel, { global: { stubs: { teleport: true } } });
    await flushPromises();

    const planBtn = wrapper.findAll('button').find((b) => b.text() === '生成轨迹');
    await planBtn?.trigger('click');
    await flushPromises();
    expect(wrapper.find('.pace-chart').exists()).toBe(true);

    mocks.post.mockRejectedValueOnce(new Error('服务端错误'));
    await planBtn?.trigger('click');
    await flushPromises();
    expect(wrapper.find('.pace-chart').exists()).toBe(false);
    expect(wrapper.find('#planOut').text()).toContain('服务端错误');
    wrapper.unmount();
  });
});

/* 记录列表面板的行为测试：列表渲染、自动选中第一条、切号丢弃迟到响应、
 * 无数据范围的提示。详情与曲线用 mock 的 drawRecordTrack 断言调用。 */
import { flushPromises, mount } from '@vue/test-utils';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const mocks = vi.hoisted(() => ({
  get: vi.fn(),
  post: vi.fn(),
  uid: 'A',
}));

vi.mock('../../../src/web/frontend/composables/useConsole', () => ({
  api: { get: mocks.get, post: mocks.post },
}));
vi.mock('../../../src/web/frontend/composables/useConsoleSession', () => ({
  sessionUid: () => mocks.uid,
}));
// ECharts 在 jsdom 里没有 canvas；曲线数值由 PaceChart 自己的测试覆盖。
vi.mock('vue-echarts', () => ({
  default: { name: 'VChart', props: ['option'], template: '<div class="vchart-stub" />' },
}));

import RecordsPanel from '../../../src/web/frontend/components/RecordsPanel.vue';
import { useViewMode } from '../../../src/web/frontend/composables/useViewMode';

const rowA = {
  rrid: 111,
  startTime: Date.now(),
  totalDistance: 9876,
  totalTime: 1800,
  complete: true,
};
const rowB = {
  rrid: 222,
  startTime: Date.now() - 86400000,
  totalDistance: 2000,
  totalTime: 600,
  complete: false,
};

const detailA = {
  rrid: 111,
  totalDistance: 9876,
  validDistance: 9000,
  totalTime: 1800,
  validTime: 1700,
  calorie: 300,
  avgStepFreq: 175,
  coords: [
    [30.1, 104.2],
    [30.2, 104.3],
  ],
};

function setScope(uid: string) {
  mocks.uid = uid;
}

function routeDetail(url: string) {
  if (url.startsWith('/api/record/')) return Promise.resolve(detailA);
  throw new Error(`未配置路由：${url}`);
}

describe('RecordsPanel', () => {
  beforeEach(() => {
    mocks.get.mockReset();
    mocks.post.mockReset();
    setScope('A');
    useViewMode().resetView();
    (window as unknown as { drawRecordTrack?: unknown }).drawRecordTrack = vi.fn();
  });

  afterEach(() => {
    delete (window as unknown as { drawRecordTrack?: unknown }).drawRecordTrack;
  });

  it('加载列表不自动切走视角，点击记录才加载详情', async () => {
    mocks.get.mockImplementation((url: string) =>
      url.startsWith('/api/records')
        ? Promise.resolve({ records: [rowA, rowB] })
        : routeDetail(url),
    );

    const wrapper = mount(RecordsPanel);
    await flushPromises();

    expect(wrapper.findAll('.rec')).toHaveLength(2);
    expect(wrapper.text()).toContain('9.88 km');
    expect(wrapper.text()).toContain('2.00 km');
    expect(wrapper.text()).toContain('有效');
    expect(wrapper.text()).toContain('未达标');
    // 后台加载只填列表：不拉详情，也不把中栏切到记录视角。
    expect(mocks.get).not.toHaveBeenCalledWith('/api/record/111');
    expect(useViewMode().mode.value).toBe('preview');

    await wrapper.findAll('.rec')[0].trigger('click');
    await flushPromises();

    expect(wrapper.find('.detail-grid').text()).toContain('9.00 km');
    expect(wrapper.find('.detail-grid').text()).toContain('175 步/分');
    expect(useViewMode().mode.value).toBe('record');
    // 选中时立即清屏，详情返回后再画一次。
    const calls = vi.mocked(window.drawRecordTrack as () => void).mock.calls;
    expect(calls).toHaveLength(2);
    expect(calls[0][0]).toEqual([]);
    expect(calls[1][0]).toEqual(detailA.coords);
    wrapper.unmount();
  });

  it('记录列表刷新不切走当前预演', async () => {
    mocks.get.mockImplementation((url: string) =>
      url.startsWith('/api/records')
        ? Promise.resolve({ records: [rowA, rowB] })
        : routeDetail(url),
    );
    const view = useViewMode();
    view.setView('preview', { detail: '2 km / 12.0 分', badge: '未提交' });

    const wrapper = mount(RecordsPanel);
    await flushPromises();
    document.dispatchEvent(new CustomEvent('pace:records-reload'));
    await flushPromises();

    expect(view.mode.value).toBe('preview');
    expect(view.meta.value.detail).toBe('2 km / 12.0 分');
    expect(mocks.get).not.toHaveBeenCalledWith('/api/record/111');
    wrapper.unmount();
  });

  it('空列表给出明确文案', async () => {
    mocks.get.mockImplementation(() => Promise.resolve({ records: [] }));

    const wrapper = mount(RecordsPanel);
    await flushPromises();

    expect(wrapper.text()).toContain('这个学期还没有跑步记录');
    wrapper.unmount();
  });

  it('切号后迟到的记录响应不写进新账号', async () => {
    let resolveRecords: ((value: unknown) => void) | undefined;
    mocks.get.mockImplementation((url: string) => {
      if (url.startsWith('/api/records')) {
        return new Promise((resolve) => {
          resolveRecords = resolve;
        });
      }
      return routeDetail(url);
    });

    const wrapper = mount(RecordsPanel);
    await flushPromises();
    document.dispatchEvent(new CustomEvent('pace:session-reset'));
    resolveRecords?.({ records: [rowA] });
    await flushPromises();
    await flushPromises();

    expect(wrapper.text()).not.toContain('9.88 km');
    expect(wrapper.text()).toContain('加载中');
    wrapper.unmount();
  });

  it('没有数据范围时不请求记录，直接提示选账号', async () => {
    setScope('');

    const wrapper = mount(RecordsPanel);
    await flushPromises();

    expect(wrapper.text()).toContain('未选择数据范围');
    expect(mocks.get).not.toHaveBeenCalled();
    wrapper.unmount();
  });

  it('点击第二条记录会切换到它的详情', async () => {
    mocks.get.mockImplementation((url: string) => {
      if (url.startsWith('/api/records')) return Promise.resolve({ records: [rowA, rowB] });
      if (url === '/api/record/222') return Promise.resolve({ ...detailA, rrid: 222 });
      return routeDetail(url);
    });

    const wrapper = mount(RecordsPanel);
    await flushPromises();
    await flushPromises();

    await wrapper.findAll('.rec')[1].trigger('click');
    await flushPromises();

    expect(mocks.get).toHaveBeenCalledWith('/api/record/222');
    expect(wrapper.findAll('.rec')[1].classes()).toContain('sel');
    const { mode, meta } = useViewMode();
    expect(mode.value).toBe('record');
    expect(meta.value.detail).toContain('222');
    expect(meta.value.badge).toBe('未达标');
    wrapper.unmount();
  });

  it('切到画不出线的记录时先清掉上一条轨迹', async () => {
    mocks.get.mockImplementation((url: string) => {
      if (url.startsWith('/api/records')) return Promise.resolve({ records: [rowA, rowB] });
      if (url === '/api/record/222') {
        return Promise.resolve({ ...detailA, rrid: 222, coords: [[30.1, 104.2]] });
      }
      return routeDetail(url);
    });

    const wrapper = mount(RecordsPanel);
    await flushPromises();
    await flushPromises();
    await wrapper.findAll('.rec')[1].trigger('click');
    await flushPromises();

    const track = window.drawRecordTrack as unknown as ReturnType<typeof vi.fn>;
    const calls = track.mock.calls;
    expect(calls[calls.length - 1][0]).toEqual([]);
    expect(wrapper.text()).toContain('连不成线');
    wrapper.unmount();
  });

  it('剪贴板不可用时选中 rrid 文本作为退路', async () => {
    mocks.get.mockImplementation((url: string) =>
      url.startsWith('/api/records')
        ? Promise.resolve({ records: [rowA, rowB] })
        : routeDetail(url),
    );
    Object.defineProperty(navigator, 'clipboard', {
      configurable: true,
      value: { writeText: vi.fn().mockRejectedValue(new Error('denied')) },
    });
    const selectSpy = vi.spyOn(Range.prototype, 'selectNodeContents');

    const wrapper = mount(RecordsPanel);
    await flushPromises();
    await flushPromises();
    await wrapper.find('.rid').trigger('click');
    await flushPromises();
    await flushPromises();

    expect(selectSpy).toHaveBeenCalled();
    const node = selectSpy.mock.calls[0][0] as HTMLElement;
    expect(node.textContent).toContain('111');
    selectSpy.mockRestore();
    wrapper.unmount();
    delete (navigator as unknown as Record<string, unknown>).clipboard;
  });
});

/* 定时任务面板：计划渲染、保存体、一键分散回填。 */
import { flushPromises, mount } from '@vue/test-utils';
import { beforeEach, describe, expect, it, vi } from 'vitest';

const mocks = vi.hoisted(() => ({
  get: vi.fn(),
  post: vi.fn(),
  warning: vi.fn(),
}));

vi.mock('../../../src/web/frontend/composables/useConsole', () => ({
  api: { get: mocks.get, post: mocks.post, del: vi.fn() },
}));
vi.mock('naive-ui', () => ({
  useDialog: () => ({ warning: mocks.warning }),
}));

import SchedulePanel from '../../../src/web/frontend/components/SchedulePanel.vue';

const plan = {
  uid: 'u1',
  enabled: true,
  slot: '07:20',
  daysOfWeek: '1-7',
  startDate: '',
  endDate: '',
  targetKm: 0,
  minKm: 1,
  minMin: 20,
  distanceLo: 3.6,
  distanceHi: 4.4,
  durationLo: 20,
  durationHi: 34,
  mode: 'stadium_spatial',
  lane: 1,
  runMode: 1,
  sportType: 1,
  paceMin: 4,
  paceMax: 9,
  account: { id: 'u1', name: '张三', username: '13800000000', loggedIn: true },
  today: {
    status: 'done',
    atMs: 1,
    reason: '',
    summary: '4.12 km / 24:00',
    attempts: 0,
    nextRetryMs: 0,
  },
};

const view = {
  today: '2026-12-14',
  gapMin: 5,
  dryRun: false,
  graceMin: 90,
  plans: [plan],
  windows: { u1: { start: '06:30', end: '22:00' } },
  windowsDay: '2026-12-14',
  loadError: null,
  commonWindow: { start: '06:30', end: '22:00' },
  spreadStart: {
    suggested: '06:59',
    lo: '06:59',
    hi: '21:55',
    need: 0,
    have: 871,
    feasible: true,
  },
};

function route(url: string) {
  if (url === '/api/schedules') return Promise.resolve(view);
  if (url === '/api/accounts') return Promise.resolve({ count: 1, ready: 1, accounts: [] });
  return Promise.reject(new Error(`unexpected GET ${url}`));
}

describe('SchedulePanel', () => {
  beforeEach(() => {
    mocks.get.mockReset();
    mocks.post.mockReset();
    mocks.get.mockImplementation(route);
  });

  it('渲染计划、学校窗口与今日状态', async () => {
    const wrapper = mount(SchedulePanel);
    await flushPromises();

    const text = wrapper.text();
    expect(text).toContain('张三');
    expect(text).toContain('06:30–22:00');
    expect(text).toContain('已完成');
    expect(text).toContain('4.12 km / 24:00');
    // 页脚按当前槽位算出首末时刻与共同窗口。
    expect(text).toContain('首条 07:20 · 末条 07:20 · 窗口 06:30–22:00 · 间隔 5 分钟');
    wrapper.unmount();
  });

  it('学期目标达成后显示已达标', async () => {
    mocks.get.mockImplementation((url: string) => {
      if (url !== '/api/schedules') return route(url);
      return Promise.resolve({
        ...view,
        plans: [
          {
            ...plan,
            today: {
              ...plan.today,
              status: 'skipped',
              summary: '',
              reason: '学期目标已达成（60.00 km）',
            },
          },
        ],
      });
    });
    const wrapper = mount(SchedulePanel);
    await flushPromises();
    expect(wrapper.text()).toContain('已达标');
    wrapper.unmount();
  });

  it('保存时按 camelCase 整体提交计划', async () => {
    mocks.post.mockResolvedValue({ ok: true });
    const wrapper = mount(SchedulePanel);
    await flushPromises();

    await wrapper
      .findAll('button')
      .find((b) => b.text() === '保存')
      ?.trigger('click');
    await flushPromises();

    expect(mocks.post).toHaveBeenCalledWith('/api/schedules', {
      gapMin: 5,
      graceMin: 90,
      dryRun: false,
      plans: [
        {
          uid: 'u1',
          enabled: true,
          slot: '07:20',
          daysOfWeek: '1-7',
          startDate: '',
          endDate: '',
          targetKm: 0,
          minKm: 1,
          minMin: 20,
          distanceLo: 3.6,
          distanceHi: 4.4,
          durationLo: 20,
          durationHi: 34,
          mode: 'stadium_spatial',
          lane: 1,
          runMode: 1,
          sportType: 1,
          paceMin: 4,
          paceMax: 9,
        },
      ],
    });
    wrapper.unmount();
  });

  it('一键分散只回填槽位，不自动落盘', async () => {
    mocks.post.mockResolvedValue({
      gapMin: 5,
      commonWindow: { start: '06:30', end: '22:00' },
      placed: [{ uid: 'u1', slot: '07:05', slotMin: 425 }],
      dropped: [],
      capacity: 120,
      startMin: 419,
      start: '06:59',
    });
    const wrapper = mount(SchedulePanel);
    await flushPromises();

    await wrapper
      .findAll('button')
      .find((b) => b.text() === '一键分散')
      ?.trigger('click');
    await flushPromises();
    await wrapper
      .findAll('button')
      .find((b) => b.text() === '回填槽位')
      ?.trigger('click');
    await flushPromises();

    const slot = wrapper.find('.schedule-row-fields input[type="time"]');
    expect((slot.element as HTMLInputElement).value).toBe('07:05');
    expect(mocks.post).toHaveBeenCalledTimes(1);
    expect(mocks.post).toHaveBeenCalledWith('/api/schedules/spread', {
      gapMin: 5,
      start: '06:59',
    });
    wrapper.unmount();
  });

  it('首次加载未完成时禁用保存，避免空列表覆盖后端', async () => {
    mocks.get.mockImplementation(() => new Promise(() => {}));
    const wrapper = mount(SchedulePanel);

    const save = wrapper
      .findAll('button')
      .find((b) => b.text() === '保存');
    expect(save?.attributes('disabled')).toBeDefined();
    await save?.trigger('click');
    expect(mocks.post).not.toHaveBeenCalled();
    wrapper.unmount();
  });
});

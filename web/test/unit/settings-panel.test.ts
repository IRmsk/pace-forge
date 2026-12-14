/* 设置面板的行为测试：接口用 mock 替掉，断言的是组件把什么发给后端、
 * 渲染出什么，以及切号后迟到的学期响应会不会被丢弃。 */
import { flushPromises, mount } from '@vue/test-utils';
import { beforeEach, describe, expect, it, vi } from 'vitest';

const mocks = vi.hoisted(() => ({
  get: vi.fn(),
  post: vi.fn(),
}));

vi.mock('../../../src/web/frontend/composables/useConsole', () => ({
  api: { get: mocks.get, post: mocks.post },
}));

import SettingsPanel from '../../../src/web/frontend/components/SettingsPanel.vue';

const deviceState = {
  model: '2211133C',
  cpuModel: 'Qualcomm Snapdragon 8 Gen 2',
  abiFallback: false,
  catalogHit: { name: 'Xiaomi 13', brand: 'Xiaomi', codename: 'fuxi' },
  brands: [
    { name: 'Xiaomi', count: 120 },
    { name: 'HUAWEI', count: 80 },
  ],
  platforms: [{ name: '骁龙 8 Gen 2', code: 'sm8550', soc: 'Qualcomm Snapdragon 8 Gen 2' }],
  results: [{ model: '2211133C', name: 'Xiaomi 13', brand: 'Xiaomi' }],
};

function routeDeviceGet(url: string, params?: Record<string, string>) {
  if (url === '/api/egress-ip') {
    return Promise.resolve({ ok: true, ip: '1.2.3.4', source: 'test', proxy: null });
  }
  if (url === '/api/gates') {
    return Promise.resolve({ ignoreDailyLimit: false, ignoreCheatFlag: false, fromConfig: {} });
  }
  return Promise.resolve({ ...deviceState, ...(params || {}) });
}

describe('SettingsPanel', () => {
  beforeEach(() => {
    mocks.get.mockReset();
    mocks.post.mockReset();
    mocks.get.mockImplementation(routeDeviceGet);
  });

  it('初始化：机型来源按目录命中拼出品牌与名称，出口单独探测', async () => {
    const wrapper = mount(SettingsPanel);
    await flushPromises();

    expect(wrapper.text()).toContain('2211133C · Xiaomi Xiaomi 13');
    expect(wrapper.text()).toContain('1.2.3.4（test）');
    const brandOptions = wrapper.find('select[aria-label="品牌"]').findAll('option');
    expect(brandOptions.map((o) => o.text())).toContain('Xiaomi（120）');
    wrapper.unmount();
  });

  it('应用机型：提交当前机型与平台，空平台不带字段', async () => {
    mocks.post.mockResolvedValue({ ...deviceState, note: '已生效' });
    const wrapper = mount(SettingsPanel);
    await flushPromises();

    await wrapper.find('select[aria-label="机型"]').setValue('2211133C');
    await wrapper
      .findAll('button')
      .find((b) => b.text() === '应用')
      ?.trigger('click');
    await flushPromises();

    expect(mocks.post).toHaveBeenCalledWith('/api/device', {
      model: '2211133C',
      platform: undefined,
    });
    expect(wrapper.text()).toContain('已生效');
    wrapper.unmount();
  });

  it('保存出口：输入代理原样提交，留空提交 null', async () => {
    mocks.post.mockResolvedValue({ note: '已保存', rebuilt: 2 });
    const wrapper = mount(SettingsPanel);
    await flushPromises();

    const input = wrapper.find('input[aria-label="代理地址"]');
    await input.setValue(' http://127.0.0.1:8080 ');
    await wrapper
      .findAll('button')
      .find((b) => b.text() === '保存')
      ?.trigger('click');
    await flushPromises();

    expect(mocks.post).toHaveBeenCalledWith('/api/egress', {
      proxy: 'http://127.0.0.1:8080',
    });
    expect(wrapper.text()).toContain('已保存（重建 2 个会话）');

    await input.setValue('   ');
    await wrapper
      .findAll('button')
      .find((b) => b.text() === '保存')
      ?.trigger('click');
    await flushPromises();
    expect(mocks.post).toHaveBeenLastCalledWith('/api/egress', { proxy: null });
    wrapper.unmount();
  });

  it('硬跑闸门：区分开关状态与账号违规状态', async () => {
    mocks.get.mockImplementation((url: string, params?: Record<string, string>) => {
      if (url === '/api/gates') {
        return Promise.resolve({
          ignoreDailyLimit: true,
          ignoreCheatFlag: false,
          fromConfig: { ignoreDailyLimit: true, ignoreCheatFlag: false },
        });
      }
      return routeDeviceGet(url, params);
    });

    const wrapper = mount(SettingsPanel);
    await flushPromises();

    const daily = wrapper.find('input[aria-label="忽略每日上限"]');
    const cheat = wrapper.find('input[aria-label="忽略违规名单"]');
    expect((daily.element as HTMLInputElement).checked).toBe(true);
    expect((daily.element as HTMLInputElement).disabled).toBe(true);
    expect(daily.attributes('title')).toBe('config.toml 或环境变量已打开');
    expect((cheat.element as HTMLInputElement).disabled).toBe(false);
    expect(wrapper.text()).toContain('尚未查询，当前账号标记状态未知。');
    expect(wrapper.text()).toContain('不会清除服务端已有标记');
    expect(mocks.get).not.toHaveBeenCalledWith('/api/cheat');
    wrapper.unmount();
  });

  it('硬跑闸门：保存提交两个开关并按返回回显', async () => {
    mocks.post.mockResolvedValue({
      ignoreDailyLimit: true,
      ignoreCheatFlag: true,
      fromConfig: {},
      note: '已保存，下一次提交生效',
    });
    const wrapper = mount(SettingsPanel);
    await flushPromises();

    await wrapper.find('input[aria-label="忽略每日上限"]').setValue(true);
    await wrapper.find('input[aria-label="忽略违规名单"]').setValue(true);
    const gateSection = wrapper.findAll('.settings-section')[2];
    await gateSection.find('button').trigger('click');
    await flushPromises();

    expect(mocks.post).toHaveBeenCalledWith('/api/gates', {
      ignoreDailyLimit: true,
      ignoreCheatFlag: true,
    });
    expect(wrapper.text()).toContain('已保存，下一次提交生效');
    expect(wrapper.text()).toContain('尚未查询');
    expect(mocks.get).not.toHaveBeenCalledWith('/api/cheat');
    wrapper.unmount();
  });

  it('账号违规自查：点击后单独查询，并展示服务端标记详情', async () => {
    const wrapper = mount(SettingsPanel);
    await flushPromises();
    expect(mocks.get).not.toHaveBeenCalledWith('/api/cheat');
    mocks.get.mockResolvedValueOnce({
      status: 'flagged',
      count: 2,
      reason: '轨迹异常',
      appeal: '处理中',
      occurredAt: '2026-12-12 09:30:00',
      rrid: 123,
      checkedAtMs: 1797039000000,
    });
    await wrapper.get('button[aria-label="查询账号标记"]').trigger('click');
    await flushPromises();

    expect(mocks.get).toHaveBeenCalledWith('/api/cheat');
    expect(wrapper.text()).toContain('本次自查发现服务端标记');
    expect(wrapper.text()).toContain('违规次数2');
    expect(wrapper.text()).toContain('轨迹异常');
    expect(wrapper.text()).toContain('关联记录123');
    expect(wrapper.text()).toContain('自查结果也无法判定账号是否封禁或成绩是否有效');
    expect(mocks.post).not.toHaveBeenCalled();
    wrapper.unmount();
  });

  it('账号违规自查：明确区分无记录与结果未知', async () => {
    const wrapper = mount(SettingsPanel);
    await flushPromises();
    const query = wrapper.get('button[aria-label="查询账号标记"]');
    mocks.get.mockResolvedValueOnce({ status: 'unknown' });
    await query.trigger('click');
    await flushPromises();
    expect(wrapper.text()).toContain('查询结果未知，无法确认账号状态');
    expect(wrapper.text()).not.toContain('本次自查未发现违规记录');

    mocks.get.mockResolvedValueOnce({ status: 'no_record' });
    await query.trigger('click');
    await flushPromises();
    expect(wrapper.text()).toContain('本次自查未发现违规记录');

    wrapper.unmount();
  });

  it('账号违规自查：过期或请求失败时不能显示无记录', async () => {
    const wrapper = mount(SettingsPanel);
    await flushPromises();
    const query = wrapper.get('button[aria-label="查询账号标记"]');
    mocks.get.mockResolvedValueOnce({ status: 'stale' });
    await query.trigger('click');
    await flushPromises();
    expect(wrapper.text()).toContain('查询结果已过期，请重新查询');

    mocks.get.mockRejectedValueOnce(new Error('请先登录'));
    await query.trigger('click');
    await flushPromises();
    expect(wrapper.text()).toContain('查询失败，无法确认账号状态');
    expect(wrapper.text()).toContain('请先登录');
    expect(wrapper.text()).not.toContain('本次自查未发现违规记录');
    wrapper.unmount();
  });

  it('账号违规自查：旧账号迟到的响应不能覆盖或清空新账号结果', async () => {
    const wrapper = mount(SettingsPanel);
    await flushPromises();
    const query = wrapper.get('button[aria-label="查询账号标记"]');
    let finishOld!: (value: unknown) => void;
    mocks.get.mockReturnValueOnce(
      new Promise((resolve) => {
        finishOld = resolve;
      }),
    );
    await query.trigger('click');
    expect(query.attributes('disabled')).toBeDefined();
    expect(wrapper.text()).not.toContain('尚未查询');

    document.dispatchEvent(new CustomEvent('pace:session-reset'));
    await flushPromises();
    mocks.get.mockResolvedValueOnce({ status: 'no_record' });
    await query.trigger('click');
    await flushPromises();
    expect(wrapper.text()).toContain('本次自查未发现违规记录');

    finishOld({ status: 'flagged', reason: '旧账号标记' });
    await flushPromises();
    expect(wrapper.text()).not.toContain('旧账号标记');
    expect(wrapper.text()).toContain('本次自查未发现违规记录');
    document.dispatchEvent(new CustomEvent('pace:session-reset'));
    await flushPromises();
    expect(wrapper.text()).toContain('尚未查询');
    wrapper.unmount();
  });

  it('查学期：保存渲染 data 并把 done/target 交给状态条', async () => {
    const status: unknown[] = [];
    const listener = (e: Event) => status.push((e as CustomEvent).detail);
    document.addEventListener('pace:semester-status', listener);

    mocks.get.mockImplementation((url: string, params?: Record<string, string>) => {
      if (url === '/api/semester') {
        return Promise.resolve({
          summary: {
            sname: '2026 秋季',
            semesterValidDis: 500000,
            semesterDis: 600000,
            semesterCount: 20,
            semesterValidCount: 18,
            validRatio: 0.9,
          },
          goal: { targetDis: 1000000, targetCount: 40, daysLeft: 12, goalMethod: 1 },
        });
      }
      return routeDeviceGet(url, params);
    });

    const wrapper = mount(SettingsPanel);
    await flushPromises();
    document.dispatchEvent(new CustomEvent('pace:semester-query'));
    await flushPromises();

    expect(mocks.get).toHaveBeenCalledWith('/api/semester');
    expect(wrapper.text()).toContain('2026 秋季');
    expect(wrapper.text()).toContain('500.00 km');
    expect(wrapper.text()).toContain('1000.0 km / 40 次');
    expect(wrapper.text()).toContain('12 天');
    expect(status).toEqual([{ done: 500000, target: 1000000 }]);

    document.removeEventListener('pace:semester-status', listener);
    wrapper.unmount();
  });

  it('切号后迟到的学期响应不渲染、也不写状态条', async () => {
    let resolveSemester: ((value: unknown) => void) | undefined;
    mocks.get.mockImplementation((url: string, params?: Record<string, string>) => {
      if (url === '/api/semester') {
        return new Promise((resolve) => {
          resolveSemester = resolve;
        });
      }
      return routeDeviceGet(url, params);
    });

    const status: unknown[] = [];
    const listener = (e: Event) => status.push((e as CustomEvent).detail);
    document.addEventListener('pace:semester-status', listener);

    const wrapper = mount(SettingsPanel);
    await flushPromises();
    document.dispatchEvent(new CustomEvent('pace:semester-query'));
    await flushPromises();
    // 查询在途时切号：代次递增，响应回来必须丢弃。
    document.dispatchEvent(new CustomEvent('pace:session-reset'));
    resolveSemester?.({ summary: { semesterValidDis: 500000 }, goal: { targetDis: 1000000 } });
    await flushPromises();

    expect(status).toEqual([]);
    expect(wrapper.text()).not.toContain('500.00 km');
    expect(wrapper.text()).toContain('点顶部「查学期」加载');

    document.removeEventListener('pace:semester-status', listener);
    wrapper.unmount();
  });
});

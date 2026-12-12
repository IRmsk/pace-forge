/* 配速曲线的读数测试：点数、偏快/偏慢计数、最慢值必须与旧 canvas 版一致。
 * ECharts 本体在 jsdom 里无法渲染 canvas，这里用 stub 替掉，只断言标题统计
 * 与模式切换。 */
import { mount } from '@vue/test-utils';
import { describe, expect, it, vi } from 'vitest';

vi.mock('vue-echarts', () => ({
  default: { name: 'VChart', props: ['option'], template: '<div class="vchart-stub" />' },
}));

import PaceChart from '../../../src/web/frontend/components/PaceChart.vue';
import type { PaceItem } from '../../../src/web/frontend/lib/track';

const items: PaceItem[] = [
  { totalTime: 0, speed: 0 }, // 起步窗口的 0 不算配速
  { totalTime: 10, speed: 5 },
  { totalTime: 20, speed: 5 },
  { totalTime: 30, speed: 3 }, // 偏快
  { totalTime: 40, speed: 12 }, // 偏慢
  { totalTime: 50, speed: 25 }, // 偏慢，最慢
  { totalTime: 60, speed: 6 },
];

describe('PaceChart', () => {
  it('统计口径与旧版一致：有效 6 点、偏快 1、偏慢 2、最慢 25', () => {
    const wrapper = mount(PaceChart, { props: { items } });
    const summary = wrapper.find('.pace-summary').text();

    expect(summary).toContain('区间内 3/6');
    expect(summary).toContain('偏快 1');
    expect(summary).toContain('偏慢 2（最慢 25\'）');
    wrapper.unmount();
  });

  it('全览/细节切换只改按钮文字，统计不随模式变化', async () => {
    const wrapper = mount(PaceChart, { props: { items } });
    const button = wrapper.find('.pace-mode');

    expect(button.text()).toBe('看全览');
    await button.trigger('click');
    expect(button.text()).toBe('看细节');
    expect(wrapper.find('.pace-summary').text()).toContain('区间内 3/6');

    await button.trigger('click');
    expect(button.text()).toBe('看全览');
    wrapper.unmount();
  });
});

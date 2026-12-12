/* 视角状态：中栏同一时刻只承载一个对象，两种对象各自记住归属信息。 */
import { describe, expect, it, vi } from 'vitest';

describe('useViewMode', () => {
  it('初始态是预演，归属栏显示尚未生成', async () => {
    vi.resetModules();
    const { useViewMode } = await import('../../../src/web/frontend/composables/useViewMode');
    const { mode, meta, hasRecord } = useViewMode();

    expect(mode.value).toBe('preview');
    expect(meta.value).toEqual({ detail: '尚未生成', badge: '' });
    expect(hasRecord.value).toBe(false);
  });

  it('setView 记住两种对象，切换时不丢另一份', async () => {
    vi.resetModules();
    const { useViewMode } = await import('../../../src/web/frontend/composables/useViewMode');
    const { mode, meta, hasRecord, setView, switchTo } = useViewMode();

    setView('preview', { detail: '2 km / 12.0 分', badge: '未提交' });
    setView('record', {
      detail: '2026-12-12 06:56 · rrid 1390867875',
      badge: '有效',
    });

    expect(mode.value).toBe('record');
    expect(meta.value.detail).toContain('rrid');
    expect(hasRecord.value).toBe(true);

    switchTo('preview');
    expect(mode.value).toBe('preview');
    expect(meta.value).toEqual({ detail: '2 km / 12.0 分', badge: '未提交' });

    switchTo('record');
    expect(meta.value.detail).toContain('rrid 1390867875');
  });

  it('没选过记录时不允许切到记录视角', async () => {
    vi.resetModules();
    const { useViewMode } = await import('../../../src/web/frontend/composables/useViewMode');
    const { mode, switchTo } = useViewMode();

    switchTo('record');
    expect(mode.value).toBe('preview');
  });

  it('switchView=false 只更新缓存，不动用户正在看的视角', async () => {
    vi.resetModules();
    const { useViewMode } = await import('../../../src/web/frontend/composables/useViewMode');
    const { mode, meta, setView, switchTo } = useViewMode();

    setView('record', { detail: 'rrid 1', badge: '有效' });
    setView('preview', { detail: '2 km / 12.0 分', badge: '已提交' }, false);

    expect(mode.value).toBe('record');
    expect(meta.value.detail).toContain('rrid 1');

    switchTo('preview');
    expect(meta.value).toEqual({ detail: '2 km / 12.0 分', badge: '已提交' });
  });

  it('resetView 清掉记录并回到预演', async () => {
    vi.resetModules();
    const { useViewMode } = await import('../../../src/web/frontend/composables/useViewMode');
    const { mode, meta, hasRecord, setView, resetView } = useViewMode();

    setView('record', { detail: 'rrid 1', badge: '有效' });
    resetView();

    expect(mode.value).toBe('preview');
    expect(meta.value).toEqual({ detail: '尚未生成', badge: '' });
    expect(hasRecord.value).toBe(false);
  });
});

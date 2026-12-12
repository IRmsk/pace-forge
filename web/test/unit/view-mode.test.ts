/* 视角状态：中栏同一时刻只承载一个对象，归属栏与视角一起切换。 */
import { describe, expect, it, vi } from 'vitest';

describe('useViewMode', () => {
  it('初始态是预演，归属栏显示尚未生成', async () => {
    vi.resetModules();
    const { useViewMode } = await import('../../../src/web/frontend/composables/useViewMode');
    const { mode, meta } = useViewMode();

    expect(mode.value).toBe('preview');
    expect(meta.value).toEqual({ kind: '预演', detail: '尚未生成', badge: '' });
  });

  it('setView 同时写入视角与归属信息', async () => {
    vi.resetModules();
    const { useViewMode } = await import('../../../src/web/frontend/composables/useViewMode');
    const { mode, meta, setView } = useViewMode();

    setView('record', {
      kind: '历史记录',
      detail: '2026-12-12 06:56 · rrid 1390867875',
      badge: '有效',
    });

    expect(mode.value).toBe('record');
    expect(meta.value).toEqual({
      kind: '历史记录',
      detail: '2026-12-12 06:56 · rrid 1390867875',
      badge: '有效',
    });
  });
});

import { expect, it, vi } from 'vitest';
import { drawPlan } from '@/lib/planRetry';

it('silently retries failed, blocked, warning and fallback previews, allowing informational notes', async () => {
  const good = { blocked: false, issues: ['· 提示'] };
  const generate = vi
    .fn()
    .mockRejectedValueOnce(new Error('network'))
    .mockResolvedValueOnce({ ok: false })
    .mockResolvedValueOnce({ blocked: true })
    .mockResolvedValueOnce({ blocked: false, issues: ['! 警告'] })
    .mockResolvedValueOnce({ blocked: false, stadiumFallback: true })
    .mockResolvedValue(good);
  expect(await drawPlan(generate, new AbortController().signal, { delayMs: 0 })).toEqual(good);
  expect(generate).toHaveBeenCalledTimes(6);
});

it.each([true, false])(
  'accepts success on the last attempt and caps attempts at 100 (%s)',
  async (success) => {
    let calls = 0;
    const result = await drawPlan(
      async () => ({ blocked: false, warnCount: ++calls === 100 && success ? 0 : 1 }),
      new AbortController().signal,
      { delayMs: 0 },
    );
    expect(calls).toBe(100);
    if (success) expect(result.warnCount).toBe(0);
    else expect(result.error).toContain('100 轮');
  },
);

it('stops when leaving the page', async () => {
  const controller = new AbortController();
  const generate = vi.fn(async () => {
    controller.abort();
    return { blocked: true };
  });
  await expect(drawPlan(generate, controller.signal, { delayMs: 0 })).rejects.toMatchObject({
    name: 'AbortError',
  });
  expect(generate).toHaveBeenCalledTimes(1);
});

it('stops while waiting between rounds', async () => {
  const controller = new AbortController();
  const generate = vi.fn(async () => ({ blocked: true }));
  const pending = drawPlan(generate, controller.signal, { delayMs: 1000 });
  await new Promise((resolve) => setTimeout(resolve, 10));
  expect(generate).toHaveBeenCalledTimes(1);
  controller.abort();
  await expect(pending).rejects.toMatchObject({ name: 'AbortError' });
});

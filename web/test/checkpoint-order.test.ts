import { describe, expect, it } from 'vitest';
import type { CheckpointItem } from '@/api/types';
import { checkpointOrderInfo } from '@/lib/checkpointOrder';

function cps(n: number): CheckpointItem[] {
  return Array.from({ length: n }, (_, i) => ({ index: i + 1, lat: 30 + i * 0.001, lng: 120 }));
}

describe('checkpointOrderInfo', () => {
  it('returns null when there is no point order to read (before planning)', () => {
    expect(checkpointOrderInfo(cps(3), undefined)).toBeNull();
    expect(checkpointOrderInfo(cps(3), [])).toBeNull();
    expect(checkpointOrderInfo([], [{ index: 1, first: 0 }])).toBeNull();
  });

  it('reads the first-pass sequence from pointOrder', () => {
    const info = checkpointOrderInfo(cps(3), [
      { index: 1, first: 10 },
      { index: 2, first: 20 },
      { index: 3, first: 30 },
    ]);
    expect(info).toEqual({ sequence: [1, 2, 3], outOfOrder: [], missed: [] });
  });

  it('sorts by first-pass index rather than trusting pointOrder order', () => {
    const info = checkpointOrderInfo(cps(3), [
      { index: 3, first: 30 },
      { index: 1, first: 10 },
      { index: 2, first: 20 },
    ]);
    expect(info?.sequence).toEqual([1, 2, 3]);
    expect(info?.outOfOrder).toEqual([]);
  });

  it('flags the inverted pair the same way the [point-order] log does', () => {
    // #3 先于 #2 被经过：只标这两个点，不是整条链。
    const info = checkpointOrderInfo(cps(4), [
      { index: 1, first: 5 },
      { index: 3, first: 12 },
      { index: 2, first: 20 },
      { index: 4, first: 30 },
    ]);
    expect(info?.sequence).toEqual([1, 3, 2, 4]);
    expect(info?.outOfOrder).toEqual([2, 3]);
    expect(info?.missed).toEqual([]);
  });

  it('reports checkpoints the track never passed', () => {
    const info = checkpointOrderInfo(cps(4), [
      { index: 1, first: 5 },
      { index: 3, first: 12 },
    ]);
    expect(info?.sequence).toEqual([1, 3]);
    expect(info?.outOfOrder).toEqual([]);
    expect(info?.missed).toEqual([2, 4]);
  });

  it('falls back to the array position when index is missing', () => {
    const plain: CheckpointItem[] = [
      { lat: 30, lng: 120 },
      { lat: 30.001, lng: 120 },
    ];
    const info = checkpointOrderInfo(plain, [
      { index: 2, first: 10 },
      { index: 1, first: 20 },
    ]);
    expect(info?.sequence).toEqual([2, 1]);
    expect(info?.outOfOrder).toEqual([1, 2]);
    expect(info?.missed).toEqual([]);
  });
});

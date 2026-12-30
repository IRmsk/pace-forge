import type { CheckpointItem, PointOrderEntry } from '@/api/types';

export interface CheckpointOrderInfo {
  /** 1-based 序号，按轨迹「首次经过」的先后排列（只含被轨迹经过的点位）。 */
  sequence: number[];
  /** 相邻两次「首次经过」里序号倒退的那一对（1-based），与 `[point-order]` 日志同口径。 */
  outOfOrder: number[];
  /** 轨迹根本没经过的点位序号（1-based）。 */
  missed: number[];
}

/**
 * 由后端 `pointOrder`（与 `[point-dist]` / `[point-order]` 日志同源）算出
 * 打卡点的实际经过次序，供地图标注「错序」与摘要行使用（issue #193）。
 *
 * 序号直接取 `pointOrder.index`（后端已是 1-based，和地图徽标 / 日志 `#N` 同一套）。
 * 没有任何经过记录（没规划过、离线预演、只查了点位）时返回 `null`。
 */
export function checkpointOrderInfo(
  checkpoints: CheckpointItem[],
  pointOrder: PointOrderEntry[] | null | undefined,
): CheckpointOrderInfo | null {
  if (checkpoints.length === 0 || !pointOrder || pointOrder.length === 0) return null;
  const sorted = [...pointOrder].sort((a, b) => a.first - b.first || a.index - b.index);
  const sequence = sorted.map((p) => p.index);
  const seen = new Set(sequence);
  const missed = checkpoints.map((cp, idx) => cp.index ?? idx + 1).filter((n) => !seen.has(n));
  // 与后端 `warn_point_order` 同一个判定：按首次经过排完后，相邻两项后一个
  // 序号更小 ⇒ 这一对「先于」了。只标涉及的那两个点，不把整条链都染红。
  const bad = new Set<number>();
  for (let i = 1; i < sequence.length; i += 1) {
    if (sequence[i] < sequence[i - 1]) {
      bad.add(sequence[i - 1]);
      bad.add(sequence[i]);
    }
  }
  return {
    sequence,
    outOfOrder: [...bad].sort((a, b) => a - b),
    missed,
  };
}

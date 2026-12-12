/* 记录列表与详情共用的格式化。单位口径与服务端字段名见各函数注释。 */

export const num = (v: unknown): number => {
  const n = Number(v);
  return Number.isFinite(n) ? n : 0;
};

export const int = (v: unknown): number => Math.round(num(v));

/// 里程读数：统一成公里。服务端给米（totalDis=2000），个别接口给公里（2.5），
/// 单看数字分不清；200 做阈值——跑步记录不可能小于 0.2 km，小于它的一定是公里口径。
export function km(obj: Record<string, unknown> | null | undefined, ...keys: string[]) {
  if (obj && obj.distanceKm != null && keys[0] === 'totalDistance') return num(obj.distanceKm);
  for (const k of keys) {
    const v = num(obj?.[k]);
    if (v > 0) return v < 200 ? v : v / 1000;
  }
  return 0;
}

export function fmtDate(ms: unknown): string {
  const n = num(ms);
  if (!n) return '—';
  const d = new Date(n < 1e12 ? n * 1000 : n);
  const p = (x: number) => String(x).padStart(2, '0');
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())} ${p(d.getHours())}:${p(d.getMinutes())}`;
}

export function fmtDur(sec: unknown): string {
  const s = int(sec);
  if (!s) return '—';
  const m = Math.floor(s / 60);
  return `${m}′${String(s % 60).padStart(2, '0')}″`;
}

export function pace(distKm: number, sec: number): string {
  if (!distKm || !sec) return '—';
  const p = sec / distKm;
  const m = Math.floor(p / 60);
  const s = Math.round(p % 60);
  return `${m}′${String(s).padStart(2, '0')}″/km`;
}

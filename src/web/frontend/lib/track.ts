/* 轨迹坐标解析与 OBS 明细拉取。
 *
 * 服务端字段名不稳定（gLat/gLng、gcjLat/gcjLng、lat/lng 混用），解析一律走
 * coordOf：成对取、GCJ-02 优先、-1/0 哨兵剔除。OBS 的 objectKey 规则也按
 * 候选列表逐个试，命中就停。
 */
import { api } from '../composables/useConsole';
import { num } from './format';

export type CoordPair = [number, number];

/// OBS 里的逐点明细：配速曲线只认 speed（分/公里）与 totalTime（秒）。
export interface PaceItem {
  totalTime?: number;
  speed?: number;
  [key: string]: unknown;
}

export interface ObsTrack {
  pts: CoordPair[];
  items: PaceItem[];
}

/// 占位坐标的哨兵值：真机 lat/lng 固定填 -1，服务端另有一批填 0。
export function isPlaceholderCoord(v: number): boolean {
  return v === 0 || v === -1;
}

export function valid(lat: number, lng: number): boolean {
  return (
    Number.isFinite(lat) &&
    Number.isFinite(lng) &&
    Math.abs(lat) <= 90 &&
    Math.abs(lng) <= 180 &&
    !isPlaceholderCoord(lat) &&
    !isPlaceholderCoord(lng)
  );
}

/// 取一个坐标字段的数值。空值给 NaN（不是 0，0 在这里是哨兵），字符串也认。
function coordNum(v: unknown): number {
  if (v === null || v === undefined || v === '') return NaN;
  return Number(v);
}

/// 从点位对象里成对取 [lat, lng]：gLat/gLng → gcjLat/gcjLng → glat/glng →
/// lat/lng → lat/lon → latitude/longitude。跨套拼点会差几百米，所以必须成对。
export function coordOf(p: Record<string, unknown>): CoordPair | null {
  const pairs: Array<[unknown, unknown]> = [
    [p.gLat, p.gLng],
    [p.gcjLat, p.gcjLng],
    [p.glat, p.glng],
    [p.glat, p.glon],
    [p.lat, p.lng],
    [p.lat, p.lon],
    [p.latitude, p.longitude],
    [p.latitude, p.lon],
  ];
  for (const [a, b] of pairs) {
    const lat = coordNum(a);
    const lng = coordNum(b);
    if (valid(lat, lng)) return [lat, lng];
  }
  return null;
}

/// "lng,lat,lng,lat,..." 这类字符串。国内 lat 在 18~54、lng 在 73~136。
export function parseCoordString(s: string): CoordPair[] {
  if (s.length < 20 || !/[\d.]/.test(s)) return [];
  const nums = s
    .split(/[;,\s]+/)
    .map(Number)
    .filter((n) => Number.isFinite(n));
  if (nums.length < 4) return [];
  const out: CoordPair[] = [];
  for (let i = 0; i + 1 < nums.length; i += 2) {
    const a = nums[i];
    const b = nums[i + 1];
    if (valid(b, a) && Math.abs(b) < 60) out.push([b, a]);
    else if (valid(a, b) && Math.abs(a) < 60) out.push([a, b]);
  }
  return out;
}

export function parseCoordArray(arr: unknown[]): CoordPair[] {
  if (!arr.length) return [];
  const first = arr[0];
  if (Array.isArray(first) && first.length >= 2) {
    const out: CoordPair[] = [];
    for (const p of arr) {
      const pair = p as unknown[];
      const a = Number(pair[0]);
      const b = Number(pair[1]);
      if (valid(b, a) && Math.abs(b) < 60) out.push([b, a]);
      else if (valid(a, b) && Math.abs(a) < 60) out.push([a, b]);
    }
    return out;
  }
  if (first && typeof first === 'object') {
    const out: CoordPair[] = [];
    for (const p of arr) {
      const ll = coordOf(p as Record<string, unknown>);
      if (ll) out.push(ll);
    }
    return out;
  }
  return [];
}

/// 递归扫详情 JSON，取**有效点数最多**的那一个轨迹。解析器只吐通过 valid()
/// 的点，所以「数组很长但全是 -1」不会赢过一段短的真轨迹。
export function findTrack(obj: unknown): CoordPair[] {
  let best: CoordPair[] = [];
  const visit = (v: unknown, depth: number) => {
    if (depth > 6 || v == null) return;
    if (typeof v === 'string') {
      const pts = parseCoordString(v);
      if (pts.length > best.length) best = pts;
      return;
    }
    if (Array.isArray(v)) {
      const pts = parseCoordArray(v);
      if (pts.length > best.length) best = pts;
      v.forEach((x) => {
        visit(x, depth + 1);
      });
      return;
    }
    if (typeof v === 'object') {
      Object.values(v as Record<string, unknown>).forEach((x) => {
        visit(x, depth + 1);
      });
    }
  };
  visit(obj, 0);
  return best;
}

async function ungzipB64(b64: string): Promise<string> {
  const bin = Uint8Array.from(atob(b64), (c) => c.charCodeAt(0));
  const out = new Blob([bin]).stream().pipeThrough(new DecompressionStream('gzip'));
  return await new Response(out).text();
}

/// 毫秒戳按给定时区偏移格成 YYYYMMDDHH，用来拼 objectKey。
function stampHour(ms: number, offSec: number): string {
  const d = new Date(ms + offSec * 1000);
  const p = (n: number) => String(n).padStart(2, '0');
  return d.getUTCFullYear() + p(d.getUTCMonth() + 1) + p(d.getUTCDate()) + p(d.getUTCHours());
}

/// 从 OBS 拉轨迹：候选 key 按可能性从高到低逐个试。
/// 上传侧用 `run_data/{YYYYMMDDHH}/{uuid}.json`，真机那套用 rrid 当文件名，
/// 两套都可能在，逐个试比继续猜便宜（每个对象才几 KB）。
export async function fetchObsTrack(
  rrid: number,
  detail: Record<string, unknown>,
): Promise<ObsTrack | null> {
  const uuid = String(detail.uuid ?? detail.runUuid ?? detail.run_uuid ?? detail.fileId ?? '');
  const st = num(detail.startTime) || num(detail.start_time);

  const cands: string[] = [];
  cands.push(`run_data/${Math.floor(rrid / 1000000)}/${rrid}.json`);
  if (uuid && st) cands.push(`run_data/${stampHour(st, 8 * 3600)}/${uuid}.json`);
  if (uuid && st) cands.push(`run_data/${stampHour(st, 0)}/${uuid}.json`);
  cands.push(`run_data/${Math.floor(rrid / 10000)}/${rrid}.json`);
  if (uuid && st) {
    cands.push(
      `runData/${String(detail.uid ?? '')}/${String(detail.sportType ?? 1)}/${Math.floor(st / 1000)}_${uuid}.txt`,
    );
  }

  for (const key of cands) {
    try {
      const obj = await api.post<{ run_data?: string }>('/api/obs/fetch', { key });
      if (!obj?.run_data) continue;
      const wrap = JSON.parse(await ungzipB64(obj.run_data)) as { allLocJson?: unknown };
      const raw = wrap.allLocJson;
      const arr = typeof raw === 'string' ? JSON.parse(raw) : raw;
      if (!Array.isArray(arr) || arr.length < 2) continue;
      const pts = parseCoordArray(arr);
      if (pts.length > 1) return { pts, items: arr as PaceItem[] };
    } catch {
      // 404 就是没这个对象，继续试下一个。
    }
  }
  return null;
}

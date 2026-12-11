/* 配速曲线（canvas）。记录详情已改用 Vue + ECharts（components/PaceChart.vue），
 * 这里暂时只服务预演面板；预演也迁到 Vue 后整份删除。 */
/* ---------- 配速曲线 ----------
 * 对标 App「跑步数据总览」里的配速图，但纵轴不再被极端值撑爆：
 * 只画到合理上限（区间上限的 1.6 倍，至少 20 分/公里），超出的点压到顶端
 * 并标红——既能一眼看出「有没有超出学校区间」，又不至于整张图被一个
 * 4000+ 的孤点压成贴顶直线（真机记录最慢也只到 364）。
 *
 * 数据来自 OBS 明细的逐点 `speed`（分/公里）与 `totalTime`（秒）；起步窗口
 * 里 speed 写 0，那是「还没进测速窗口」而不是真配速，直接跳过。
 */
const PACE_FLOOR = 4.0; // 学校要求的配速区间下限（分/公里）
const PACE_CEIL = 10.0; // 上限
const PACE_BODY_MAX = 20.0; // 细节视图主体刻度上限；更高的值进顶端压缩带
// 两种视图：
//   detail —— 0~20 断轴，看清区间分布（默认）
//   full   —— 纵轴跟随最大值，看极端值到底有多深（对齐 App 的观感）
let paceChartMode = 'detail';
// 每张图各自持有数据：记录详情和预演面板可能同时存在，共用一个变量会串。
const paceChartData = new Map();

function paceChartHtml(items, id) {
  if (!Array.isArray(items) || items.length < 3) return '';
  const cid = id || ('paceChart-' + Math.random().toString(36).slice(2, 8));
  paceChartData.set(cid, items);
  return '<div class="pace-chart"><div class="pace-chart-hd">' +
    '<span class="pace-summary">配速（分/公里）</span>' +
    '<button type="button" class="pace-mode" data-pace-toggle="' + cid + '">' +
    (paceChartMode === 'detail' ? '看全览' : '看细节') + '</button>' +
    '</div><canvas id="' + cid + '"></canvas></div>';
}

/* 预览用：plan 只给几何坐标，没有逐点速度。
 * 等时间采样下 dt = 总时长 / 段数，相邻点距离除以它就是这个点的瞬时速度。
 * 这条曲线不含提交阶段叠加的 GPS 冻结仿真，比真实上报更平滑——界面上要写明。 */
function paceFromCoords(coords, durationSec) {
  const n = Array.isArray(coords) ? coords.length : 0;
  if (n < 3 || !(durationSec > 0)) return null;
  const dt = durationSec / (n - 1);
  const items = [];
  for (let i = 0; i < n; i++) {
    let v = 0;
    if (i > 0) {
      const a = coords[i - 1], b = coords[i];
      // 坐标是 [lat, lng]，直接用 draw.js 里那套 haversine。
      // 不用「度数 × 固定米数」的近似：经度每度的实际长度随纬度变化，
      // 固定系数在东北/新疆会把距离算偏一成以上，配速跟着一起偏。
      v = metersBetween(a, b) / dt;
    }
    items.push({ totalTime: i * dt, speed: v > 0 ? 1000 / (60 * v) : 0 });
  }
  return items;
}

// 切换按钮统一用事件委托：两张图共用一个处理器，重绘时不必重新绑定。
document.addEventListener('click', ev => {
  const btn = ev.target.closest('[data-pace-toggle]');
  if (!btn) return;
  const cid = btn.getAttribute('data-pace-toggle');
  const items = paceChartData.get(cid);
  if (!items) return;
  paceChartMode = paceChartMode === 'detail' ? 'full' : 'detail';
  btn.textContent = paceChartMode === 'detail' ? '看全览' : '看细节';
  renderPaceChart(items, cid);
});

function renderPaceChart(items, id) {
  const canvas = document.getElementById(id || 'paceChart');
  if (!canvas || !Array.isArray(items)) return;
  if (!paceChartData.has(canvas.id)) paceChartData.set(canvas.id, items);

  const pts = [];
  let t0 = null;
  for (const p of items) {
    const t = Number(p.totalTime ?? 0);
    if (t0 === null) t0 = t;
    const sp = Number(p.speed);
    if (!Number.isFinite(sp) || sp <= 0) continue;
    pts.push([t - t0, sp]);
  }
  if (pts.length < 3) { canvas.parentElement.remove(); return; }

  const dpr = window.devicePixelRatio || 1;
  const cssW = canvas.parentElement.clientWidth || 480;
  const cssH = 148;
  canvas.style.height = cssH + 'px';
  canvas.width = cssW * dpr;
  canvas.height = cssH * dpr;
  const ctx = canvas.getContext('2d');
  ctx.scale(dpr, dpr);

  const padL = 40, padR = 10, padT = 10, padB = 18;
  const w = cssW - padL - padR, h = cssH - padT - padB;
  const maxT = Math.max(...pts.map(p => p[0])) || 1;
  const maxV = Math.max(...pts.map(p => p[1]));
  const fullView = paceChartMode === 'full';
  const yMax = fullView ? Math.max(maxV, PACE_CEIL) : PACE_BODY_MAX;
  // 压缩带放在**底部**：纵轴配速越大越靠下，>20' 的收纳区自然接在 20' 下面。
  // 放顶部会把 76' 画到 0' 之上，看起来比 0 还快，连曲线方向都会读反。
  const hasTail = !fullView && maxV > PACE_BODY_MAX;
  const tailH = hasTail ? Math.max(12, h * 0.16) : 0;
  const bodyH = h - tailH;
  const X = t => padL + (t / maxT) * w;
  const Y = v => {
    if (fullView) return padT + (Math.min(v, yMax) / yMax) * h;
    if (v <= PACE_BODY_MAX) return padT + (v / PACE_BODY_MAX) * bodyH;
    const span = Math.max(1e-6, maxV - PACE_BODY_MAX);
    const t = Math.min(1, (v - PACE_BODY_MAX) / span);
    return padT + bodyH + tailH * (0.3 + t * 0.7); // 压缩带内越慢越靠下
  };

  const cs = getComputedStyle(document.documentElement);
  const c = n => cs.getPropertyValue(n).trim();

  // 压缩带底色：放在主体下方，标出「20' 以上」的收纳区
  if (hasTail) {
    ctx.fillStyle = 'rgba(210,153,34,.09)';
    ctx.fillRect(padL, padT + bodyH, w, tailH);
    ctx.strokeStyle = 'rgba(210,153,34,.35)';
    ctx.beginPath();
    ctx.moveTo(padL, padT + bodyH); ctx.lineTo(padL + w, padT + bodyH);
    ctx.stroke();
  }

  // 区间带：一眼能看出曲线有没有跑出去
  ctx.fillStyle = 'rgba(74,158,255,.10)';
  ctx.fillRect(padL, Y(PACE_FLOOR), w, Y(PACE_CEIL) - Y(PACE_FLOOR));

  // 横向网格与刻度
  ctx.font = '10px system-ui, sans-serif';
  ctx.lineWidth = 1;
  const ticks = fullView
    ? [0, PACE_FLOOR, PACE_CEIL, Math.round(yMax / 2), yMax]
    : [0, PACE_FLOOR, PACE_CEIL, PACE_BODY_MAX];
  for (const v of ticks) {
    const y = Y(v);
    ctx.strokeStyle = c('--line-soft') || '#21262d';
    ctx.beginPath(); ctx.moveTo(padL, y); ctx.lineTo(padL + w, y); ctx.stroke();
    ctx.fillStyle = c('--dim') || '#8b93a1';
    ctx.fillText(v.toFixed(0) + "'", 2, y + 3);
  }

  // 断轴只在细节视图里有意义
  if (hasTail) {
    const yb = Y(PACE_BODY_MAX);
    ctx.save();
    ctx.setLineDash([4, 3]);
    ctx.strokeStyle = c('--warn') || '#d29922';
    ctx.beginPath(); ctx.moveTo(padL, yb); ctx.lineTo(padL + w, yb); ctx.stroke();
    ctx.restore();
    ctx.fillStyle = c('--warn') || '#d29922';
    ctx.fillText(`↑ 最慢 ${maxV.toFixed(0)}'`, padL + 4, padT + h - 3);
    ctx.textAlign = 'right';
    ctx.fillText(`＞${PACE_BODY_MAX.toFixed(0)}'`, padL + w - 4, padT + bodyH + 11);
    ctx.textAlign = 'left';
  }

  // 曲线：逐段判色，超区间的段标红用细线——满屏红线会让「正不正常」更难判断，
  // 真正要一眼看到的是「红的有多少」，所以同时把点数统计写进标题。
  for (let i = 1; i < pts.length; i++) {
    const [t1, v1] = pts[i - 1], [t2, v2] = pts[i];
    const out = v1 > PACE_CEIL || v2 > PACE_CEIL || v1 < PACE_FLOOR || v2 < PACE_FLOOR;
    ctx.strokeStyle = out ? (c('--bad') || '#f85149') : (c('--accent') || '#4a9eff');
    ctx.lineWidth = out ? 0.8 : 1.6;
    ctx.beginPath(); ctx.moveTo(X(t1), Y(v1)); ctx.lineTo(X(t2), Y(v2)); ctx.stroke();
  }

  // 统计写进标题：偏快/偏慢分开数，合在一起给个百分比看不出问题性质。
  // 最慢值单独列出来——细节视图里它被断轴压缩过，需要文字补足。
  const fast = pts.filter(([, v]) => v < PACE_FLOOR).length;
  const slow = pts.filter(([, v]) => v > PACE_CEIL).length;
  const summary = canvas.parentElement.querySelector('.pace-summary');
  if (summary) {
    const inRange = pts.length - fast - slow;
    summary.textContent = `配速（分/公里）· 区间内 ${inRange}/${pts.length}` +
      (fast ? ` · 偏快 ${fast}` : '') +
      (slow ? ` · 偏慢 ${slow}（最慢 ${maxV.toFixed(0)}'）` : '');
  }

  // 时间轴
  ctx.fillStyle = c('--dim') || '#8b93a1';
  const mins = Math.round(maxT / 60);
  const step = Math.max(1, Math.round(mins / 4));
  for (let m = 0; m <= mins; m += step) {
    ctx.fillText(m + '′', X(m * 60) - 6, cssH - 4);
  }
}

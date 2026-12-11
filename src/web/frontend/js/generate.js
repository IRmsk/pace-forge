/* 真跑生成、账号管理、起点时间。加载顺序约束见 js/core.js 头注释。 */
/* ---------- 真跑 ---------- */
let pendingRun = null;
// 确认层状态：idle（关闭）/ review（等确认）/ submitting（请求已发出，不可取消）。
let reviewState = 'idle';

async function prepareRun() {
  const dist = parseFloat($('rDist').value);
  const dur = readDur(dist);
  if (!(dist > 0) || !(dur > 0)) { setOut('距离和时长要填正数', true); return null; }
  const mode = parseInt($('rRunMode').value, 10) || 1;
  const modeName = {1: '记分跑', 4: '户外跑'}[mode] || '记分跑';
  let st = null;
  try { st = await resolveStartAt(); } catch (e) {
    if (e.message !== '已取消') setOut(e.message, true);
    return null;
  }
  const when = st ? `${st.startText} ~ ${st.stopText}` : '现在';
  const caution = $('rMode').value === 'stadium_spatial'
    ? '空间顺序可能与点位编号顺序不同，记录可能无效。'
    : '';
  return { dist, dur, mode, modeName, st, when, caution };
}

function anchorText() {
  const lat = ($('llLat').value || '').trim();
  const lng = ($('llLng').value || '').trim();
  return lat && lng ? `${lat}, ${lng}` : '配置锚点';
}

function openRunReview(p) {
  if (!sessionUid()) {
    setOut('先在账号列表点「查看」，选择要提交的账号', true);
    return;
  }
  pendingRun = p;
  // 记下弹层展示的账号；提交时用它做服务端核对。
  p.accountId = sessionUid();
  $('reviewSummary').innerHTML = `
    <div><span>账号</span><b>${esc($('uname').textContent || '—')}</b></div>
    <div><span>跑法</span><b>${esc(p.modeName)}</b></div>
    <div><span>目标</span><b>${p.dist} km / ${p.dur.toFixed(1)} 分</b></div>
    <div><span>开始</span><b>${esc(p.when)}</b></div>
    <div><span>锚点</span><b class="mono">${esc(anchorText())}</b></div>
    ${p.caution ? `<div class="msg warn">${esc(p.caution)}</div>` : ''}`;
  const d = $('runReview');
  reviewState = 'review';
  if (!d.open) d.showModal();
  $('reviewConfirm').focus({ preventScroll: true });
}

/// 用户取消：请求已发出时无效，避免看起来像撤回了提交。
function closeRunReview() {
  if (reviewState === 'submitting') return;
  finishRunReview();
}

/// 强制收尾：请求结束或换号时清掉弹层与待提交数据。
function finishRunReview() {
  const d = $('runReview');
  if (d && d.open) d.close();
  pendingRun = null;
  reviewState = 'idle';
  $('runBtn')?.focus({ preventScroll: true });
}

async function submitRun(p) {
  const btn = $('runBtn');
  const okBtn = $('reviewConfirm');
  const cancelBtn = $('reviewCancel');
  reviewState = 'submitting';
  if (cancelBtn) cancelBtn.disabled = true;
  busy(btn, true);
  busy(okBtn, true);
  setOut('提交中，别关页面…');
  try {
    const r = await api('/api/run', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        distance: p.dist, duration: p.dur,
        // 让服务端核对会话账号；弹层打开后切了号就拒绝提交。
        expectUid: p.accountId || undefined,
        // 户外跑（自由跑）走 runMode=2 策略（无时段限制）；记分跑 runMode=1。
        runMode: p.mode === 1 ? 1 : 2,
        // 跑法选什么就发什么：1 记分跑 / 4 户外跑（自由跑，实测同一类）。
        sportType: p.mode,
        mode: $('rMode').value,
        lane: parseInt($('rLane').value, 10) || 1,
        preferRoads: !$('rNoRoads').checked,
        ...altBody(),
        startAtMs: (p.st ? p.st.startMs : undefined),
        ...locBody(),
        ...endBody(),
        // 手绘模式把坐标带上；后端按 WGS84 解析并转 BD-09
        customPath: $('rMode').value === 'draw'
          ? (() => {
              const m = useDrawing();
              return m && m.length >= 2 ? m : undefined;
            })()
          : undefined
      })
    });
    finishRunReview();
    $('planOut').innerHTML = `
      <div class="msg ok result-headline">
        ${r.submitted ? '✓ 提交成功' : '未提交'}</div>
      <div class="kv"><span>记录 id</span><b>${esc(r.recordId ?? '—')}</b></div>
      <div class="kv"><span>里程</span><b>${r.distance} m</b></div>
      <div class="kv"><span>步数</span><b>${r.steps}</b></div>
      <div class="kv"><span>步频</span><b>${(r.cadence||0).toFixed(1)} 步/分</b></div>
      <div class="kv"><span>明细 key</span><b>${r.obsKeys || 0} 个已上传</b></div>
      ${r.logs && r.logs.length ? `<details style="margin-top:8px"><summary style="cursor:pointer;color:var(--dim)">流程日志</summary><pre class="mono logpre" style="max-height:240px;overflow:auto;white-space:pre-wrap">${esc(r.logs.join('\n'))}</pre></details>` : ''}`;
    reloadRecords();
    document.dispatchEvent(new CustomEvent('pace:accounts-reload'));
    revealResult();
  } catch (e) {
    finishRunReview();
    $('planOut').innerHTML = `<div class="msg err">提交失败</div><pre class="mono logpre" style="white-space:pre-wrap;max-height:300px;overflow:auto">${esc(e.message)}</pre>`;
    revealResult();
  } finally {
    if (cancelBtn) cancelBtn.disabled = false;
    busy(btn, false);
    busy(okBtn, false);
  }
}

$('runBtn').onclick = async () => {
  const p = await prepareRun();
  if (p) openRunReview(p);
};
$('reviewCancel').onclick = () => closeRunReview();
$('reviewConfirm').onclick = async () => {
  if (reviewState !== 'review' || !pendingRun) return;
  await submitRun(pendingRun);
};
$('runReview').addEventListener('click', (e) => {
  if (e.target === $('runReview')) closeRunReview();
});
$('runReview').addEventListener('cancel', (e) => {
  e.preventDefault();
  closeRunReview();
});

function setOut(t, err) {
  const o = $('planOut');
  // 入参都是纯文本（静态提示或异常文案），在这里统一转义，避免调用方漏包
  o.innerHTML = t ? `<div class="msg ${err ? 'err' : ''}">${esc(t)}</div>` : '';
  // 窄屏结果区在地图之后；错误不滚过去就等于没有提示。
  if (err) revealResult();
}
let lastCheckpoints = [];
let lastFence = null;
// 预览轨迹单独一层，默认不上图（见 drawPreview）
let trackLayer = null;

/// 围栏环 → 底图坐标（GCJ-02）。
///
/// 后端 `Fence.ring` 统一是 **BD-09**（服务端下发 lat/lng 时按百度系解释，
/// 只有 `glat/glon` 那套会先转 BD-09）。而这里铺的是高德瓦片，Leaflet 的
/// latlng 数值就是 GCJ-02——直接把 BD-09 塞进去，整圈围栏会偏出去几百米，
/// 看着像「围栏飘了」。所以后端两个接口都额外给了 `ringGcj` /
/// `allPolygonsGcj`，这里优先用；老响应没有这个字段时才退回 `ring`
/// （那时会偏，但至少画得出来）。
function fenceRing(f) {
  if (!f) return [];
  if (Array.isArray(f.ringGcj) && f.ringGcj.length) return f.ringGcj;
  return f.ring || [];
}

/// 围栏是否已经从 BD-09 转到了底图坐标。用来在界面上区分
/// 「偏是因为数据没转」和「偏是因为围栏本身就这样」。
function fenceIsGcj(f) {
  return !!(f && Array.isArray(f.ringGcj) && f.ringGcj.length);
}


function drawPreview(coords, fence, checkpoints) {
  if (!map) return;
  // 后端在手绘、操场、部分预览分支返回的是 `checkpoints: []`——空数组在 JS 里
  // 是 truthy，原来这句会把「查围栏/点位」已经拿到的点位整个覆盖成空，
  // 图上点位全消失、手绘面板的「点位 N/M」也归零。只有非空点集才算新状态。
  if (Array.isArray(checkpoints) && checkpoints.length) lastCheckpoints = checkpoints;
  const cps = lastCheckpoints;
  if (fence) lastFence = fence;
  if (previewLayer) { map.removeLayer(previewLayer); previewLayer = null; }

  const group = L.featureGroup();

  // 围栏
  const fring = fenceRing(fence);
  if (fring.length >= 3) {
    const poly = L.polygon(fring, {
      color: tok('--warn'), weight: 2, fillOpacity: 0.05, dashArray: '6 4'
    }).bindPopup('围栏：' + esc(fence.name) +
      (fenceIsGcj(fence) ? '' : '<br><span style="color:var(--danger)">坐标系未转换，可能整体偏移</span>'));
    group.addLayer(poly);
  }

  // 轨迹单独一层，默认不显示。
  // 原来它跟围栏、打卡点挤在同一个 group 里，规划完就一直挂着，切记录也
  // 不消失，叠两三条就看不见底下的路。
  if (trackLayer) { map.removeLayer(trackLayer); trackLayer = null; }
  if (coords && coords.length) {
    trackLayer = L.layerGroup();
    L.polyline(coords, { color: tok('--accent'), weight: 4, opacity: 0.9 }).addTo(trackLayer);
    // 生成成功就把线亮出来：这个复选框默认不勾，用户点完「生成轨迹」只看到
    // 自检通过、地图上一片空白，会以为生成失败（#2 报的就是这个）。想隐藏
    // 再取消勾选即可，下一次生成会重新亮。
    const cbTrack = $('showTrack');
    if (cbTrack && !cbTrack.checked) cbTrack.checked = true;
    trackLayer.addTo(map);
  }

  // 打卡点
  if (cps && cps.length) {
    for (const c of cps) {
    
  // 高德瓦片是 GCJ-02 网格，所以打点要用 gcjLat/gcjLng（/api/plan 两个
      // 都给了：lat/lng 是 BD-09，gcjLat/gcjLng 是 GCJ-02）。字段名与有效性
      // 统一交给 coordOf，取不到有效坐标就跳过，不拿占位值往图上画。
      const ll = coordOf(c);
      if (!ll) continue;
      // passed 三态：true 经过、false 没经过、null 还没生成轨迹（「查围栏/点位」
      // 那条路进来时没有轨迹可比）。把 null 说成「未经过」是错的判断，
      // 用户会以为点位被算法漏掉了。
      const known = c.passed === true || c.passed === false;
      const color = c.passed === true ? tok('--ok') : (c.passed === false ? tok('--danger') : tok('--dim'));
      const state = c.passed === true ? '✓ 轨迹经过'
        : (c.passed === false ? `✗ 未经过（最近 ${c.nearest}m）` : '未生成轨迹，无法判断是否经过');
      group.addLayer(L.circleMarker(ll, {
        radius: 7, color: color, fillColor: color, fillOpacity: 0.85, weight: 2,
        // 没有轨迹时用虚线圈，跟「已判定」的点在图上区分开
        dashArray: known ? null : '3 3',
      }).bindPopup(
        `打卡点 #${c.index}${c.name ? ' ' + esc(c.name) : ''}<br>${state}`
      ));
    }
  }

  // 用户手填的中心点单独标出来。
  //
  // 规划器会往打卡点靠，所以轨迹中心常常离填的坐标有几百米。只画轨迹的话
  // 用户会觉得「坐标没生效」——把锚点也画上，一眼就能看出是「锚点在这、
  // 轨迹在那」，而不是「我的输入被忽略了」。
  const anchor = readLocInputs();
  if (anchor) {
    const ag = toGcj02(anchor.lat, anchor.lng, anchor.coord);
    group.addLayer(L.circleMarker(ag, {
      radius: 9, color: tok('--fg'), fillColor: tok('--fg'), fillOpacity: .18, weight: 3,
    }).bindPopup('你指定的中心点（' + anchor.coord.toUpperCase() + ' 数值）'));
  }

  previewLayer = group.addTo(map);
  try {
    const b = group.getBounds();
    if (b.isValid()) map.fitBounds(b, { padding: [30, 30] });
  } catch (e) {}
}


/* ---------- 何时跑 ---------- */
$('rWhen').onchange = () => {
  const v = $('rWhen').value;
  $('wrapAt').style.display   = (v === 'at') ? '' : 'none';
  $('wrapDays').style.display = (v === 'at' || v === 'rand') ? '' : 'none';
  $('wrapAgo').style.display  = (v === 'ago') ? '' : 'none';
};

/** 问后端要补跑时刻。返回 {startMs, startText, stopText, clamped} 或 null（现在跑）。 */
async function resolveStartAt() {
  const mode = $('rWhen').value;
  if (mode === 'now') return null;
  const dur = Math.round(parseFloat($('rDur').value) * 60) || 720;
  const qs = new URLSearchParams({ mode, dur: String(dur) });
  if (mode === 'at') {
    qs.set('hhmm', $('rAt').value || '07:30');
    qs.set('days', $('rDays').value || '0');
  } else if (mode === 'ago') {
    qs.set('minutes', $('rAgo').value || '60');
  } else if (mode === 'rand') {
    qs.set('days', $('rDays').value || '0');
  }
  const r = await api('/api/starttimes?' + qs.toString());
  if (r.clamped) {
    if (!confirm(`你选的时间会让结束时刻落在未来。\n\n已自动提前到：${r.startText}\n结束：${r.stopText}\n\n继续？`)) {
      throw new Error('已取消');
    }
  }
  return r;
}



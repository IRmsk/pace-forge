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
        ...(window.paceLocBody?.() || {}),
        ...(window.paceEndBody?.() || {}),
        // 手绘模式把坐标带上；后端按 WGS84 解析并转 BD-09
        customPath: $('rMode').value === 'draw'
          ? (() => {
              const m = window.useDrawing?.();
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



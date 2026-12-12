<script setup lang="ts">
/* 记录列表与单条详情。列表由本组件渲染；点击一条记录后拉详情与 OBS 轨迹，
 * 地图画线交给 MapView 的 drawRecordTrack（通过 window 桥接）。
 *
 * 异步代次与设置面板同一套：切号时 useSession 递增，迟到响应不写进新账号。
 */
import { computed, onBeforeUnmount, onMounted, ref } from 'vue';
import { api } from '../composables/useConsole';
import { sessionUid } from '../composables/useConsoleSession';
import { useSession } from '../composables/useSession';
import { useViewMode } from '../composables/useViewMode';
import { fmtDate, fmtDur, int, km, pace } from '../lib/format';
import { type CoordPair, fetchObsTrack, findTrack, type PaceItem } from '../lib/track';
import type { RecordDetail, RecordRow, RecordsPayload } from '../types/api';
import PaceChart from './PaceChart.vue';

const session = useSession();
const { mode: viewMode, setMode } = useViewMode();

/// 地图下方有没有详情挂载点。App 的 Teleport 顺序保证 MapView 先挂上，
/// 所以正常运行时这里为真；单独挂载本组件（单测）时就地渲染。
const detailHost = !!document.getElementById('detail');

type ListState = 'loading' | 'ready' | 'empty' | 'error' | 'no-scope';

const state = ref<ListState>('loading');
const rows = ref<RecordRow[]>([]);
const listError = ref('');
const selected = ref('');
const detail = ref<RecordDetail | null>(null);
const detailLoading = ref(false);
const detailError = ref('');
const detailNote = ref('');
const trackPoints = ref<CoordPair[]>([]);
const obsItems = ref<PaceItem[]>([]);
const copiedRid = ref('');

const ridOf = (row: RecordRow) => String(row.rrid ?? row.id ?? row.recordId ?? '');
const rowDist = (row: RecordRow) =>
  km(row, 'totalDistance', 'totalDis', 'total_distance', 'distance');
const rowSecs = (row: RecordRow) => int(row.totalTime ?? row.total_time ?? row.runTime);
const rowValid = (row: RecordRow) =>
  !!(row.complete ?? row.completed ?? row.isValid ?? row.is_valid ?? false);
const rowStart = (row: RecordRow) => row.startTime ?? row.start_time;

/// 列表响应结构在不同版本里可能是 {records} / {list} / 直接数组。
function pickRows(d: unknown): RecordRow[] {
  if (Array.isArray(d)) return d as RecordRow[];
  const obj = d as RecordsPayload | null;
  for (const key of ['records', 'list', 'rows', 'data', 'items'] as const) {
    const list = obj?.[key];
    if (Array.isArray(list)) return list;
  }
  return [];
}

/* ---------- 列表 ---------- */
async function load() {
  if (!sessionUid()) {
    rows.value = [];
    state.value = 'no-scope';
    return;
  }
  const token = session.token();
  state.value = 'loading';
  listError.value = '';
  detail.value = null;
  detailError.value = '';
  try {
    const data = await api.get<RecordsPayload>('/api/records?page=1&size=20&type=1');
    if (!session.isCurrent(token)) return;
    const list = pickRows(data);
    rows.value = list;
    // 今日里程由会话状态条算，这里把当前代次的行数据交回去。
    document.dispatchEvent(new CustomEvent('pace:records-loaded', { detail: { rows: list } }));
    if (!list.length) {
      state.value = 'empty';
      return;
    }
    state.value = 'ready';
    await selectRow(list[0]);
  } catch (e) {
    if (!session.isCurrent(token)) return;
    listError.value = (e as Error).message;
    state.value = 'error';
  }
}

function resetList() {
  rows.value = [];
  selected.value = '';
  detail.value = null;
  detailError.value = '';
  detailNote.value = '';
  trackPoints.value = [];
  obsItems.value = [];
  state.value = 'loading';
  window.drawRecordTrack?.([]);
}

/* ---------- 单条详情 ---------- */
async function selectRow(row: RecordRow) {
  const rrid = ridOf(row);
  selected.value = rrid;
  // 切到「看记录」视角：地图只画这条记录，预演结果区让位。
  setMode('record');
  detail.value = null;
  detailError.value = '';
  detailNote.value = '';
  trackPoints.value = [];
  obsItems.value = [];
  // 选中就清屏，不依赖新记录能否画线；否则上一条的轨迹会留在图上。
  window.drawRecordTrack?.([]);
  if (!rrid) {
    detailError.value = '这条记录没有 rrid';
    return;
  }
  const token = session.token();
  detailLoading.value = true;
  try {
    const d = await api.get<RecordDetail>(`/api/record/${encodeURIComponent(rrid)}`);
    if (!session.isCurrent(token)) return;
    let pts = findTrack(d);
    let items: PaceItem[] = [];
    // 兜底判据是「有没有有效点位」：findTrack 只吐通过 valid() 的点，
    // 0 才代表接口真的没带坐标，这时才去 OBS 找。
    if (pts.length === 0) {
      const obs = await fetchObsTrack(Number(rrid), d);
      if (!session.isCurrent(token)) return;
      if (obs) {
        pts = obs.pts;
        items = obs.items;
      }
    }
    detail.value = d;
    trackPoints.value = pts;
    obsItems.value = items;
    if (pts.length > 1) {
      window.drawRecordTrack?.(pts);
    } else if (pts.length === 1) {
      detailNote.value = '这条记录只有 1 个有效点位，连不成线。';
    } else {
      detailNote.value =
        'OBS 里也没有这条记录的轨迹对象：要么当时上传失败，要么 objectKey 对不上（旧版时区不稳）' +
        '。这条记录在哪儿都画不出线。';
    }
  } catch (e) {
    if (!session.isCurrent(token)) return;
    detailError.value = (e as Error).message;
  } finally {
    if (session.isCurrent(token)) detailLoading.value = false;
  }
}

const detailCells = computed(() => {
  const d = detail.value;
  if (!d) return [];
  const dist = km(d, 'totalDistance', 'totalDis', 'total_distance');
  const vdist = km(d, 'validDistance', 'validDis', 'valid_distance');
  const secs = int(d.totalTime ?? d.total_time);
  const vsecs = int(d.validTime ?? d.valid_time);
  const cal = int(d.calorie);
  const freq = int(d.avgStepFreq ?? d.avg_step_freq ?? d.stepFreq);
  const reason = d.unCompleteReason ?? d.uncomplete_reason;
  const reasons = Array.isArray(d.reasonList)
    ? d.reasonList.filter((x) => x && x.complete === false && x.reason).map((x) => String(x.reason))
    : [];
  const rid = d.rrid ?? d.recordId ?? d.id;
  const cells: Array<{ label: string; value: string; mono?: boolean; wide?: boolean }> = [];
  if (rid != null) cells.push({ label: 'rrid', value: String(rid), mono: true });
  cells.push(
    { label: '总距离', value: `${dist.toFixed(2)} km` },
    { label: '有效距离', value: `${vdist.toFixed(2)} km` },
    { label: '总时长', value: fmtDur(secs) },
    { label: '有效时长', value: fmtDur(vsecs) },
    { label: '配速', value: pace(dist, secs) },
    { label: '步频', value: freq ? `${freq} 步/分` : '—' },
    { label: '消耗', value: cal ? `${cal} 千卡` : '—' },
    { label: '轨迹点', value: trackPoints.value.length ? `${trackPoints.value.length} 个` : '无' },
  );
  if (reasons.length) {
    cells.push({ label: '未通过规则', value: reasons.join('、'), wide: true });
  } else if (reason) {
    cells.push({ label: '未达标原因', value: String(reason), wide: true });
  }
  if (d.jsonFromObs === 1 && trackPoints.value.length === 0) {
    cells.push({ label: '轨迹来源', value: 'App 本地库（服务端不存轨迹点）', wide: true });
  }
  return cells;
});

/// 曲线至少要 3 个有效点才画（与旧版 paceChartHtml 的门槛一致）。
const chartItems = computed(() => {
  let usable = 0;
  for (const p of obsItems.value) {
    const speed = Number(p.speed);
    if (Number.isFinite(speed) && speed > 0) usable += 1;
  }
  return usable >= 3 ? obsItems.value : [];
});

async function copyRrid(event: MouseEvent, rid: string) {
  event.stopPropagation();
  // 元素要在 await 前扣住：writeText 被拒绝时事件已结束，currentTarget 已被置空。
  const el = event.currentTarget as HTMLElement | null;
  try {
    await navigator.clipboard.writeText(rid);
    copiedRid.value = rid;
    setTimeout(() => {
      if (copiedRid.value === rid) copiedRid.value = '';
    }, 1200);
  } catch {
    // 非 https 或没权限时 clipboard 不可用，退回选中文本让用户手动复制。
    if (!el) return;
    const range = document.createRange();
    range.selectNodeContents(el);
    const sel = getSelection();
    sel?.removeAllRanges();
    sel?.addRange(range);
  }
}

onMounted(() => {
  document.addEventListener('pace:records-reload', load);
  document.addEventListener('pace:session-reset', resetList);
  void load();
});

onBeforeUnmount(() => {
  document.removeEventListener('pace:records-reload', load);
  document.removeEventListener('pace:session-reset', resetList);
});
</script>

<template>
  <div id="list">
    <div v-if="state === 'loading'" class="empty"><span class="spin"></span> 加载中…</div>
    <div v-else-if="state === 'no-scope'" class="empty">
      未选择数据范围 · 在账号列表点「查看」
    </div>
    <div v-else-if="state === 'error'" class="empty record-error">{{ listError }}</div>
    <div v-else-if="state === 'empty'" class="empty">这个学期还没有跑步记录</div>
    <template v-else>
      <div
        v-for="row in rows"
        :key="ridOf(row)"
        class="rec"
        :class="{ sel: selected === ridOf(row) }"
        role="button"
        tabindex="0"
        :aria-label="`${rowDist(row).toFixed(2)} 公里，${fmtDur(rowSecs(row))}，${rowValid(row) ? '有效' : '未达标'}`"
        @click="selectRow(row)"
        @keydown.enter.prevent="selectRow(row)"
        @keydown.space.prevent="selectRow(row)"
      >
        <div class="r1">
          <span class="dist">{{ rowDist(row).toFixed(2) }} km</span>
          <span class="tag" :class="rowValid(row) ? 'ok' : 'bad'">
            {{ rowValid(row) ? '有效' : '未达标' }}
          </span>
        </div>
        <div class="r2">
          <span>{{ fmtDate(rowStart(row)) }}</span>
          <span>{{ fmtDur(rowSecs(row)) }}</span>
          <span>{{ pace(rowDist(row), rowSecs(row)) }}</span>
        </div>
        <div
          v-if="ridOf(row)"
          class="rid"
          title="点击复制 rrid"
          @click="copyRrid($event, ridOf(row))"
        >
          {{ copiedRid === ridOf(row) ? `已复制 ${ridOf(row)}` : `rrid ${ridOf(row)}` }}
        </div>
      </div>
    </template>
  </div>

  <!-- 记录详情与配速曲线放在地图下面（旧版 #detail 的位置），不占右栏：
       右栏是「预演/判定 + 记录列表」，详情塞进去会把整列拉得很长。
       地图还没挂上时（单测单独挂载本组件）就地渲染，不要丢内容。 -->
  <Teleport to="#detail" :disabled="!detailHost">
    <div class="record-detail" :class="{ empty: !detail && !detailLoading && !detailError }">
      <div v-if="detailLoading" class="hint"><span class="spin"></span> 加载轨迹…</div>
      <div v-else-if="detailError" class="record-error">{{ detailError }}</div>
      <template v-else-if="detail">
        <div class="detail-grid">
          <div
            v-for="cell in detailCells"
            :key="cell.label"
            class="stat"
            :class="{ wide: cell.wide }"
          >
            <span>{{ cell.label }}</span>
            <b :class="{ mono: cell.mono }">{{ cell.value }}</b>
          </div>
        </div>
        <div v-if="detailNote" class="record-note">{{ detailNote }}</div>
        <PaceChart v-if="chartItems.length" :items="chartItems" />
      </template>
      <div v-else-if="viewMode === 'record'" class="hint">点一条记录看轨迹</div>
      <div v-else class="hint">
        上方是预演结果。点列表里的任意一条记录，这里换成那条记录的轨迹与配速曲线。
      </div>
    </div>
  </Teleport>
</template>

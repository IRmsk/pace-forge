<script setup lang="ts">
/* 设置面板：设备机型、网络出口、提交闸门与学期进度。
 *
 * 学期进度由顶栏「查学期」触发，通过 `pace:*` 事件与本组件通信：
 *   pace:semester-query   有数据范围时请求学期；本组件负责请求与渲染
 *   pace:semester-message 无数据范围等情况下的提示文本
 *   pace:semester-status  查询成功后把 done/target 交给状态条
 *   pace:session-reset    切号：递增代次并清空面板
 * 顶栏与状态条迁到 Vue 后，这些事件一起删除。
 */
import { computed, onBeforeUnmount, onMounted, reactive, ref } from 'vue';
import { api } from '../composables/useConsole';
import { useSession } from '../composables/useSession';
import { fmtDate } from '../lib/format';
import type {
  CheatState,
  DeviceCatalogEntry,
  DeviceState,
  EgressIp,
  EgressSaved,
  GateState,
  SemesterState,
} from '../types/api';

/* ---------- 折叠态 ---------- */
const open = ref(false);

function onToggle(event: Event) {
  open.value = (event.target as HTMLDetailsElement).open;
}

/* ---------- 设备机型 ---------- */
const device = reactive<DeviceState>({});
const brand = ref('');
const model = ref('');
const platform = ref('');
const search = ref('');
const models = ref<DeviceCatalogEntry[]>([]);
const modelPlaceholder = ref('先选品牌');
const deviceMsg = ref('');
const deviceMsgError = ref(false);

const deviceSource = computed(() => {
  if (!device.model) return '未设置（ABI 兜底）';
  const hit = device.catalogHit;
  return hit ? `${device.model} · ${hit.brand} ${hit.name}` : `${device.model}（官方目录未收录）`;
});

function setDeviceMsg(text: string, error = false) {
  deviceMsg.value = text;
  deviceMsgError.value = error;
}

async function loadBrandModels(name: string) {
  models.value = [];
  if (!name) {
    modelPlaceholder.value = '先选品牌';
    return;
  }
  modelPlaceholder.value = '加载中…';
  try {
    const d = await api.get<DeviceState>('/api/device', { brand: name });
    models.value = d.results || [];
    modelPlaceholder.value = '机型…';
  } catch (e) {
    modelPlaceholder.value = '读取失败';
    setDeviceMsg((e as Error).message, true);
  }
}

/// 把接口返回并进状态。初始化时还要按当前机型所属品牌预选下拉。
async function applyDevice(d: DeviceState, pickBrand = false) {
  device.model = d.model ?? '';
  if (d.cpuModel !== undefined) device.cpuModel = d.cpuModel;
  if (d.abiFallback !== undefined) device.abiFallback = d.abiFallback;
  if (d.catalogHit !== undefined) device.catalogHit = d.catalogHit;
  if (d.brands) device.brands = d.brands;
  if (d.platforms) device.platforms = d.platforms;
  model.value = d.model || '';
  const hit = d.catalogHit;
  if (pickBrand && hit) {
    const found = (d.brands || []).find(
      (b) => b.name.toLowerCase() === String(hit.brand).toLowerCase(),
    );
    if (found) {
      brand.value = found.name;
      await loadBrandModels(found.name);
    }
  }
}

async function initDevice() {
  try {
    const d = await api.get<DeviceState>('/api/device');
    await applyDevice(d, true);
  } catch (e) {
    setDeviceMsg(`读取机型列表失败：${(e as Error).message}`, true);
  }
}

let searchTimer: ReturnType<typeof setTimeout> | undefined;

/// 搜索直接用目录检索；清空就回到按品牌浏览。
function onSearchInput() {
  clearTimeout(searchTimer);
  const q = search.value.trim();
  searchTimer = setTimeout(async () => {
    if (!q) {
      await loadBrandModels(brand.value);
      return;
    }
    try {
      const d = await api.get<DeviceState>('/api/device', { q });
      models.value = d.results || [];
      modelPlaceholder.value = '搜索结果';
    } catch (e) {
      setDeviceMsg((e as Error).message, true);
    }
  }, 300);
}

async function onBrandChange() {
  search.value = '';
  await loadBrandModels(brand.value);
}

async function saveDevice(next: string | null, withPlatform: boolean) {
  try {
    const d = await api.post<DeviceState>('/api/device', {
      model: next,
      platform: withPlatform ? platform.value || undefined : undefined,
    });
    await applyDevice(d);
    setDeviceMsg(d.note || '已保存');
  } catch (e) {
    setDeviceMsg(`保存失败：${(e as Error).message}`, true);
  }
}

function applyDeviceModel() {
  if (!model.value) {
    setDeviceMsg('先选一个机型', true);
    return;
  }
  void saveDevice(model.value, true);
}

function restoreAbi() {
  deviceMsg.value = '';
  void saveDevice(null, false);
}

/* ---------- 网络出口 ---------- */
const egressIp = ref('…');
const egressProxy = ref('');
const proxyInput = ref('');
const egressMsg = ref('');
const egressMsgError = ref(false);

async function loadEgress() {
  try {
    const d = await api.get<EgressIp>('/api/egress-ip');
    egressIp.value = d.ok ? `${d.ip}（${d.source}）` : '未知';
    egressProxy.value = d.proxy || '';
  } catch {
    egressIp.value = '读取失败';
  }
}

async function saveEgress() {
  egressMsg.value = '';
  try {
    const d = await api.post<EgressSaved>('/api/egress', {
      proxy: proxyInput.value.trim() || null,
    });
    egressMsg.value = `${d.note}（重建 ${d.rebuilt} 个会话）`;
    egressMsgError.value = false;
    await loadEgress();
  } catch (e) {
    egressMsg.value = `保存失败：${(e as Error).message}`;
    egressMsgError.value = true;
  }
}

/* ---------- 硬跑闸门 ---------- */
/// 两道闸门的运行期开关。`fromConfig` 为真的那项不可编辑：配置级授权
/// 不能被网页撤销，这是上游的语义。
const gates = reactive({
  ignoreDailyLimit: false,
  ignoreCheatFlag: false,
  fromConfig: { ignoreDailyLimit: false, ignoreCheatFlag: false },
});
const gateMsg = ref('');
const gateMsgError = ref(false);

function renderGates(d: GateState) {
  gates.ignoreDailyLimit = !!d.ignoreDailyLimit;
  gates.ignoreCheatFlag = !!d.ignoreCheatFlag;
  gates.fromConfig.ignoreDailyLimit = !!d.fromConfig?.ignoreDailyLimit;
  gates.fromConfig.ignoreCheatFlag = !!d.fromConfig?.ignoreCheatFlag;
}

async function loadGates() {
  try {
    renderGates(await api.get<GateState>('/api/gates'));
  } catch (e) {
    gateMsg.value = `读取失败：${(e as Error).message}`;
    gateMsgError.value = true;
  }
}

async function saveGates() {
  gateMsg.value = '';
  try {
    const d = await api.post<GateState>('/api/gates', {
      ignoreDailyLimit: gates.ignoreDailyLimit,
      ignoreCheatFlag: gates.ignoreCheatFlag,
    });
    renderGates(d);
    gateMsg.value = d.note || '已保存';
    gateMsgError.value = false;
  } catch (e) {
    gateMsg.value = `保存失败：${(e as Error).message}`;
    gateMsgError.value = true;
  }
}

/* ---------- 违规名单自查 ---------- */
const session = useSession();
const cheat = reactive<{ loading: boolean; data: CheatState | null; error: string }>({
  loading: false,
  data: null,
  error: '',
});

async function queryCheat() {
  if (cheat.loading) return;
  cheat.loading = true;
  cheat.data = null;
  cheat.error = '';
  const token = session.token();
  try {
    const result = await api.get<CheatState>('/api/cheat');
    if (session.isCurrent(token)) cheat.data = result;
  } catch (e) {
    if (session.isCurrent(token)) cheat.error = (e as Error).message;
  } finally {
    if (session.isCurrent(token)) cheat.loading = false;
  }
}

function resetCheat() {
  cheat.loading = false;
  cheat.data = null;
  cheat.error = '';
}

const cheatStatusLabel = computed(() => {
  switch (cheat.data?.status) {
    case 'no_record':
      return '本次自查未发现违规记录';
    case 'flagged':
      return '本次自查发现服务端标记';
    case 'stale':
      return '查询结果已过期，请重新查询';
    default:
      return '查询结果未知，无法确认账号状态';
  }
});

/* ---------- 学期进度 ---------- */
const semester = reactive<{
  loading: boolean;
  data: SemesterState | null;
  message: string;
  messageError: boolean;
}>({ loading: false, data: null, message: '', messageError: false });

const summary = computed(() => semester.data?.summary || {});
const goal = computed(() => semester.data?.goal || {});
const doneKm = computed(() => summary.value.semesterValidDis || 0);
const targetKm = computed(() => goal.value.targetDis || 0);
const semesterPct = computed(() =>
  targetKm.value > 0 ? Math.min(100, (doneKm.value / targetKm.value) * 100) : 0,
);

const formatKm = (v?: number) => ((v || 0) / 1000).toFixed(2);

async function querySemester() {
  open.value = true;
  semester.loading = true;
  semester.message = '';
  semester.messageError = false;
  const token = session.token();
  try {
    const r = await api.get<SemesterState>('/api/semester');
    if (!session.isCurrent(token)) return;
    if (r.summaryError) {
      semester.data = null;
      semester.message = r.summaryError;
      semester.messageError = true;
      return;
    }
    semester.data = r;
    const done = r.summary?.semesterValidDis || 0;
    const target = r.goal?.targetDis || 0;
    document.dispatchEvent(new CustomEvent('pace:semester-status', { detail: { done, target } }));
  } catch (e) {
    if (!session.isCurrent(token)) return;
    semester.data = null;
    semester.message = (e as Error).message;
    semester.messageError = true;
  } finally {
    if (session.isCurrent(token)) semester.loading = false;
    // 查询期间顶栏按钮是禁用的；无论结果是否被代次丢弃都要恢复。
    document.dispatchEvent(new CustomEvent('pace:semester-settled'));
  }
}

function showSemesterMessage(event: Event) {
  const detail = (event as CustomEvent<{ text?: string; error?: boolean }>).detail || {};
  open.value = true;
  semester.loading = false;
  semester.data = null;
  semester.message = detail.text || '';
  semester.messageError = !!detail.error;
}

function resetSemester() {
  semester.loading = false;
  semester.data = null;
  semester.message = '';
  semester.messageError = false;
}

onMounted(() => {
  document.addEventListener('pace:semester-query', querySemester);
  document.addEventListener('pace:semester-message', showSemesterMessage);
  document.addEventListener('pace:session-reset', resetSemester);
  document.addEventListener('pace:session-reset', resetCheat);
  void initDevice();
  void loadEgress();
  void loadGates();
});

onBeforeUnmount(() => {
  clearTimeout(searchTimer);
  document.removeEventListener('pace:semester-query', querySemester);
  document.removeEventListener('pace:semester-message', showSemesterMessage);
  document.removeEventListener('pace:session-reset', resetSemester);
  document.removeEventListener('pace:session-reset', resetCheat);
});
</script>

<template>
  <details class="panel settings-panel" :open="open" @toggle="onToggle">
    <summary>更多设置</summary>
    <div class="settings-body">
      <section class="settings-section">
        <h3>设备机型 <span class="hint">cpuModel</span></h3>
        <div class="kv"><span>当前发出</span><b>{{ device.cpuModel || '…' }}</b></div>
        <div class="kv">
          <span>机型来源</span>
          <b :class="device.abiFallback ? 'hint' : 'ok'">{{ deviceSource }}</b>
        </div>
        <div class="runform">
          <input
            v-model="search"
            placeholder="搜型号：Xiaomi 13 / 2211133C"
            aria-label="搜索机型"
            @input="onSearchInput"
          />
          <select v-model="brand" aria-label="品牌" @change="onBrandChange">
            <option value="">品牌…</option>
            <option v-for="b in device.brands || []" :key="b.name" :value="b.name">
              {{ b.name }}（{{ b.count }}）
            </option>
          </select>
          <select v-model="model" aria-label="机型">
            <option value="">{{ modelPlaceholder }}</option>
            <option v-for="m in models" :key="m.model" :value="m.model">
              {{ m.name }} · {{ m.model }}
            </option>
          </select>
          <select v-model="platform" aria-label="平台">
            <option value="">平台（可选）</option>
            <option v-for="p in device.platforms || []" :key="p.code" :value="p.code">
              {{ p.name }}（{{ p.code }} → {{ p.soc }}）
            </option>
          </select>
          <button @click="applyDeviceModel">应用</button>
          <button class="ghost" @click="restoreAbi">恢复 ABI</button>
        </div>
        <div class="msg" :class="deviceMsg ? (deviceMsgError ? 'err' : 'ok') : ''">
          {{ deviceMsg }}
        </div>
      </section>

      <section class="settings-section">
        <h3>网络出口</h3>
        <div class="kv"><span>当前出口</span><b>{{ egressIp }}</b></div>
        <div class="kv">
          <span>代理</span>
          <b :class="egressProxy ? 'ok' : 'hint'">{{ egressProxy || '未设置（直连）' }}</b>
        </div>
        <div class="runform">
          <input
            v-model="proxyInput"
            placeholder="http://host:port（留空 = 直连）"
            aria-label="代理地址"
          />
          <button @click="saveEgress">保存</button>
          <button class="ghost" @click="loadEgress">重新探测</button>
        </div>
        <div class="msg" :class="egressMsg ? (egressMsgError ? 'err' : 'ok') : ''">
          {{ egressMsg }}
        </div>
      </section>

      <section class="settings-section">
        <h3>硬跑闸门</h3>
        <p class="hint">
          这是本地提交设置。勾选「忽略违规名单」只会跳过本地拦截，不会清除服务端已有标记。超出每日上限的部分不计入有效里程。
        </p>
        <div class="runform">
          <label class="check">
            <input
              v-model="gates.ignoreDailyLimit"
              type="checkbox"
              aria-label="忽略每日上限"
              :disabled="gates.fromConfig.ignoreDailyLimit"
              :title="gates.fromConfig.ignoreDailyLimit ? 'config.toml 或环境变量已打开' : ''"
            />
            忽略每日上限
          </label>
          <label class="check">
            <input
              v-model="gates.ignoreCheatFlag"
              type="checkbox"
              aria-label="忽略违规名单"
              :disabled="gates.fromConfig.ignoreCheatFlag"
              :title="gates.fromConfig.ignoreCheatFlag ? 'config.toml 或环境变量已打开' : ''"
            />
            忽略违规名单
          </label>
          <button @click="saveGates">保存</button>
        </div>
        <div class="msg" :class="gateMsg ? (gateMsgError ? 'err' : 'ok') : ''">{{ gateMsg }}</div>
      </section>

      <section class="settings-section">
        <h3>账号违规标记自查</h3>
        <p class="hint">
          这里显示本次查询时的违规名单记录。开关状态无法说明账号是否违规，自查结果也无法判定账号是否封禁或成绩是否有效。
        </p>
        <div class="runform">
          <button aria-label="查询账号标记" :disabled="cheat.loading" @click="queryCheat">
            {{ cheat.loading ? '查询中…' : '查询账号标记' }}
          </button>
        </div>
        <div v-if="cheat.error" class="msg err" role="alert">查询失败，无法确认账号状态。{{ cheat.error }}</div>
        <template v-else-if="cheat.data">
          <div
            class="msg"
            :class="cheat.data.status === 'no_record' ? 'ok' : 'warn'"
            role="status"
          >
            {{ cheatStatusLabel }}
            <span v-if="cheat.data.checkedAtMs">（查询于 {{ fmtDate(cheat.data.checkedAtMs) }}）</span>
          </div>
          <template v-if="cheat.data.status === 'flagged'">
            <div v-if="cheat.data.count != null" class="kv">
              <span>违规次数</span><b>{{ cheat.data.count }}</b>
            </div>
            <div v-if="cheat.data.reason" class="kv">
              <span>原因</span><b>{{ cheat.data.reason }}</b>
            </div>
            <div v-if="cheat.data.occurredAt" class="kv">
              <span>标记时间</span><b>{{ cheat.data.occurredAt }}</b>
            </div>
            <div v-if="cheat.data.appeal" class="kv">
              <span>申诉状态</span><b>{{ cheat.data.appeal }}</b>
            </div>
            <div v-if="cheat.data.rrid" class="kv">
              <span>关联记录</span><b>{{ cheat.data.rrid }}</b>
            </div>
            <p class="hint">请在运动世界校园 App 核对记录。如有疑问，请联系学校或平台客服。</p>
          </template>
        </template>
        <div v-else-if="!cheat.loading" class="hint">尚未查询，当前账号标记状态未知。</div>
      </section>

      <section class="settings-section">
        <h3>学期进度</h3>
        <div class="planout">
          <div v-if="semester.loading" class="hint"><span class="spin"></span> 查询中…</div>
          <div
            v-else-if="semester.message"
            class="msg"
            :class="semester.messageError ? 'err' : 'ok'"
          >
            {{ semester.message }}
          </div>
          <div v-else-if="!semester.data" class="hint">点顶部「查学期」加载</div>
          <template v-else>
            <div class="kv"><span>学期</span><b>{{ summary.sname || '—' }}</b></div>
            <div class="kv">
              <span>有效里程</span><b>{{ formatKm(doneKm) }} km</b>
            </div>
            <div class="kv">
              <span>累计里程</span><b>{{ formatKm(summary.semesterDis) }} km</b>
            </div>
            <template v-if="goal.goalMethod === 2 && !(summary.semesterCount || 0)">
              <div class="kv">
                <span>次数</span><b class="warn">本校按里程考核，服务端不统计次数</b>
              </div>
            </template>
            <template v-else>
              <div class="kv">
                <span>有效次数</span><b>{{ summary.semesterValidCount || 0 }} 次</b>
              </div>
              <div class="kv">
                <span>累计次数</span><b>{{ summary.semesterCount || 0 }} 次</b>
              </div>
            </template>
            <div class="kv">
              <span>有效率</span>
              <b :class="(summary.validRatio || 0) < 0.9 ? 'warn' : 'ok'">
                {{ ((summary.validRatio || 0) * 100).toFixed(1) }}%
              </b>
            </div>
            <template v-if="targetKm > 0">
              <div class="kv">
                <span>目标</span>
                <b>{{ (targetKm / 1000).toFixed(1) }} km / {{ goal.targetCount || 0 }} 次</b>
              </div>
              <div class="kv">
                <span>还差</span>
                <b :class="semesterPct >= 100 ? 'ok' : 'warn'">
                  {{ (Math.max(0, targetKm - doneKm) / 1000).toFixed(2) }} km
                </b>
              </div>
              <div class="kv">
                <span>学期剩余</span>
                <b :class="(goal.daysLeft ?? 0) < 7 ? 'err' : ''">
                  {{ (goal.daysLeft ?? 0) >= 0 ? `${goal.daysLeft} 天` : '已结束' }}
                </b>
              </div>
              <div
                style="
                  margin-top: 10px;
                  height: 8px;
                  background: var(--line-soft);
                  border-radius: 4px;
                  overflow: hidden;
                "
              >
                <div
                  :style="{
                    width: `${semesterPct}%`,
                    height: '100%',
                    background: semesterPct >= 100 ? 'var(--ok)' : 'var(--accent)',
                  }"
                ></div>
              </div>
              <div class="hint" style="margin-top: 6px">
                完成 {{ semesterPct.toFixed(1) }}%
              </div>
            </template>
            <div v-else class="hint" style="margin-top: 8px">未取到学期目标</div>
            <div v-if="semester.data.goalError" class="msg warn" style="margin-top: 6px">
              {{ semester.data.goalError }}
            </div>
          </template>
        </div>
      </section>
    </div>
  </details>
</template>

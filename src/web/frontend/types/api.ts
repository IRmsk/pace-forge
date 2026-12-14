/* 控制台 /api/* 的响应类型，字段名与 Rust 侧 DTO 一致。
 * 可空性按服务端实际返回标注：接口失败或缺数据时这些字段可能直接缺席。 */

/// GET /api/console：是否配置了控制台口令，以及当前账号 id。
export interface ConsoleState {
  consoleAuth?: boolean;
  current?: string | null;
}

/// GET /api/me：当前数据范围的身份。没有当前账号时返回错误，不返回空对象。
export interface Me {
  id?: string;
  uid?: string;
  unid?: string;
  name?: string;
  username?: string;
  school?: string;
  campus_name?: string;
  depart?: string;
  grade_class?: string;
  loggedIn?: boolean;
}

export interface DeviceBrand {
  name: string;
  count: number;
}

export interface DevicePlatform {
  name: string;
  code: string;
  soc: string;
}

export interface DeviceCatalogHit {
  name: string;
  brand: string;
  codename?: string;
}

export interface DeviceCatalogEntry {
  model: string;
  name: string;
  brand?: string;
}

/// GET /api/device 返回当前机型；带 ?brand= / ?q= 时额外带 results。
export interface DeviceState {
  model?: string | null;
  cpuModel?: string | null;
  abiFallback?: boolean;
  catalogHit?: DeviceCatalogHit | null;
  brands?: DeviceBrand[];
  platforms?: DevicePlatform[];
  results?: DeviceCatalogEntry[];
  note?: string;
}

/// GET /api/egress-ip：探测成功才有 ip/source，失败时只有 proxy。
export interface EgressIp {
  ok?: boolean;
  ip?: string;
  source?: string;
  proxy?: string | null;
}

/// POST /api/egress 的返回。
export interface EgressSaved {
  proxy?: string | null;
  desc?: string;
  rebuilt?: number;
  note?: string;
}

export interface SemesterSummary {
  sname?: string;
  semesterDis?: number;
  semesterValidDis?: number;
  semesterCount?: number;
  semesterValidCount?: number;
  validRatio?: number;
  text?: string;
}

export interface SemesterGoal {
  targetDis?: number;
  targetCount?: number;
  daysLeft?: number;
  inTerm?: boolean;
  goalMethod?: number;
}

/// GET /api/semester：summary 与 goal 各自可能失败，分别带错误字段。
export interface SemesterState {
  summary?: SemesterSummary;
  goal?: SemesterGoal;
  summaryError?: string;
  goalError?: string;
}

/// GET /api/records 的单条记录。服务端字段名有米/公里两套口径，格式化时统一。
export interface RecordRow {
  rrid?: number | string;
  id?: number | string;
  recordId?: number | string;
  startTime?: number | string;
  start_time?: number | string;
  totalDistance?: number;
  totalDis?: number;
  total_distance?: number;
  distance?: number;
  distanceKm?: number;
  totalTime?: number;
  total_time?: number;
  runTime?: number;
  complete?: boolean;
  completed?: boolean;
  isValid?: boolean;
  is_valid?: boolean;
  [key: string]: unknown;
}

/// GET /api/record/{rrid} 的详情；OBS 相关字段用来拼 objectKey。
export interface RecordDetail {
  rrid?: number | string;
  id?: number | string;
  recordId?: number | string;
  uuid?: string;
  runUuid?: string;
  run_uuid?: string;
  fileId?: string;
  uid?: string;
  sportType?: number;
  startTime?: number | string;
  start_time?: number | string;
  totalDistance?: number;
  totalDis?: number;
  total_distance?: number;
  validDistance?: number;
  validDis?: number;
  valid_distance?: number;
  totalTime?: number;
  total_time?: number;
  validTime?: number;
  valid_time?: number;
  calorie?: number;
  avgStepFreq?: number;
  avg_step_freq?: number;
  stepFreq?: number;
  unCompleteReason?: string;
  uncomplete_reason?: string;
  reasonList?: Array<{ complete?: boolean; reason?: string }>;
  jsonFromObs?: number;
  [key: string]: unknown;
}

/// /api/records 的外层字段在不同版本里换过名字，读取时逐个找数组。
export interface RecordsPayload {
  records?: RecordRow[];
  list?: RecordRow[];
  rows?: RecordRow[];
  data?: RecordRow[];
  items?: RecordRow[];
}

/// GET/POST /api/gates：运行期开关与配置层的「或」。
/// `fromConfig` 为真的那项在界面上不可编辑——配置级授权不能被网页撤销。
export interface GateState {
  ignoreDailyLimit?: boolean;
  ignoreCheatFlag?: boolean;
  fromConfig?: {
    ignoreDailyLimit?: boolean;
    ignoreCheatFlag?: boolean;
  };
  note?: string;
}

/// GET /api/cheat：当前账号违规名单自查，不代表账号封禁或成绩认定状态。
export interface CheatState {
  status: 'no_record' | 'flagged' | 'unknown' | 'stale';
  count?: number | null;
  reason?: string;
  appeal?: string;
  occurredAt?: string;
  rrid?: number | null;
  checkedAtMs?: number;
}

/// GET /api/accounts 的单行。身份由 /api/me 决定，这一行的 current 只作展示。
export interface Account {
  id: string;
  label?: string;
  username?: string;
  school?: string;
  current?: boolean;
  loggedIn?: boolean;
  hasPassword?: boolean;
  enabled?: boolean;
  lastSubmitMs?: number;
}

export interface AccountList {
  count: number;
  ready: number;
  accounts: Account[];
}

/// GET /api/accounts/{id}/summary。
export interface AccountSummary {
  todayKm?: number;
  todayError?: string;
  semester?: {
    validDis?: number;
    targetDis?: number;
    daysLeft?: number;
  };
  semesterError?: string;
}

/// POST /api/accounts/{id} 删除的返回。
export interface AccountRemoved {
  needConfirm?: boolean;
  warning?: string;
  remoteLogout?: boolean;
  removed?: boolean;
}

/// POST /api/accounts/login-all 的返回。
export interface LoginAllResult {
  ok: number;
  total: number;
  results?: Array<{ ok: boolean; error?: string }>;
}

/// POST /api/batch 的返回。
export interface BatchResult {
  submitted: number;
  total: number;
  results?: Array<{
    ok: boolean;
    submitted?: boolean;
    id?: string;
    recordId?: number | string;
    error?: string;
  }>;
}

/// /api/fences 与 /api/points 返回的围栏。ring 是 BD-09，ringGcj 是 GCJ-02。
export interface Fence {
  id?: string | number;
  name?: string;
  ring?: Array<[number, number]>;
  ringGcj?: Array<[number, number]>;
  fallback?: boolean;
  distance?: number;
  [key: string]: unknown;
}

/// 打卡点：gcjLat/gcjLng 是底图坐标，passed 为 null 表示还没生成轨迹。
export interface Checkpoint {
  index: number;
  gcjLat?: number;
  gcjLng?: number;
  lat?: number;
  lng?: number;
  glat?: number;
  glon?: number;
  name?: string;
  pointName?: string;
  passed?: boolean | null;
  nearest?: number | null;
  [key: string]: unknown;
}

export interface FencesResult {
  fences?: Fence[];
}

export interface PointsResult {
  fence?: Fence | null;
  points?: Checkpoint[];
  anchorFrom?: string;
}

export interface NetcheckItem {
  ok?: boolean;
  name?: string;
  ms?: number;
  detail?: string;
}

export interface NetcheckResult {
  items?: NetcheckItem[];
  hint?: string;
  version?: string;
}

export interface BlockersResult {
  polys?: Array<Array<[number, number]>>;
  saved?: number;
}

/// GET /api/starttimes 的返回。
export interface StartAt {
  startMs?: number;
  startText?: string;
  stopText?: string;
  clamped?: boolean;
}

/// POST /api/plan 的结果。字段多且部分可选，按渲染所需收窄。
export interface PlanResult {
  online?: boolean;
  fence?: Fence | null;
  checkpointTotal?: number;
  checkpointPassed?: number;
  policy?: { minDistance?: number; validTime?: number };
  actualLength?: number;
  pointCount?: number;
  coords?: Array<[number, number]>;
  checkpoints?: Checkpoint[];
  bucketCount?: number;
  avgCadence?: number;
  stepAutocorr?: number;
  trackMode?: string;
  stadiumFallback?: boolean;
  blocked?: boolean;
  issueSummary?: string;
  issues?: string[];
  logs?: string[];
  note?: string;
  duration?: number;
  [key: string]: unknown;
}

/// POST /api/run 的结果。
export interface RunResult {
  submitted?: boolean;
  recordId?: number | string;
  distance?: number;
  steps?: number;
  cadence?: number;
  obsKeys?: number;
  logs?: string[];
  [key: string]: unknown;
}

/// 今日执行状态；`status` 与后端一致。
export interface ScheduleEntry {
  status: 'pending' | 'running' | 'done' | 'failed' | 'skipped' | 'missed' | 'unknown';
  atMs: number;
  reason: string;
  summary: string;
  attempts: number;
  nextRetryMs: number;
}

/// 一个账号的定时计划；字段与后端 `Plan` 的 camelCase 序列化一致。
export interface SchedulePlan {
  uid: string;
  enabled: boolean;
  slot: string;
  daysOfWeek: string;
  startDate: string;
  endDate: string;
  targetKm: number;
  minKm: number;
  minMin: number;
  distanceLo: number;
  distanceHi: number;
  durationLo: number;
  durationHi: number;
  mode: string;
  lane: number;
  runMode: number;
  sportType: number;
  paceMin: number;
  paceMax: number;
  account?: { id: string; name?: string; username?: string; loggedIn: boolean } | null;
  today?: ScheduleEntry | null;
}

/// GET /api/schedules 的返回。
export interface ScheduleView {
  today: string;
  gapMin: number;
  dryRun: boolean;
  graceMin: number;
  plans: SchedulePlan[];
  windows: Record<string, { start: string; end: string } | null>;
  windowsDay: string;
  loadError?: string | null;
  /// 这批计划的共同窗口，页脚用来判断槽位是否越界。
  commonWindow: { start: string; end: string };
  /// 一键分散的起始时刻信息；没有启用计划时为 null。
  spreadStart?: {
    suggested: string;
    lo: string;
    hi: string;
    need: number;
    have: number;
    feasible: boolean;
  } | null;
}

/// POST /api/schedules/spread 的预览。
export interface SpreadPreview {
  gapMin: number;
  commonWindow: { start: string; end: string };
  placed: Array<{ uid: string; slot: string; slotMin: number }>;
  dropped: Array<{ uid: string; reason: string }>;
  first?: string | null;
  last?: string | null;
  capacity: number;
  startMin?: number | null;
  /// 实际使用的起始时刻；请求没给时是后端算出的默认值。
  start?: string | null;
}

/// POST /api/schedules/resample 的结果。
export interface ResampleResult {
  updated: Array<{
    uid: string;
    distanceLo: number;
    distanceHi: number;
    durationLo: number;
    durationHi: number;
  }>;
  failed: Array<{ uid: string; reason: string }>;
}

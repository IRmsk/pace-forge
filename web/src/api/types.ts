export interface HealthResponse {
  ok: boolean;
  version: string;
}

export interface MeResponse {
  id: string;
  uid: string;
  unid: string;
  name: string;
  username: string;
  school: string;
  loggedIn: boolean;
}

export interface AccountItem {
  remark?: string;
  id: string;
  username: string;
  label: string;
  name: string;
  school: string;
  uid: string;
  unid: string;
  loggedIn: boolean;
  /** 服务端否掉了这套凭据（issue #138）：本地还留着 token，但要重登。 */
  sessionInvalid?: boolean;
  /** 被否时服务端的原话，只用来显示原因。 */
  sessionError?: string;
  /** 本地是否还存着凭据，决定能不能一键重登。 */
  hasCredentials?: boolean;
  enabled: boolean;
  hasPassword: boolean;
  lastLoginMs: number;
  lastSubmitMs: number;
  cooldownLeftSec?: number;
  model?: string | null;
  cpuModel?: string;
  current: boolean;
}

export interface AccountsResponse {
  count: number;
  ready: number;
  current: string;
  accounts: AccountItem[];
}

export interface AccountSummaryResponse {
  id: string;
  todayKm?: number;
  todayCount?: number;
  todayError?: string;
  semester?: {
    sname: string;
    validDis: number;
    targetDis: number;
    validCount?: number;
    totalCount?: number;
    targetCount?: number;
    goalMethod?: number;
    daysLeft: number;
  };
  semesterError?: string;
}

export interface OverviewResponse {
  version: string;
  authEnabled: boolean;
  proxy: string | null;
  proxyDesc: string | null;
  presetCount?: number;
  accounts: {
    total: number;
    ready: number;
    needLogin: number;
    disabled: number;
    cooling: number;
  };
  current: {
    id: string;
    uid: string;
    username: string;
    label: string;
    name: string;
    school: string;
    loggedIn: boolean;
    lastLoginMs: number;
    lastSubmitMs: number;
    cooldownLeftSec: number;
    model: string | null;
    cpuModel: string;
  } | null;
  currentCpu: string;
  submissions: {
    pending: number;
    accepted: number;
    rejected: number;
  };
}

export interface EgressIpResponse {
  ok: boolean;
  ip?: string;
  source?: string;
  proxy: string | null;
}

export interface GmtTimeResponse {
  serverMs: number;
  localMs: number;
  offsetMs: number;
  driftWarn: boolean;
}

export interface SemesterResponse {
  summary?: {
    sname: string;
    semesterDis: number;
    semesterValidDis: number;
    semesterCount: number;
    semesterValidCount: number;
    validRatio: number;
    text: string;
  };
  summaryError?: string;
  goal?: {
    targetDis: number;
    targetCount: number;
    daysLeft: number;
    inTerm: boolean;
    goalMethod: number;
  };
  goalError?: string;
}

export interface FenceItem {
  id?: string | number;
  name: string;
  ring: [number, number][];
  ringGcj?: [number, number][];
  anchorGcj?: [number, number] | null;
  allPolygonsGcj?: [number, number][][];
  fallback?: boolean;
  distance?: number;
}

export interface CheckpointItem {
  index?: number;
  lat: number;
  lng: number;
  gcjLat?: number;
  gcjLng?: number;
  name?: string;
  isFixed?: number;
  passed?: boolean;
  distM?: number;
}

export interface PointsResponse {
  count: number;
  points: CheckpointItem[];
  fence: FenceItem | null;
  anchorFrom: string;
  distance: number;
}

/** 一个被轨迹经过的点位：`index` 是 1-based 序号（与地图徽标 / 日志 `#N` 同套），`first` 是首次经过的采样点下标。 */
export interface PointOrderEntry {
  index: number;
  first: number;
}

export interface PlanIssue {
  severity?: 'fatal' | 'warn' | 'info' | string;
  code?: string;
  message?: string;
}

export interface PlanResponse {
  ok?: boolean;
  error?: string;
  online?: boolean;
  distance?: number;
  duration?: number;
  actualLength?: number;
  pointCount?: number;
  bucketCount?: number;
  avgCadence?: number;
  stepAutocorr?: number;
  autocorr?: number;
  trackMode?: string;
  stadiumFallback?: boolean;
  blocked?: boolean;
  fatalCount?: number;
  warnCount?: number;
  infoCount?: number;
  issueSummary?: string;
  issues?: (PlanIssue | string)[];
  issueItems?: PlanIssue[];
  policy?: {
    minDistance: number;
    validTime: number;
    minRunTime?: number;
    dailyCapM?: number;
    paceRange?: [number, number] | null;
    stepRange?: [number, number] | null;
  };
  fence?: FenceItem | null;
  checkpoints?: CheckpointItem[];
  checkpointPassed?: number;
  checkpointTotal?: number;
  /** 被轨迹经过的点位及其首次经过下标（与 `[point-order]` 日志同源）。 */
  pointOrder?: PointOrderEntry[];
  coords?: [number, number][];
  logs?: string[];
  note?: string;
}

export interface RecommendResponse {
  distance: number;
  minSafeDistance: number;
  paceMin: number;
  paceMax: number;
  durationMin: number;
  steps: number | null;
  autoDur: boolean;
  naturalJitter: boolean;
  altMin: number;
  altMax: number;
  altSource: 'history' | 'geo' | 'default' | string;
  whenMode: 'now' | 'at' | 'ago' | 'rand';
  atTime: string;
  daysAgo: number;
  agoMin: number;
  startTimeNote: string;
  lane: number;
  preferRoads: boolean;
  recommendedMode?: 'free' | 'stadium' | 'stadium_spatial' | 'draw' | null;
  requiresPointOrder?: boolean | null;
  suggestReverse: boolean;
  anchor?: {
    lat: number;
    lng: number;
    coord: 'gcj02' | 'bd09' | 'wgs84';
    source: string;
  } | null;
  policySource: 'live' | 'outdoor_fallback' | 'default' | string;
  policyNote: string;
  strideRelaxed: boolean;
  historyUsed: boolean;
  policy: {
    minDistance: number;
    minRunTime: number;
    dailyCapM: number;
    validTime: number;
    paceFast: number;
    paceSlow: number;
    stepBottom: number;
    stepTop: number;
    frozen: boolean;
  };
  expected: {
    avgPaceSec: number;
    bodyPaceSec: number;
    cadence: number;
    strideM: number;
    startupSec: number;
  };
  reasons: string[];
}

export interface RunResponse {
  submitted: boolean;
  recordId?: string | number | null;
  distance: number;
  steps: number;
  cadence: number;
  obsKeys?: number;
  logs?: string[];
}

export interface BatchResultItem {
  id: string;
  ok: boolean;
  submitted?: boolean;
  recordId?: string | number | null;
  error?: string;
}

export interface BatchResponse {
  total: number;
  submitted: number;
  results: BatchResultItem[];
}

export interface CheatResponse {
  status: 'no_record' | 'flagged' | 'unknown' | 'stale';
  label: string;
  count: number | null;
  reason: string | null;
  appeal: string | null;
  occurredAt: string | null;
  rrid: number | null;
  checkedAtMs: number;
  listCount: number;
}

export interface SubmissionAttempt {
  uuid: string;
  startMs: number;
  stopMs: number;
  state: 'pending' | 'accepted' | 'rejected';
  rrid: number | null;
}

export interface SubmissionsResponse {
  uid: string;
  pending: number;
  accepted: number;
  rejected: number;
  items: SubmissionAttempt[];
}

export interface AuditResponse {
  tracksLoaded: number;
  metrics: {
    count: number;
    spanDays: number;
    streakBest: number;
    streakCur: number;
    hour: number;
    hourShare: number;
    distMean: number;
    distCv: number;
    paceMean: number;
    paceText: string;
    paceCv: number;
    nearMidnight: number;
    tzDesc: string;
  };
  findings: { code: string; level: 'info' | 'warn'; text: string }[];
  suggestions: string[];
  pairs: {
    aIndex: number;
    bIndex: number;
    aRrid: number;
    bRrid: number;
    overlap: number;
    reversed: boolean;
  }[];
}

export interface AiSportItem {
  id: number;
  name: string;
}

export interface DeviceFingerprint {
  deviceName: string;
  cpuModel: string;
  osVersion: string;
  physicPixel: string;
  logicPixel: string;
  deviceIdMasked: string;
  appVersion: string;
  appInstallTime: number;
  appUpdateTime: number;
  releaseYear: number;
  curated: boolean;
  brand: string;
  marketingName: string;
  abiFallback: boolean;
}

export interface CuratedDeviceItem {
  model: string;
  brand: string;
  name: string;
  platform: string;
  soc: string;
  socName: string;
  osVersion: string;
  physicPixel: string;
  logicPixel: string;
  releaseYear: number;
}

export interface DeviceResponse {
  scope: string;
  model: string | null;
  cpuModel: string;
  abiFallback: boolean;
  catalogHit: { name: string; brand: string; codename: string } | null;
  devices: number;
  fingerprint?: DeviceFingerprint;
  health?: {
    abiFallback: boolean;
    genericName: boolean;
    duplicateAccounts: string[];
    warnings: string[];
  };
  accountCount?: number;
  unboundCount?: number;
  curated?: CuratedDeviceItem[];
  results: {
    model: string;
    name: string;
    brand: string;
    codename: string;
    hasSoc?: boolean;
    soc?: string | null;
  }[];
  brands?: { name: string; count: number }[];
  platforms?: { code: string; soc: string; name: string; vendor: string }[];
  suggested?: { model: string; name: string; brand: string }[];
}

export interface DeviceAutoResponse {
  model?: string;
  name?: string;
  brand?: string;
  cpuModel?: string;
  fingerprint?: DeviceFingerprint;
  total?: number;
  assigned?: number;
  skipped?: number;
  items?: {
    id: string;
    label: string;
    model: string;
    brand: string;
    name: string;
    cpuModel: string;
    osVersion: string;
  }[];
  note: string;
}

export interface StartTimePreview {
  mode: string;
  startMs: number;
  stopMs: number;
  startText: string;
  stopText: string;
  clamped: boolean;
  durationSec: number;
  nowText: string;
}

export interface NetCheckResponse {
  overpass?: { ok: boolean; ms?: number; host?: string; error?: string };
  amap?: { ok: boolean; ms?: number; status?: number; error?: string };
  [key: string]: unknown;
}

export interface RoutePreset {
  id: string;
  name: string;
  sportType: 1 | 4;
  mode: 'free' | 'stadium' | 'stadium_spatial' | 'draw';
  lane: number;
  distance: number;
  paceMin: number;
  paceMax: number;
  altMin?: number;
  altMax?: number;
  centerLat?: number;
  centerLng?: number;
  endLat?: number;
  endLng?: number;
  noRoads: boolean;
  customPath: [number, number][];
  updatedAtMs: number;
}

export interface BackupExportResponse {
  filename: string;
  content: string;
  summary: {
    accounts: number;
    deviceIds: number;
    deviceModels: number;
    blockers: number;
    presets: number;
    hasProxy: boolean;
  };
}

export interface BackupImportResponse {
  importedAccounts: number;
  restoredDeviceIds: number;
  restoredModels: number;
  restoredBlockers: number;
  restoredPresets: number;
  /** 导入前快照目录，失败可据它回滚。 */
  snapshot?: string | null;
}

export interface GatesResponse {
  ignoreDailyLimit: boolean;
  ignoreCheatFlag: boolean;
  fromConfig: {
    ignoreDailyLimit: boolean;
    ignoreCheatFlag: boolean;
  };
  note?: string;
}

/* ---------- 内置定时调度（主干 #125，接口口径见 src/web/schedule.rs） ---------- */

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
  account?: { id: string; label: string; name: string; loggedIn: boolean } | null;
  today?: {
    status: string;
    atMs: number;
    reason: string;
    summary: string;
    attempts: number;
    nextRetryMs: number;
  } | null;
}

export interface SchedulesResponse {
  today: string;
  gapMin: number;
  graceMin: number;
  dryRun: boolean;
  plans: SchedulePlan[];
  windows: Record<string, { start: string; end: string } | null>;
  windowsDay: string;
  loadError: string | null;
  commonWindow: { start: string; end: string };
  spreadStart: {
    suggested: string;
    lo: string;
    hi: string;
    need: number;
    have: number;
    feasible: boolean;
  } | null;
}

export interface SpreadPreview {
  /** 预览时请求里的 `plans` 没解析成功，后端沿用了已保存的计划。 */
  plansError?: string | null;
  gapMin: number;
  commonWindow: { start: string; end: string };
  placed: { uid: string; slot: string; slotMin: number }[];
  dropped: { uid: string; reason: string }[];
  first: string | null;
  last: string | null;
  capacity: number;
  startMin: number | null;
  start: string | null;
}

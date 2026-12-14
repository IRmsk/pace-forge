#![allow(
    clippy::cast_precision_loss,
    reason = "整数转浮点是分钟与公里的口径，值域远小于 2^53"
)]
#![allow(
    clippy::cast_possible_truncation,
    reason = "分钟取整发生在槽位与时长上，一天最多 1440 分钟"
)]
#![allow(
    clippy::doc_markdown,
    reason = "文档里这些是专有名词和路径，加反引号会把正文切碎"
)]
#![allow(
    clippy::items_after_statements,
    reason = "局部 use 只服务于紧邻的几行，提到顶部会让可信范围变大"
)]
#![allow(
    clippy::assert_is_empty,
    reason = "断言统一写成 assert! 形态，与相邻的布尔断言保持一致"
)]
#![allow(
    clippy::cast_sign_loss,
    reason = "百分位下标由 0..=1 的比例算出，取整后不可能是负数"
)]
#![allow(
    clippy::implicit_hasher,
    reason = "窗口表由 State 与命令行直接构造，不换哈希器"
)]
#![allow(
    clippy::too_many_lines,
    reason = "排程、幂等检查和执行分流各自是一段平铺流程，切开反而看不出顺序"
)]

//! 账号提交时刻的排程与定时执行。
//!
//! # 问题
//!
//! n 个账号要提交跑步记录，一次提交只占一个时刻。每个账号只能在学校下发的
//! 时段内提交，而这个时段还要扣掉记录自身的时长——记录的起跑时刻是「提交
//! 时刻往回推 时长 + 5 秒」，起跑也得在窗口里。于是每个账号有一个可提交区间：
//!
//! ```text
//! lo_i = 窗口起点 + 时长_i + 5 秒
//! hi_i = 窗口终点 − 5 秒
//! ```
//!
//! 同一台机器上两次提交必须错开 gap 分钟，同一个出口 IP 不能同一秒打两个请求。
//! 问最多能排下多少个账号，分别排在什么时刻。
//!
//! 记录区间本身可以重叠：两个账号的记录落在同一时段，等于两个人在操场上同时
//! 跑步，服务端拿到的只是两条独立报文，没有任何字段能表达「我和另一条重叠了」。
//! 要错开的只有提交这个动作。
//!
//! # 解法
//!
//! 时间游标 + 小顶堆（按 hi_i 排序）：
//!
//! 1. t ← 所有 lo_i 的最小值
//! 2. 反复：
//!    1. 把所有 lo_i ≤ t 的未排账号压进堆
//!    2. 堆空 → t ← 剩余账号里最小的 lo_i，回到 2.1
//!    3. 弹出 hi_i 最小的账号
//!    4. t > hi_i → 该账号排不下，丢弃
//!    5. 否则 slot_i ← t，t ← t + gap
//!
//! 每个账号入堆出堆各一次，O(n log n)。
//!
//! # 为什么选 hi 最小的
//!
//! 交换论证：某时刻 t，最优解选了 A，堆顶是 B（hi_B ≤ hi_A），B 在原解里排在
//! T ≥ t。B 挪到 t：t ≤ T ≤ hi_B，放得下；A 挪到 T：T ≤ hi_A 是原解前提，
//! 放得下。条数不变，所以每步取 hi 最小不丢解。

use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

use crate::api::policy;
use crate::api::start_time;
use crate::error::{Error, ErrorKind};
use crate::web::state::Shared;

/// 提交间隔默认值（分钟）。只为让两次提交不落在同一秒。
pub const GAP_MIN_DEFAULT: i64 = 5;
/// 槽位超过宽限仍未执行就记 `missed`（分钟）。
pub const GRACE_MIN_DEFAULT: i64 = 90;
/// 单账号提交静默窗口（秒），与服务端 `10603` 口径一致。
pub const SILENCE_SEC: i64 = 600;
/// 状态目录只保留最近多少天。
pub const STATE_KEEP_DAYS: usize = 14;
/// 调度 tick 间隔（秒）。
const TICK_SEC: u64 = 20;
/// 没有历史记录时用的中位里程（公里）。
pub const FALLBACK_DISTANCE_KM: f64 = 4.03;
/// 没有历史记录时用的中位时长（分钟）。
pub const FALLBACK_DURATION_MIN: f64 = 25.9;
/// 拿不到任何窗口时的兜底交付时段（分钟，从 00:00 起算）。
const FALLBACK_WINDOW: Window = Window {
    start_min: 6 * 60 + 30,
    end_min: 22 * 60,
};

/// 学校下发的有效时段（本地时间，分钟从 00:00 起算）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Window {
    /// 窗口起点（分钟）。
    pub start_min: i64,
    /// 窗口终点（分钟）。
    pub end_min: i64,
}

/// 一个账号的定时计划。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Plan {
    /// 账号 id（`Book::accounts[].id`）。
    pub uid: String,
    /// 是否启用。停用后保留全部配置。
    pub enabled: bool,
    /// 槽位，即提交时刻 `HH:MM`。
    pub slot: String,
    /// 哪几天跑，`1-7` / `1-5` / `6,7`；1=周一，7=周日。
    pub days_of_week: String,
    /// 生效起始日 `YYYY-MM-DD`；空表示不限。
    pub start_date: String,
    /// 生效截止日 `YYYY-MM-DD`；空表示不限。
    pub end_date: String,
    /// 学期目标里程（公里），达到即停；0 表示不限。
    pub target_km: f64,
    /// 学校要求的最低里程（公里）。
    pub min_km: f64,
    /// 学校要求的最短时长（分钟）。
    pub min_min: f64,
    /// 距离区间下界（公里）。
    pub distance_lo: f64,
    /// 距离区间上界（公里）。
    pub distance_hi: f64,
    /// 时长区间下界（分钟）。
    pub duration_lo: f64,
    /// 时长区间上界（分钟）。
    pub duration_hi: f64,
    /// 跑法：`free` / `draw` / `stadium` / `stadium_spatial`。
    pub mode: String,
    /// 操场道次 1~8。
    pub lane: i64,
    /// 1 计分 / 2 自由。
    pub run_mode: i64,
    /// 运动类型，默认 1（跑步）。
    pub sport_type: i64,
    /// 配速下界（分/公里，快的一端）。
    pub pace_min: f64,
    /// 配速上界（分/公里，慢的一端）。
    pub pace_max: f64,
}

impl Default for Plan {
    fn default() -> Self {
        Self {
            uid: String::new(),
            enabled: true,
            slot: "07:00".into(),
            days_of_week: "1-7".into(),
            start_date: String::new(),
            end_date: String::new(),
            target_km: 0.0,
            min_km: 1.0,
            min_min: 20.0,
            distance_lo: 3.6,
            distance_hi: 4.4,
            duration_lo: 20.0,
            duration_hi: 34.0,
            mode: "stadium_spatial".into(),
            lane: 1,
            run_mode: 1,
            sport_type: 1,
            pace_min: 4.0,
            pace_max: 9.0,
        }
    }
}

/// 计划文件内容。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ScheduleConfig {
    /// 全局提交间隔（分钟）。
    pub gap_min: i64,
    /// 干跑：只算不提交。
    pub dry_run: bool,
    /// 槽位超过这么多分钟仍未执行就记 `missed`。
    pub grace_min: i64,
    /// 账号计划。
    pub plans: Vec<Plan>,
}

impl Default for ScheduleConfig {
    fn default() -> Self {
        Self {
            gap_min: GAP_MIN_DEFAULT,
            dry_run: false,
            grace_min: GRACE_MIN_DEFAULT,
            plans: Vec::new(),
        }
    }
}

/// 某天某账号的执行记录。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Entry {
    /// `pending` / `running` / `done` / `failed` / `skipped` / `missed` / `unknown`。
    pub status: String,
    /// 实际执行时刻（毫秒戳）。
    pub at_ms: i64,
    /// 失败原因摘要。
    pub reason: String,
    /// 成功时的结果摘要，例如 `4.12 km / 24:00 / 6'03"`。
    pub summary: String,
    /// 已尝试次数，终态也保留。
    pub attempts: i64,
    /// 下次重试时刻（毫秒）；只对 `pending` 有意义。
    pub next_retry_ms: i64,
}

impl Default for Entry {
    fn default() -> Self {
        Self {
            status: "pending".into(),
            at_ms: 0,
            reason: String::new(),
            summary: String::new(),
            attempts: 0,
            next_retry_ms: 0,
        }
    }
}

impl Entry {
    /// 终态：今天不再触发。
    fn terminal(&self) -> bool {
        matches!(
            self.status.as_str(),
            "done" | "skipped" | "failed" | "missed" | "unknown"
        )
    }
}

/// 状态文件内容：日期 → 账号 → 执行记录。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ScheduleState {
    /// 最近若干天的执行记录。
    pub days: BTreeMap<String, BTreeMap<String, Entry>>,
}

impl ScheduleState {
    /// 只留最近 [`STATE_KEEP_DAYS`] 天。
    fn prune(&mut self, today: &str) {
        while self.days.len() > STATE_KEEP_DAYS {
            let Some(first) = self.days.keys().next().cloned() else {
                break;
            };
            if first.as_str() >= today {
                break;
            }
            self.days.remove(&first);
        }
    }

    /// 服务重启时还挂着 `running` 的，改成 `unknown`。
    ///
    /// 不自动重试：那次提交可能已经成功，重试就是第二条记录。
    fn fail_running(&mut self) -> bool {
        let mut changed = false;
        for entries in self.days.values_mut() {
            for entry in entries.values_mut() {
                if entry.status == "running" {
                    entry.status = "unknown".into();
                    entry.reason = "服务重启时正在执行".into();
                    entry.next_retry_ms = 0;
                    changed = true;
                }
            }
        }
        changed
    }

    fn entry(&self, day: &str, uid: &str) -> Option<&Entry> {
        self.days.get(day).and_then(|m| m.get(uid))
    }

    fn entry_mut(&mut self, day: &str, uid: &str) -> &mut Entry {
        self.days
            .entry(day.to_string())
            .or_default()
            .entry(uid.to_string())
            .or_default()
    }
}

/// 进程内的调度状态：配置、当日执行记录、窗口缓存和提交闸门。
pub(crate) struct Runtime {
    pub(crate) config: ScheduleConfig,
    pub(crate) state: ScheduleState,
    /// 计划文件解析失败时的原因；非空时调度器整体不动作。
    pub(crate) load_error: Option<String>,
    /// 账号 → 学校窗口；`None` 表示拉了但拿不到。
    pub(crate) windows: HashMap<String, Option<Window>>,
    /// 窗口缓存所属日期。
    pub(crate) windows_day: String,
    /// 本进程最近一次调度提交的时刻；跨重启不保留，重启后由 `last_submit_ms` 兜底。
    pub(crate) last_run_ms: i64,
    /// 串行提交闸门：调度器与「立即执行」共用。
    pub(crate) gate: Arc<Mutex<()>>,
}

impl Runtime {
    /// 空运行态，不碰磁盘；测试与 `restore` 共用。
    pub(crate) fn empty() -> Self {
        Self {
            config: ScheduleConfig::default(),
            state: ScheduleState::default(),
            load_error: None,
            windows: HashMap::new(),
            windows_day: String::new(),
            last_run_ms: 0,
            gate: Arc::new(Mutex::new(())),
        }
    }

    /// 从磁盘恢复。配置坏了只记错误，不覆盖原文件。
    pub(crate) fn restore() -> Self {
        let (config, load_error) = match load_config() {
            Ok(c) => (c, None),
            Err(e) => {
                eprintln!("! [schedule] 计划文件解析失败，调度器不动作: {e}");
                (ScheduleConfig::default(), Some(e.to_string()))
            }
        };
        let mut state = match load_state() {
            Ok(s) => s,
            Err(e) => {
                eprintln!("! [schedule] 状态文件解析失败，按空状态启动: {e}");
                ScheduleState::default()
            }
        };
        let today = today_key(now_ms());
        state.prune(&today);
        if state.fail_running() {
            // 尽力落盘；失败也不阻止启动。
            if let Err(e) = save_state(&state) {
                eprintln!("! [schedule] 回写 unknown 状态失败: {e}");
            }
        }
        Self {
            config,
            state,
            load_error,
            ..Self::empty()
        }
    }
}

/// 计划文件路径：`data_dir()/schedule.json`。
#[must_use]
pub fn config_path() -> PathBuf {
    crate::api::session::data_dir().join("schedule.json")
}

/// 状态文件路径：`data_dir()/schedule-state.json`。
#[must_use]
pub fn state_path() -> PathBuf {
    crate::api::session::data_dir().join("schedule-state.json")
}

/// 读计划文件。文件不存在返回默认空配置。
///
/// # Errors
///
/// 文件存在但 JSON 不合法时返回 [`Error`]；调用方据此整体停手。
pub fn load_config() -> Result<ScheduleConfig, Error> {
    load_config_from(&config_path())
}

/// 写计划文件（临时文件 + 改名，权限 0600）。
///
/// # Errors
///
/// 目录或文件不可写时返回 [`Error`]。
pub fn save_config(config: &ScheduleConfig) -> Result<(), Error> {
    save_config_to(&config_path(), config)
}

/// 读状态文件。文件不存在返回空状态。
///
/// # Errors
///
/// 文件存在但 JSON 不合法时返回 [`Error`]。
pub fn load_state() -> Result<ScheduleState, Error> {
    load_state_from(&state_path())
}

/// 写状态文件（临时文件 + 改名，权限 0600）。
///
/// # Errors
///
/// 目录或文件不可写时返回 [`Error`]。
pub fn save_state(state: &ScheduleState) -> Result<(), Error> {
    save_state_to(&state_path(), state)
}

fn load_config_from(path: &Path) -> Result<ScheduleConfig, Error> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Ok(ScheduleConfig::default());
    };
    serde_json::from_str(&text).map_err(|e| {
        ErrorKind::client(format!(
            "计划文件 {} 解析失败: {e}；修好或删掉它，调度器才会继续",
            path.display()
        ))
    })
}

fn save_config_to(path: &Path, config: &ScheduleConfig) -> Result<(), Error> {
    let text = serde_json::to_string_pretty(config)?;
    write_private(path, text.as_bytes())
}

fn load_state_from(path: &Path) -> Result<ScheduleState, Error> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Ok(ScheduleState::default());
    };
    serde_json::from_str(&text)
        .map_err(|e| ErrorKind::client(format!("状态文件 {} 解析失败: {e}", path.display())))
}

fn save_state_to(path: &Path, state: &ScheduleState) -> Result<(), Error> {
    let text = serde_json::to_string_pretty(state)?;
    write_private(path, text.as_bytes())
}

fn write_private(path: &Path, data: &[u8]) -> Result<(), Error> {
    if let Some(dir) = path.parent() {
        crate::api::session::ensure_dir(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    crate::api::session::write_file_private(&tmp, data)?;
    std::fs::rename(&tmp, path)
        .map_err(|e| ErrorKind::client(format!("替换 {} 失败: {e}", path.display())))?;
    Ok(())
}

/// 一键分散的输入项：一个账号的可提交区间。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpreadItem {
    /// 账号 id。
    pub uid: String,
    /// 可提交下界（分钟，从 00:00 起算）。
    pub lo: i64,
    /// 可提交上界（分钟，从 00:00 起算）。
    pub hi: i64,
}

/// 排进去的账号。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placed {
    /// 账号 id。
    pub uid: String,
    /// 提交时刻（分钟，从 00:00 起算）。
    pub slot: i64,
}

/// 排不下或超容量的账号。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dropped {
    /// 账号 id。
    pub uid: String,
    /// 排不下的原因。
    pub reason: String,
}

/// 一键分散的结果。
#[derive(Debug, Clone, Default)]
pub struct SpreadOutcome {
    /// 排进去的账号，按提交时刻升序。
    pub placed: Vec<Placed>,
    /// 排不下的账号。
    pub dropped: Vec<Dropped>,
    /// 容量上限：`(maxHi − minLo) / gap + 1`，超过一定排不下。
    pub capacity: i64,
}

/// 时间游标 + 小顶堆求最多能排下多少账号。
///
/// 见模块文档的算法说明。`gap_min` 小于 1 时按 1 算。
#[must_use]
pub fn spread(gap_min: i64, items: &[SpreadItem]) -> SpreadOutcome {
    let gap = gap_min.max(1);
    let mut out = SpreadOutcome::default();
    if items.is_empty() {
        return out;
    }

    let min_lo = items.iter().map(|i| i.lo).min().unwrap_or(0);
    let max_hi = items.iter().map(|i| i.hi).max().unwrap_or(0);
    out.capacity = (max_hi - min_lo) / gap + 1;

    let mut order: Vec<usize> = (0..items.len()).collect();
    order.sort_by_key(|&i| (items[i].lo, items[i].hi, i));

    let mut cursor = items[order[0]].lo;
    let mut next = 0usize;
    // (hi, 下标)：弹出 hi 最小的。
    let mut heap: BinaryHeap<Reverse<(i64, usize)>> = BinaryHeap::new();

    loop {
        while next < order.len() && items[order[next]].lo <= cursor {
            let idx = order[next];
            heap.push(Reverse((items[idx].hi, idx)));
            next += 1;
        }
        let Some(Reverse((hi, idx))) = heap.pop() else {
            if next >= order.len() {
                break;
            }
            cursor = items[order[next]].lo;
            continue;
        };
        if cursor > hi {
            out.dropped.push(Dropped {
                uid: items[idx].uid.clone(),
                reason: format!(
                    "可提交区间 {}–{} 已被占满",
                    fmt_min(items[idx].lo),
                    fmt_min(hi)
                ),
            });
        } else {
            out.placed.push(Placed {
                uid: items[idx].uid.clone(),
                slot: cursor,
            });
            cursor += gap;
        }
    }
    out
}

/// 采样时长的上界：区间上界、最远距离按最快配速、学校最短时长三者取大。
///
/// 采样的时长只落在 `[duration_lo, duration_hi]` 里，之后会被配速区间夹住：
/// 配速低于下界（太快）时按时长 `距离 × 最快配速` 拉长，这才是可能超过区间
/// 上界的那一步。取大之后，排程留出的时长一定装得下任何一次采样。
#[must_use]
pub fn max_duration_min(plan: &Plan) -> f64 {
    let pace_fast = plan.pace_min.min(plan.pace_max);
    plan.duration_hi
        .max(plan.distance_hi * pace_fast)
        .max(plan.min_min)
}

/// 把一个计划换成一个可提交区间。
///
/// 下界按 [`max_duration_min`] 算：执行时才在时长区间里采样，只有用最长的
/// 那个才能保证任何一次采样都不会把起跑推回窗口外。下界与上界各留 5 分钟，
/// 与文档 4.3 一致。
#[must_use]
pub fn plan_bounds(plan: &Plan, window: Window) -> (i64, i64) {
    let lo = window.start_min + max_duration_min(plan).ceil() as i64 + 5;
    let hi = window.end_min - 5;
    (lo, hi)
}

/// 每条启用计划的可提交区间；拿不到窗口的账号按共同窗口算。
fn spread_items(
    config: &ScheduleConfig,
    windows: &HashMap<String, Option<Window>>,
    common: Window,
    start_min: Option<i64>,
) -> Vec<SpreadItem> {
    let mut items = Vec::new();
    for plan in config.plans.iter().filter(|p| p.enabled) {
        let window = windows.get(&plan.uid).copied().flatten().unwrap_or(common);
        let (lo, hi) = plan_bounds(plan, window);
        let mut item = SpreadItem {
            uid: plan.uid.clone(),
            lo,
            hi,
        };
        clamp_item_lo(&mut item, start_min);
        items.push(item);
    }
    items
}

fn common_of(config: &ScheduleConfig, windows: &HashMap<String, Option<Window>>) -> Window {
    common_window(
        &config
            .plans
            .iter()
            .map(|p| windows.get(&p.uid).copied().flatten())
            .collect::<Vec<_>>(),
    )
}

/// 这批计划的共同窗口：取出现次数最多的，没有就退回 06:30–22:00。
#[must_use]
pub fn common_window_of(
    config: &ScheduleConfig,
    windows: &HashMap<String, Option<Window>>,
) -> Window {
    common_of(config, windows)
}

/// 一键分散的起始时刻信息：默认值、可用区间与整队需要的跨度。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StartWindow {
    /// 默认起始时刻：所有启用计划里最早的可用下界。
    pub suggested: i64,
    /// 可用区间的下界：所有可用下界的最大值，早于它没有意义。
    pub lo: i64,
    /// 可用区间的上界：最紧的上界减去排队跨度。
    pub hi: i64,
    /// 排开全部账号需要的分钟数 `(n − 1) · gap`。
    pub need: i64,
    /// 区间宽度 `min_hi − max_lo`；小于 `need` 就一定排不下。
    pub have: i64,
}

impl StartWindow {
    /// 可用区间非空，即这套槽位能排下全部启用计划。
    #[must_use]
    pub fn feasible(&self) -> bool {
        self.lo <= self.hi
    }
}

/// 算出起始时刻的可用区间与默认值；没有启用计划时返回 `None`。
#[must_use]
pub fn start_window(
    config: &ScheduleConfig,
    windows: &HashMap<String, Option<Window>>,
) -> Option<StartWindow> {
    let common = common_of(config, windows);
    let items = spread_items(config, windows, common, None);
    if items.is_empty() {
        return None;
    }
    let suggested = items.iter().map(|i| i.lo).min()?;
    let max_lo = items.iter().map(|i| i.lo).max()?;
    let min_hi = items.iter().map(|i| i.hi).min()?;
    let need =
        i64::try_from(items.len().saturating_sub(1)).unwrap_or(i64::MAX) * config.gap_min.max(1);
    Some(StartWindow {
        suggested,
        lo: max_lo,
        hi: min_hi - need,
        need,
        have: min_hi - max_lo,
    })
}

/// 一键分散的默认起始时刻：所有启用计划里最早的可用下界。
///
/// 同校 06:30 窗口、24 分钟时长得 06:59；没有启用计划时返回 `None`。
#[must_use]
pub fn default_spread_start(
    config: &ScheduleConfig,
    windows: &HashMap<String, Option<Window>>,
) -> Option<i64> {
    start_window(config, windows).map(|w| w.suggested)
}

/// 跑一次一键分散，返回共同窗口与结果。`start_min` 给出时所有下界都不早于它。
#[must_use]
pub fn plan_spread(
    config: &ScheduleConfig,
    windows: &HashMap<String, Option<Window>>,
    gap_min: i64,
    start_min: Option<i64>,
) -> (Window, SpreadOutcome) {
    let common = common_of(config, windows);
    let items = spread_items(config, windows, common, start_min);
    (common, spread(gap_min, &items))
}

/// 从一组窗口里挑一个共同窗口：取出现次数最多的，没有就退回 06:30–22:00。
#[must_use]
pub fn common_window(windows: &[Option<Window>]) -> Window {
    let mut counts: HashMap<(i64, i64), usize> = HashMap::new();
    for w in windows.iter().flatten() {
        *counts.entry((w.start_min, w.end_min)).or_default() += 1;
    }
    counts.into_iter().max_by_key(|&(_, n)| n).map_or(
        FALLBACK_WINDOW,
        |((start_min, end_min), _)| Window { start_min, end_min },
    )
}

/// 起跳时刻之后的第一个可用槽位下限（界面「起始时刻」输入用）。
pub fn clamp_item_lo(item: &mut SpreadItem, start_min: Option<i64>) {
    if let Some(start) = start_min {
        item.lo = item.lo.max(start);
    }
}

/// `HH:MM[:SS]` → 分钟（从 00:00 起算）。
#[must_use]
pub fn parse_hms_minutes(s: &str) -> Option<i64> {
    let mut it = s.trim().split(':');
    let h: i64 = it.next()?.parse().ok()?;
    let m: i64 = it.next()?.parse().ok()?;
    if !(0..=23).contains(&h) || !(0..=59).contains(&m) {
        return None;
    }
    if let Some(sec) = it.next() {
        let sec: i64 = sec.parse().ok()?;
        if !(0..=59).contains(&sec) {
            return None;
        }
    }
    Some(h * 60 + m)
}

/// 分钟 → `HH:MM`。
#[must_use]
pub fn fmt_min(min: i64) -> String {
    let min = min.rem_euclid(24 * 60);
    format!("{:02}:{:02}", min / 60, min % 60)
}

fn now_ms() -> i64 {
    crate::crypto::envelope::now_ms()
}

fn tz_min() -> i64 {
    start_time::default_tz_offset_min()
}

/// 本地日期键 `YYYY-MM-DD`。
#[must_use]
pub fn today_key(now_ms: i64) -> String {
    start_time::format_ms(now_ms, tz_min())
        .split(' ')
        .next()
        .unwrap_or("1970-01-01")
        .to_string()
}

fn local_day_ms(now_ms: i64) -> i64 {
    (now_ms + tz_min() * 60_000).div_euclid(86_400_000)
}

#[cfg(test)]
fn local_minute_of_day(now_ms: i64) -> i64 {
    (now_ms + tz_min() * 60_000).rem_euclid(86_400_000) / 60_000
}

fn date_to_days(s: &str) -> Option<i64> {
    let mut it = s.split('-');
    let y: i64 = it.next()?.parse().ok()?;
    let m: u32 = it.next()?.parse().ok()?;
    let d: u32 = it.next()?.parse().ok()?;
    if it.next().is_some() || !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    Some(start_time::days_from_civil(y, m, d))
}

/// ISO 星期：1=周一 … 7=周日。
fn iso_weekday(days: i64) -> i64 {
    (days + 3).rem_euclid(7) + 1
}

/// `1-7` / `1,2,3` / `6,7` 是否包含某天。
#[must_use]
pub fn days_of_week_match(expr: &str, weekday: i64) -> bool {
    for part in expr.split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        if let Some((a, b)) = part.split_once('-') {
            if let (Ok(a), Ok(b)) = (a.trim().parse::<i64>(), b.trim().parse::<i64>())
                && a <= weekday
                && weekday <= b
            {
                return true;
            }
        } else if part.parse::<i64>().ok() == Some(weekday) {
            return true;
        }
    }
    false
}

/// 今天是否在这条计划的生效范围里（日期区间 + 星期）。
#[must_use]
pub fn plan_active_on(plan: &Plan, day: &str) -> bool {
    let Some(days) = date_to_days(day) else {
        return false;
    };
    if !plan.start_date.is_empty() {
        match date_to_days(&plan.start_date) {
            Some(start) if days >= start => {}
            _ => return false,
        }
    }
    if !plan.end_date.is_empty() {
        match date_to_days(&plan.end_date) {
            Some(end) if days <= end => {}
            _ => return false,
        }
    }
    days_of_week_match(&plan.days_of_week, iso_weekday(days))
}

/// 采样一次执行参数。
///
/// 距离用三次平均（向区间中部聚），时长均匀；最后按最短时长与配速区间夹住。
/// 种子只用日期：同一天重试必须得到同一组参数，不能重试一次换一个里程。
#[must_use]
pub fn sample_params(plan: &Plan, day: &str) -> (f64, f64) {
    let seed = |tag: &str| start_time::seeded_unit(&format!("{}-{day}-{tag}", plan.uid));
    let d = (seed("d1") + seed("d2") + seed("d3")) / 3.0;
    let lo = plan.distance_lo.min(plan.distance_hi);
    let hi = plan.distance_lo.max(plan.distance_hi);
    let distance = lo + d * (hi - lo);
    let distance = (distance * 100.0).round() / 100.0;

    let dlo = plan.duration_lo.min(plan.duration_hi);
    let dhi = plan.duration_lo.max(plan.duration_hi);
    let mut duration = dlo + seed("t") * (dhi - dlo);

    // 配速区间先把采样夹到能过服务端校验的范围，再抬到学校最短时长。
    let pace_lo = plan.pace_min.min(plan.pace_max);
    let pace_hi = plan.pace_min.max(plan.pace_max);
    if distance > 0.0 {
        if duration / distance > pace_hi {
            duration = distance * pace_hi;
        }
        if duration / distance < pace_lo {
            duration = distance * pace_lo;
        }
    }
    // 排程按这个上界留时长，采样不能越过它；上界已包含最短时长。
    duration = duration.max(plan.min_min).min(max_duration_min(plan));
    (
        (distance * 100.0).round() / 100.0,
        (duration * 10.0).round() / 10.0,
    )
}

fn fmt_summary(distance_km: f64, duration_min: f64) -> String {
    let total_sec = (duration_min * 60.0).round().max(0.0) as i64;
    let pace_sec = if distance_km > 0.0 {
        (duration_min / distance_km * 60.0).round().max(0.0) as i64
    } else {
        0
    };
    format!(
        "{distance_km:.2} km / {:02}:{:02} / {}'{:02}\"",
        total_sec / 60,
        total_sec % 60,
        pace_sec / 60,
        pace_sec % 60
    )
}

// ---------------------------------------------------------------------------
// 调度线程
// ---------------------------------------------------------------------------

/// 启动后台调度线程。
///
/// 整个进程只有这一个线程会按计划提交；`gate` 保证「立即执行」不会和它并发。
pub(crate) fn start(state: Shared) {
    std::thread::spawn(move || {
        loop {
            tick(&state);
            std::thread::sleep(std::time::Duration::from_secs(TICK_SEC));
        }
    });
}

fn tick(state: &Shared) {
    let now = now_ms();
    let today = today_key(now);

    let (config, load_error, need_windows, last_run_ms, last_submit_ms) = {
        let st = crate::web::state::lock_state(state);
        let rt = &st.schedule;
        let enabled: Vec<String> = rt
            .config
            .plans
            .iter()
            .filter(|p| p.enabled)
            .map(|p| p.uid.clone())
            .collect();
        let need_windows = rt.windows_day != today && !enabled.is_empty();
        (
            rt.config.clone(),
            rt.load_error.clone(),
            need_windows,
            rt.last_run_ms,
            st.book
                .accounts
                .iter()
                .map(|a| (a.id.clone(), a.last_submit_ms))
                .collect::<HashMap<_, _>>(),
        )
    };

    // 配置解析失败时整体不动作；手动提交不受影响。
    if let Some(err) = load_error {
        eprintln!("[schedule] 计划文件不可用，跳过本轮：{err}");
        return;
    }
    if config.plans.is_empty() {
        return;
    }

    if need_windows {
        refresh_windows(state, &config, &today);
    }

    // 两次提交之间至少隔 gap；调度器自己也要守这条。
    if last_run_ms > 0 && now - last_run_ms < config.gap_min.max(1) * 60_000 {
        return;
    }

    let mut plans: Vec<&Plan> = config.plans.iter().filter(|p| p.enabled).collect();
    plans.sort_by_key(|p| parse_hms_minutes(&p.slot).unwrap_or(i64::MAX));

    for plan in plans {
        if !plan_active_on(plan, &today) {
            continue;
        }
        let entry = {
            let st = crate::web::state::lock_state(state);
            st.schedule.state.entry(&today, &plan.uid).cloned()
        };
        if entry.as_ref().is_some_and(Entry::terminal) {
            continue;
        }
        if entry.as_ref().is_some_and(|e| e.status == "running") {
            continue;
        }
        if entry.as_ref().is_some_and(|e| e.next_retry_ms > now) {
            continue;
        }
        let Some(slot_min) = parse_hms_minutes(&plan.slot) else {
            mark_entry(state, &today, &plan.uid, |e| {
                e.status = "failed".into();
                e.reason = format!("槽位 {:?} 不是 HH:MM", plan.slot);
                e.at_ms = now;
            });
            continue;
        };
        let slot_ms = local_day_ms(now) * 86_400_000 + slot_min * 60_000 - tz_min() * 60_000;
        if now + 1000 < slot_ms {
            continue;
        }
        if now > slot_ms + config.grace_min.max(0) * 60_000 {
            mark_entry(state, &today, &plan.uid, |e| {
                e.status = "missed".into();
                e.reason = format!(
                    "超过槽位 {} + {} 分钟宽限仍未执行",
                    fmt_min(slot_min),
                    config.grace_min
                );
                e.at_ms = now;
            });
            continue;
        }

        {
            // 与「立即执行」互斥：两边都可能在提交，闸门覆盖幂等检查与提交本身。
            let gate = submit_gate(state);
            let _guard = gate
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            execute_plan(state, plan, &config, &today, now, slot_ms, &last_submit_ms);
        }
        // 一次 tick 只提交一个，下一次至少隔 20 秒再由 gap 闸门拦住。
        break;
    }
}

fn refresh_windows(state: &Shared, config: &ScheduleConfig, today: &str) {
    let targets: Vec<(String, crate::api::client::Client)> = {
        let st = crate::web::state::lock_state(state);
        config
            .plans
            .iter()
            .filter(|p| p.enabled)
            .filter_map(|p| st.clients.get(&p.uid).map(|c| (p.uid.clone(), c.clone())))
            .collect()
    };
    let mut fresh = HashMap::new();
    for (uid, client) in targets {
        let w = policy::valid_time_window(&client).and_then(|(s, e)| {
            let start_min = parse_hms_minutes(&s)?;
            let end_min = parse_hms_minutes(&e)?;
            (end_min > start_min).then_some(Window { start_min, end_min })
        });
        if w.is_none() {
            eprintln!("[schedule] {uid} 拿不到学校时段，按窗口未知处理");
        }
        fresh.insert(uid, w);
    }
    let mut st = crate::web::state::lock_state(state);
    st.schedule.windows = fresh;
    st.schedule.windows_day = today.to_string();
}

/// 供界面和「立即执行」共用：今天该账号的终态检查。
fn today_entry(state: &Shared, uid: &str) -> Option<Entry> {
    let today = today_key(now_ms());
    let st = crate::web::state::lock_state(state);
    st.schedule.state.entry(&today, uid).cloned()
}

fn mark_entry(state: &Shared, day: &str, uid: &str, f: impl FnOnce(&mut Entry)) {
    let snapshot = {
        let mut st = crate::web::state::lock_state(state);
        f(st.schedule.state.entry_mut(day, uid));
        st.schedule.state.clone()
    };
    if let Err(e) = save_state_in(&snapshot) {
        eprintln!("! [schedule] 保存状态失败: {e}");
    }
}

fn save_state_in(state: &ScheduleState) -> Result<(), Error> {
    let mut copy = state.clone();
    copy.prune(&today_key(now_ms()));
    save_state(&copy)
}

/// 串行提交的闸门。调度器与「立即执行」都先拿它再调 [`execute_plan`]。
///
/// `execute_plan` 自己不加锁：std 的互斥量不可重入，重复加锁会把调用线程挂住。
fn submit_gate(state: &Shared) -> Arc<Mutex<()>> {
    let st = crate::web::state::lock_state(state);
    Arc::clone(&st.schedule.gate)
}

/// 执行一条计划：幂等检查 → 采样 → 提交 → 写状态。
///
/// 调用方必须先持有 [`submit_gate`]。
fn execute_plan(
    state: &Shared,
    plan: &Plan,
    config: &ScheduleConfig,
    today: &str,
    now: i64,
    slot_ms: i64,
    last_submit_ms: &HashMap<String, i64>,
) {
    // 幂等第 3 问：学期目标已达就跳过。需要网络，先克隆 client。
    let client = {
        let st = crate::web::state::lock_state(state);
        st.clients.get(&plan.uid).cloned()
    };
    let Some(client) = client else {
        mark_entry(state, today, &plan.uid, |e| {
            e.status = "failed".into();
            e.reason = "没有可用会话，需要重登".into();
            e.at_ms = now;
        });
        return;
    };

    if plan.target_km > 0.0 {
        match crate::api::semester::fetch_goal(&client, plan.run_mode) {
            Ok(goal) if goal.target_dis > 0.0 && goal.valid_dis / 1000.0 >= plan.target_km => {
                mark_entry(state, today, &plan.uid, |e| {
                    e.status = "skipped".into();
                    e.reason = format!("学期目标已达成（{:.2} km）", plan.target_km);
                    e.at_ms = now;
                });
                return;
            }
            Ok(_) => {}
            Err(e) => eprintln!("[schedule] {} 学期目标查询失败（不判断）: {e}", plan.uid),
        }
    }

    // 幂等第 4 问：服务端当天已有记录，这是最强的一道。
    match crate::api::records::list_records(&client, 1, 30, 1) {
        Ok(v) => {
            if has_record_on(&v, today) {
                mark_entry(state, today, &plan.uid, |e| {
                    e.status = "skipped".into();
                    e.reason = "服务端今日已有记录".into();
                    e.at_ms = now;
                });
                return;
            }
        }
        Err(e) => eprintln!("[schedule] {} 今日记录查询失败（不判断）: {e}", plan.uid),
    }

    // 幂等第 5 问：距上次提交不足 600 秒。
    if let Some(last) = last_submit_ms.get(&plan.uid).copied()
        && last > 0
        && (now - last) / 1000 < SILENCE_SEC
    {
        mark_entry(state, today, &plan.uid, |e| {
            e.status = "skipped".into();
            e.reason = format!("距上次提交不足 {SILENCE_SEC} 秒");
            e.at_ms = now;
        });
        return;
    }

    let (distance, duration) = sample_params(plan, today);

    if config.dry_run {
        mark_entry(state, today, &plan.uid, |e| {
            e.status = "skipped".into();
            e.reason = format!(
                "干跑：槽位 {}，{:.2} km / {:.1} 分钟，未提交",
                fmt_min(parse_hms_minutes(&plan.slot).unwrap_or(0)),
                distance,
                duration
            );
            e.at_ms = now;
        });
        return;
    }

    // 执行中：先落盘，进程中途死掉时下次启动会转成 unknown，不自动重试。
    mark_entry(state, today, &plan.uid, |e| {
        e.status = "running".into();
        e.at_ms = now;
        e.reason.clear();
    });

    let start_ms = slot_ms - (duration * 60.0).round() as i64 * 1000 - start_time::JITTER_MARGIN_MS;
    let form = crate::web::dto::run::PlanForm {
        distance: Some(distance),
        duration: Some(duration),
        start_at_ms: Some(start_ms),
        run_mode: Some(plan.run_mode),
        sport_type: Some(plan.sport_type),
        mode: Some(plan.mode.clone()),
        lane: Some(plan.lane),
        expect_uid: Some(plan.uid.clone()),
        ..Default::default()
    };

    match crate::web::routes::run::run_once_for(state, &plan.uid, &form) {
        Ok(v) => {
            let record_id = v.get("recordId").and_then(serde_json::Value::as_i64);
            mark_entry(state, today, &plan.uid, |e| {
                e.status = "done".into();
                e.reason.clear();
                e.summary = fmt_summary(distance, duration);
                e.at_ms = now;
                e.next_retry_ms = 0;
                if e.attempts > 0 {
                    e.summary = format!("{} · 重试 {} 次", e.summary, e.attempts);
                }
                if let Some(id) = record_id {
                    e.summary = format!("{} · #{id}", e.summary);
                }
            });
        }
        Err(failure) => {
            let (verdict, reason) = classify_failure(&failure);
            apply_verdict(state, today, plan, now, verdict, reason);
        }
    }
    {
        let mut st = crate::web::state::lock_state(state);
        st.schedule.last_run_ms = now_ms();
    }
}

fn has_record_on(list: &serde_json::Value, day: &str) -> bool {
    crate::api::records::records_of(list).iter().any(|r| {
        let raw = r
            .get("startTime")
            .and_then(serde_json::Value::as_i64)
            .or_else(|| {
                r.get("startTime")
                    .and_then(|x| x.as_str())
                    .and_then(|s| s.parse::<i64>().ok())
            })
            .unwrap_or(0);
        let ms = if raw > 0 && raw < 100_000_000_000 {
            raw * 1000
        } else {
            raw
        };
        ms > 0 && today_key(ms) == day
    })
}

#[derive(Clone, Copy)]
enum Verdict {
    Failed,
    Skipped,
    Retry(i64),
}

fn classify_failure(failure: &crate::web::routes::run::RunFailure) -> (Verdict, String) {
    use crate::web::routes::run::RunFailure;
    let error = match failure {
        RunFailure::BadRequest(msg) => return (Verdict::Failed, msg.clone()),
        RunFailure::Typed(e) | RunFailure::Submit { error: e, .. } => e,
    };
    let reason = error.message();
    match error {
        ErrorKind::DeviceLock(_) => (Verdict::Skipped, "设备锁 10121，当天不再尝试".into()),
        ErrorKind::Auth(_) => (Verdict::Failed, "需要重登".into()),
        ErrorKind::RateLimit(_) => (Verdict::Retry(90_000), reason),
        ErrorKind::Protocol {
            code: Some(11016), ..
        } => (Verdict::Failed, "不在有效时段：检查窗口与槽位".into()),
        ErrorKind::Protocol {
            code: Some(11518), ..
        } => (Verdict::Failed, "超过服务端 3 天上限，不重试".into()),
        ErrorKind::Network(_) | ErrorKind::Json(_) | ErrorKind::Protocol { .. } => {
            (Verdict::Retry(5 * 60_000), reason)
        }
        ErrorKind::Client(m) if m.contains("自检未通过") => {
            (Verdict::Failed, format!("自检拦下：{m}"))
        }
        ErrorKind::Client(_) | ErrorKind::Fence(_) | ErrorKind::Storage(_) => {
            (Verdict::Failed, reason)
        }
    }
}

fn apply_verdict(
    state: &Shared,
    today: &str,
    plan: &Plan,
    now: i64,
    verdict: Verdict,
    reason: String,
) {
    // 终态在闭包外算好，闭包只负责一次写入，避免把判定逻辑散在锁里。
    let attempts_before = today_entry(state, &plan.uid).map_or(0, |e| e.attempts);
    let (status, reason, next_retry_ms, attempts) = match verdict {
        Verdict::Skipped => ("skipped".to_string(), reason, 0, attempts_before),
        Verdict::Failed => ("failed".to_string(), reason, 0, attempts_before),
        Verdict::Retry(delay) => {
            let attempts = attempts_before + 1;
            // 限频最多 3 次，其它最多 2 次。
            let max = if reason.contains("频率") || reason.contains("频繁") {
                3
            } else {
                2
            };
            if attempts >= max {
                (
                    "failed".to_string(),
                    format!("{reason}（已重试 {attempts} 次）"),
                    0,
                    attempts,
                )
            } else {
                ("pending".to_string(), reason, now + delay, attempts)
            }
        }
    };
    mark_entry(state, today, &plan.uid, |e| {
        e.status = status;
        e.at_ms = now;
        e.reason = reason;
        e.next_retry_ms = next_retry_ms;
        e.attempts = attempts;
    });
}

// ---------------------------------------------------------------------------
// 对外动作：立即执行 / 今日跳过 / 重采样 / 导入
// ---------------------------------------------------------------------------

/// 立即执行某个账号：走与定时完全相同的链路，同样做幂等检查。
///
/// # Errors
///
/// 账号不在计划里、已过今天、或提交失败时返回 [`Error`]。
pub(crate) fn run_now(state: &Shared, uid: &str) -> Result<serde_json::Value, Error> {
    let now = now_ms();
    let today = today_key(now);
    let (plan, config, last_submit_ms) = {
        let st = crate::web::state::lock_state(state);
        let plan = st
            .schedule
            .config
            .plans
            .iter()
            .find(|p| p.uid == uid)
            .cloned()
            .ok_or_else(|| ErrorKind::client("账号不在定时计划里".into()))?;
        (
            plan,
            st.schedule.config.clone(),
            st.book
                .accounts
                .iter()
                .find(|a| a.id == uid)
                .map_or(0, |a| a.last_submit_ms),
        )
    };
    // 手动执行的提交时刻按当前时刻算；槽位只用于定时触发，不回填历史区间。
    let slot_ms = now;

    let gate = submit_gate(state);
    let _guard = gate
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);

    // 幂等检查放进闸门里，避免与调度器刚写完的状态擦肩。
    if today_entry(state, uid).is_some_and(|e| e.terminal()) {
        return Err(ErrorKind::client("今天已经执行过或已跳过".into()));
    }
    if !plan_active_on(&plan, &today) {
        return Err(ErrorKind::client("今天不在这条计划的生效范围里".into()));
    }

    // 手动触发的间隔闸门：同一出口 IP 不能并发提交。
    {
        let st = crate::web::state::lock_state(state);
        let last = st.schedule.last_run_ms;
        if last > 0 && now - last < config.gap_min.max(1) * 60_000 {
            return Err(ErrorKind::client(format!(
                "距上次调度提交不足 {} 分钟，稍后再试",
                config.gap_min
            )));
        }
    }

    let last_map: HashMap<String, i64> = HashMap::from([(uid.to_string(), last_submit_ms)]);
    let before = today_entry(state, uid);
    execute_plan(state, &plan, &config, &today, now, slot_ms, &last_map);
    let after = today_entry(state, uid);
    match after {
        Some(e) if e.status == "done" => Ok(serde_json::json!({
            "status": e.status,
            "summary": e.summary,
            "reason": e.reason,
        })),
        Some(e) => Err(ErrorKind::client(if e.reason.is_empty() {
            format!("执行结束，状态 {}", e.status)
        } else {
            e.reason
        })),
        None => Err(ErrorKind::client(match before {
            Some(_) => "执行结束，但没有写回状态".into(),
            None => "执行结束，状态缺失".to_string(),
        })),
    }
}

/// 今日跳过某个账号。
///
/// # Errors
///
/// 写状态失败时返回 [`Error`]。
pub(crate) fn skip_today(state: &Shared, uid: &str) -> Result<(), Error> {
    let now = now_ms();
    let today = today_key(now);
    {
        let mut st = crate::web::state::lock_state(state);
        let entry = st.schedule.state.entry_mut(&today, uid);
        entry.status = "skipped".into();
        entry.reason = "手动跳过".into();
        entry.at_ms = now;
        entry.next_retry_ms = 0;
    }
    let snapshot = {
        let st = crate::web::state::lock_state(state);
        st.schedule.state.clone()
    };
    save_state_in(&snapshot)
}

/// 重新采样一个账号的距离与时长区间，并写回计划文件。
///
/// 用该账号最近的历史记录算 p25/p75，同时从策略读门槛与配速区间。
///
/// # Errors
///
/// 计划或会话不存在时返回 [`Error`]；记录查询失败按兜底中位数处理。
pub(crate) fn resample_plan(state: &Shared, uid: &str) -> Result<Plan, Error> {
    let (client, mut plan) = {
        let st = crate::web::state::lock_state(state);
        let plan = st
            .schedule
            .config
            .plans
            .iter()
            .find(|p| p.uid == uid)
            .cloned()
            .ok_or_else(|| ErrorKind::client("账号不在定时计划里".into()))?;
        let client = st
            .clients
            .get(uid)
            .cloned()
            .ok_or_else(|| ErrorKind::client("没有可用会话，需要重登".into()))?;
        (client, plan)
    };
    sample_plan(&client, &mut plan)?;
    {
        let mut st = crate::web::state::lock_state(state);
        if let Some(slot) = st.schedule.config.plans.iter_mut().find(|p| p.uid == uid) {
            *slot = plan.clone();
        }
        save_config(&st.schedule.config)?;
    }
    Ok(plan)
}

/// 用历史记录与学校策略重算区间；拿不到历史时退回固定中位数。
fn sample_plan(client: &crate::api::client::Client, plan: &mut Plan) -> Result<(), Error> {
    let uid = plan.uid.clone();
    let list = crate::api::records::list_records(client, 1, 100, 1)?;
    let mut distances: Vec<f64> = Vec::new();
    let mut durations: Vec<f64> = Vec::new();
    for r in crate::api::records::records_of(&list) {
        let d = r
            .get("totalDistance")
            .and_then(serde_json::Value::as_f64)
            .unwrap_or(0.0);
        let t = r
            .get("totalTime")
            .and_then(serde_json::Value::as_f64)
            .unwrap_or(0.0);
        if d >= 200.0 && t > 60.0 {
            distances.push(d / 1000.0);
            durations.push(t / 60.0);
        }
    }

    let policy = policy::fetch_policy_for(client, plan.run_mode).unwrap_or_else(|e| {
        eprintln!("[schedule] {uid} 策略查询失败，用默认门槛: {e}");
        policy::fallback_policy()
    });
    plan.min_km = if policy.min_distance > 0 {
        policy.min_distance as f64 / 1000.0
    } else {
        1.0
    };
    plan.min_min = if policy.min_run_time > 0 {
        policy.min_run_time as f64 / 60.0
    } else {
        20.0
    };
    if let Some((lo, hi)) = policy.pace_range {
        plan.pace_min = lo.min(hi);
        plan.pace_max = lo.max(hi);
    }

    if distances.is_empty() {
        plan.distance_lo = (FALLBACK_DISTANCE_KM * 0.9 * 100.0).round() / 100.0;
        plan.distance_hi = (FALLBACK_DISTANCE_KM * 1.1 * 100.0).round() / 100.0;
        plan.duration_lo = (FALLBACK_DURATION_MIN * 0.9 * 10.0).round() / 10.0;
        plan.duration_hi = (FALLBACK_DURATION_MIN * 1.1 * 10.0).round() / 10.0;
        return Ok(());
    }

    distances.sort_by(f64::total_cmp);
    let p25 = percentile(&distances, 0.25);
    let p75 = percentile(&distances, 0.75);
    plan.distance_lo = (p25 * 100.0).round() / 100.0;
    plan.distance_hi = (p75 * 100.0).round() / 100.0;
    if (plan.distance_hi - plan.distance_lo).abs() < 0.05 {
        plan.distance_lo = (plan.distance_hi * 0.95 * 100.0).round() / 100.0;
        plan.distance_hi = (plan.distance_hi * 1.05 * 100.0).round() / 100.0;
    }

    plan.duration_lo = plan.min_min.max(1.0);
    let longest = plan.distance_hi * 9.5;
    plan.duration_hi = longest.max(plan.duration_lo + 1.0);
    plan.duration_hi = (plan.duration_hi * 10.0).round() / 10.0;
    // 学校允许的最慢配速可能比 9.5 分/公里更慢，区间上界要跟着放宽。
    plan.duration_hi = max_duration_min(plan);
    // 历史时长只用来兜住下界：区间顶部由「距离 × 9.5」决定，才能把配速拉开。
    if let Some(max) = durations.iter().copied().reduce(f64::max) {
        plan.duration_lo = plan
            .duration_lo
            .max((max * 0.6 * 10.0).round() / 10.0)
            .min((plan.duration_hi - 1.0).max(plan.min_min));
    }
    Ok(())
}

/// 新加的计划带着零区间，保存前用历史记录补上；补不到就取默认值。
fn fill_missing_ranges(state: &Shared, config: &mut ScheduleConfig) {
    let clients: HashMap<String, crate::api::client::Client> = {
        let st = crate::web::state::lock_state(state);
        st.clients.clone()
    };
    for plan in &mut config.plans {
        if plan.distance_hi > 0.0 && plan.duration_hi > 0.0 {
            continue;
        }
        if let Some(client) = clients.get(&plan.uid)
            && let Err(e) = sample_plan(client, plan)
        {
            eprintln!("[schedule] {} 采样失败，用默认区间: {e}", plan.uid);
        }
        let fallback = Plan::default();
        if plan.distance_hi <= 0.0 {
            plan.distance_lo = fallback.distance_lo;
            plan.distance_hi = fallback.distance_hi;
        }
        if plan.duration_hi <= 0.0 {
            plan.duration_lo = fallback.duration_lo;
            plan.duration_hi = fallback.duration_hi;
        }
    }
}

fn percentile(sorted: &[f64], q: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let idx = ((sorted.len().saturating_sub(1)) as f64 * q).round() as usize;
    sorted[idx.min(sorted.len() - 1)]
}

/// 导入时距离中心值两侧的展开比例。
///
/// 取 4%，对应真机里程 p25~p75 的宽度（`docs/24` 6.2：3.01~4.37 公里）。
pub const IMPORT_DISTANCE_SPREAD: f64 = 0.04;

/// 导入时时长中心值两侧的展开比例。
///
/// 取 20%，对应真机时长 p10~p90 的宽度（`docs/24` 6.2：20.0~33.7 分钟）。
pub const IMPORT_DURATION_SPREAD: f64 = 0.20;

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

/// 从 `crontab -l` 文本生成计划。
///
/// 只认 `run-web.sh <uid> <距离> <时长>` 这种行；槽位取 cron 的分钟与小时。
///
/// 距离和时长按中心值展开成区间。写成一模一样的定值（`lo == hi`）会让每天
/// 采样出同一组参数，配速一条不差——原来手写 cron 时正是这个问题。展开幅度
/// 取真机分布的宽度，中心值不动，所以迁移前后的平均行为一致。下界再抬到
/// 学校最短时长，避免展开后落到门槛以下。
#[must_use]
pub fn import_crontab(text: &str) -> Vec<Plan> {
    let mut plans = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() < 8 {
            continue;
        }
        let Ok(min) = fields[0].parse::<i64>() else {
            continue;
        };
        let Ok(hour) = fields[1].parse::<i64>() else {
            continue;
        };
        let Some(pos) = fields.iter().position(|f| f.ends_with("run-web.sh")) else {
            continue;
        };
        let uid = fields.get(pos + 1).copied().unwrap_or("");
        let distance = fields
            .get(pos + 2)
            .and_then(|v| v.parse::<f64>().ok())
            .unwrap_or(0.0);
        let duration = fields
            .get(pos + 3)
            .and_then(|v| v.parse::<f64>().ok())
            .unwrap_or(0.0);
        if uid.is_empty() || !(0..=23).contains(&hour) || !(0..=59).contains(&min) {
            continue;
        }
        let mut plan = Plan {
            uid: uid.to_string(),
            slot: format!("{hour:02}:{min:02}"),
            ..Default::default()
        };
        if distance > 0.0 {
            plan.distance_lo = round2(distance * (1.0 - IMPORT_DISTANCE_SPREAD));
            plan.distance_hi = round2(distance * (1.0 + IMPORT_DISTANCE_SPREAD));
        }
        if duration > 0.0 {
            let lo = (duration * (1.0 - IMPORT_DURATION_SPREAD)).max(plan.min_min);
            let hi = (duration * (1.0 + IMPORT_DURATION_SPREAD)).max(lo + 1.0);
            plan.duration_lo = round1(lo);
            plan.duration_hi = round1(hi);
        }
        plans.push(plan);
    }
    plans
}

/// 星期表达式是否合法：`1-7`、`6,7`，每段是 1~7 的区间或单日。
fn days_of_week_valid(expr: &str) -> bool {
    let mut any = false;
    for part in expr.split(',') {
        let part = part.trim();
        if part.is_empty() {
            return false;
        }
        let (a, b) = part.split_once('-').map_or((part, part), |(a, b)| (a, b));
        let (Ok(a), Ok(b)) = (a.trim().parse::<i64>(), b.trim().parse::<i64>()) else {
            return false;
        };
        if !(1..=7).contains(&a) || !(1..=7).contains(&b) || a > b {
            return false;
        }
        any = true;
    }
    any
}

/// 校验并规范化配置。返回错误文本给界面。
fn validate_config(config: &mut ScheduleConfig) -> Result<(), String> {
    if !(1..=60).contains(&config.gap_min) {
        return Err("提交间隔需在 1~60 分钟之间".into());
    }
    if !(0..=240).contains(&config.grace_min) {
        return Err("宽限需在 0~240 分钟之间".into());
    }
    let mut seen = std::collections::HashSet::new();
    for plan in &mut config.plans {
        if plan.uid.trim().is_empty() {
            return Err("计划里有空账号".into());
        }
        if !seen.insert(plan.uid.clone()) {
            return Err(format!("账号 {} 出现了两次", plan.uid));
        }
        if plan.slot.matches(':').count() > 1 || parse_hms_minutes(&plan.slot).is_none() {
            return Err(format!(
                "账号 {} 的槽位 {:?} 不是 HH:MM",
                plan.uid, plan.slot
            ));
        }
        if !(1..=8).contains(&plan.lane) {
            return Err(format!("账号 {} 的道次需在 1~8", plan.uid));
        }
        if !matches!(
            plan.mode.as_str(),
            "free" | "draw" | "stadium" | "stadium_spatial"
        ) {
            return Err(format!("账号 {} 的跑法 {:?} 不认识", plan.uid, plan.mode));
        }
        if plan.distance_lo <= 0.0 || plan.distance_hi < plan.distance_lo {
            return Err(format!("账号 {} 的距离区间不合法", plan.uid));
        }
        if plan.duration_lo <= 0.0 || plan.duration_hi < plan.duration_lo {
            return Err(format!("账号 {} 的时长区间不合法", plan.uid));
        }
        if !days_of_week_valid(&plan.days_of_week) {
            return Err(format!(
                "账号 {} 的星期 {:?} 需形如 1-7 或 6,7",
                plan.uid, plan.days_of_week
            ));
        }
        if !plan.start_date.is_empty() && date_to_days(&plan.start_date).is_none() {
            return Err(format!("账号 {} 的起始日不是 YYYY-MM-DD", plan.uid));
        }
        if !plan.end_date.is_empty() && date_to_days(&plan.end_date).is_none() {
            return Err(format!("账号 {} 的截止日不是 YYYY-MM-DD", plan.uid));
        }
        if !plan.start_date.is_empty()
            && !plan.end_date.is_empty()
            && plan.start_date > plan.end_date
        {
            return Err(format!("账号 {} 的起始日晚于截止日", plan.uid));
        }
        // 统一成两位小时，避免 `7:00` 这种形态让排序和解析各走一条路。
        if let Some(min) = parse_hms_minutes(&plan.slot) {
            plan.slot = fmt_min(min);
        }
    }
    Ok(())
}

/// 整体替换计划并落盘。
///
/// # Errors
///
/// 配置不合法或落盘失败时返回 [`Error`]；原文件保持不变。
pub(crate) fn replace_config(
    state: &Shared,
    body: &serde_json::Value,
) -> Result<ScheduleConfig, Error> {
    let mut next: ScheduleConfig = serde_json::from_value(body.clone())
        .map_err(|e| ErrorKind::client(format!("计划格式不对: {e}")))?;
    fill_missing_ranges(state, &mut next);
    validate_config(&mut next).map_err(ErrorKind::client)?;
    // 先落盘再改内存：写失败时界面看到的仍是磁盘上那一份。
    save_config(&next)?;
    {
        let mut st = crate::web::state::lock_state(state);
        st.schedule.config = next.clone();
        st.schedule.load_error = None;
        // 账号或启用范围变了，窗口缓存下一轮重拉。
        st.schedule.windows_day.clear();
    }
    Ok(next)
}

/// 算出预览槽位，不落盘。
pub(crate) fn preview_spread(state: &Shared, body: &serde_json::Value) -> serde_json::Value {
    let start_min = body
        .get("startMin")
        .and_then(serde_json::Value::as_i64)
        .or_else(|| {
            body.get("start")
                .and_then(serde_json::Value::as_str)
                .and_then(parse_hms_minutes)
        });
    let (gap_min, config, windows) = {
        let st = crate::web::state::lock_state(state);
        let gap = body
            .get("gapMin")
            .and_then(serde_json::Value::as_i64)
            .unwrap_or(st.schedule.config.gap_min);
        (gap, st.schedule.config.clone(), st.schedule.windows.clone())
    };
    let common = common_of(&config, &windows);
    // 没给起始时刻就按默认值算，并把它带回给界面预填。
    let start_min = start_min.or_else(|| default_spread_start(&config, &windows));
    let (_, outcome) = plan_spread(&config, &windows, gap_min, start_min);
    let first = outcome.placed.first().map(|p| p.slot);
    let last = outcome.placed.last().map(|p| p.slot);
    serde_json::json!({
        "gapMin": gap_min.max(1),
        "commonWindow": {"start": fmt_min(common.start_min), "end": fmt_min(common.end_min)},
        "placed": outcome.placed.iter().map(|p| serde_json::json!({
            "uid": p.uid, "slot": fmt_min(p.slot), "slotMin": p.slot,
        })).collect::<Vec<_>>(),
        "dropped": outcome.dropped.iter().map(|d| serde_json::json!({
            "uid": d.uid, "reason": d.reason,
        })).collect::<Vec<_>>(),
        "first": first.map(fmt_min),
        "last": last.map(fmt_min),
        "capacity": outcome.capacity,
        "startMin": start_min,
        "start": start_min.map(fmt_min),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TestDir;

    fn item(uid: &str, lo: i64, hi: i64) -> SpreadItem {
        SpreadItem {
            uid: uid.into(),
            lo,
            hi,
        }
    }

    /// 第五节的样例：第 6 个账号下界早 3 分钟，先就绪先排。
    #[test]
    fn spread_matches_the_worked_example() {
        let items = vec![
            item("1", 419, 1315),
            item("2", 419, 1315),
            item("3", 419, 1315),
            item("4", 419, 1315),
            item("5", 419, 1315),
            item("6", 416, 1315),
        ];
        let out = spread(5, &items);
        assert_eq!(out.placed.len(), 6);
        let order: Vec<&str> = out.placed.iter().map(|p| p.uid.as_str()).collect();
        assert_eq!(order, ["6", "1", "2", "3", "4", "5"]);
        let slots: Vec<i64> = out.placed.iter().map(|p| p.slot).collect();
        assert_eq!(slots, [416, 421, 426, 431, 436, 441]);
        assert!(out.dropped.is_empty());
    }

    /// 区间太窄就排不下，丢掉的给出原因，容量与区间长度一致。
    #[test]
    fn spread_drops_overflow_and_reports_capacity() {
        let items = vec![
            item("a", 600, 610),
            item("b", 600, 610),
            item("c", 600, 610),
        ];
        let out = spread(5, &items);
        assert_eq!(out.placed.len(), 3);
        assert_eq!(out.capacity, 3);

        let items = vec![
            item("a", 600, 600),
            item("b", 600, 600),
            item("c", 600, 600),
            item("d", 600, 600),
        ];
        let out = spread(5, &items);
        assert_eq!(out.placed.len(), 1, "同一分钟只排得下一条");
        assert_eq!(out.dropped.len(), 3);
    }

    #[test]
    fn gap_is_clamped_to_one_minute() {
        let out = spread(0, &[item("a", 600, 610), item("b", 600, 610)]);
        assert_eq!(out.placed[1].slot, 601);
    }

    /// 下界要扣掉最长时长 + 5 秒；上界留 5 分钟。
    #[test]
    fn bounds_reserve_duration_and_jitter() {
        let plan = Plan {
            duration_hi: 24.0,
            distance_hi: 2.0,
            pace_max: 9.0,
            ..Default::default()
        };
        let w = Window {
            start_min: 390,
            end_min: 1320,
        };
        assert_eq!(plan_bounds(&plan, w), (390 + 24 + 5, 1315));

        // 学校最短时长比采样上界更严时，排程要按最短时长留位置。
        let strict = Plan {
            duration_hi: 18.0,
            min_min: 40.0,
            ..Default::default()
        };
        assert_eq!(plan_bounds(&strict, w), (390 + 40 + 5, 1315));
    }

    /// 默认起始时刻取所有启用计划里最早的可用下界；同校 06:30 窗口得 06:59。
    #[test]
    fn default_start_is_the_earliest_lower_bound() {
        let config = ScheduleConfig {
            plans: vec![
                Plan {
                    uid: "slow".into(),
                    duration_hi: 24.0,
                    distance_hi: 2.0,
                    ..Default::default()
                },
                Plan {
                    uid: "fast".into(),
                    duration_hi: 21.0,
                    distance_hi: 2.0,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let w = Window {
            start_min: 390,
            end_min: 1320,
        };
        let windows: HashMap<String, Option<Window>> =
            [("slow".to_string(), Some(w)), ("fast".to_string(), Some(w))].into();
        let start = default_spread_start(&config, &windows);
        assert_eq!(start.map(fmt_min), Some("06:56".to_string()));

        // 起始时刻被显式指定时，排出的槽位不从更早的下界开始。
        let (_, outcome) = plan_spread(&config, &windows, 5, start);
        assert_eq!(outcome.placed.first().map(|p| p.slot), Some(416));
    }

    /// 排程留出的时长必须装得下任意一天采样出来的时长。
    #[test]
    fn sampled_duration_never_exceeds_reserved_bound() {
        // 时长区间比「距离 × 最快配速」更短：配速夹取会把时长拉长到区间之外。
        let plan = Plan {
            uid: "u".into(),
            distance_lo: 4.2,
            distance_hi: 4.3,
            duration_lo: 10.0,
            duration_hi: 12.0,
            min_min: 8.0,
            pace_min: 4.0,
            pace_max: 9.0,
            ..Default::default()
        };
        let bound = max_duration_min(&plan);
        assert!(
            (bound - 4.3 * 4.0).abs() < 1e-9,
            "上界应为距离 × 最快配速: {bound}"
        );
        for day in 1..=28 {
            let (_, t) = sample_params(&plan, &format!("2026-02-{day:02}"));
            assert!(t <= bound + 1e-9, "第 {day} 天采样 {t} 超过上界 {bound}");
            assert!(t >= plan.min_min, "第 {day} 天采样 {t} 低于最短时长");
        }
    }

    #[test]
    fn weekday_expression_accepts_ranges_and_lists() {
        assert!(days_of_week_match("1-7", 1));
        assert!(days_of_week_match("1-7", 7));
        assert!(!days_of_week_match("1-5", 6));
        assert!(days_of_week_match("6,7", 7));
        assert!(!days_of_week_match("6,7", 5));
    }

    #[test]
    fn plan_date_range_and_weekday_filter() {
        let plan = Plan {
            days_of_week: "1-7".into(),
            start_date: "2026-09-01".into(),
            end_date: "2026-12-31".into(),
            ..Default::default()
        };
        assert!(plan_active_on(&plan, "2026-12-14"));
        assert!(!plan_active_on(&plan, "2026-08-31"));
        assert!(!plan_active_on(&plan, "2027-01-01"));

        let weekend_only = Plan {
            days_of_week: "6,7".into(),
            ..Default::default()
        };
        // 2026-12-12 是周六，12-14 是周一。
        assert!(plan_active_on(&weekend_only, "2026-12-12"));
        assert!(!plan_active_on(&weekend_only, "2026-12-14"));
    }

    /// 采样必须落在区间里，并且同一天可重复。
    #[test]
    fn sample_stays_inside_bounds_and_is_stable() {
        let plan = Plan {
            uid: "u1".into(),
            distance_lo: 3.0,
            distance_hi: 4.0,
            duration_lo: 20.0,
            duration_hi: 30.0,
            min_min: 20.0,
            pace_min: 4.0,
            pace_max: 9.0,
            ..Default::default()
        };
        let (d1, t1) = sample_params(&plan, "2026-12-14");
        let (d2, t2) = sample_params(&plan, "2026-12-14");
        assert_eq!((d1, t1), (d2, t2), "同一天重试参数不能变");
        assert!((3.0..=4.0).contains(&d1), "距离越界: {d1}");
        assert!(t1 >= 20.0 && t1 <= d1 * 9.0, "时长越界: {t1}");
        let _ = t2;
    }

    /// 时钟换算：本地日界与分钟。
    #[test]
    fn local_time_helpers_use_utc8() {
        let n = start_time::days_from_civil(2026, 12, 14) * 86_400_000 + 7 * 3_600_000
            - tz_min() * 60_000;
        assert_eq!(today_key(n), "2026-12-14");
        assert_eq!(local_minute_of_day(n), 7 * 60);
        assert_eq!(fmt_min(419), "06:59");
        assert_eq!(parse_hms_minutes("06:30:59"), Some(390));
        assert_eq!(parse_hms_minutes("24:00"), None);
    }

    #[test]
    fn crontab_import_keeps_slots_and_params() {
        let text = "\
20 7 * * * /opt/services/pace-forge/run-web.sh 10111826 4.25 24
50 9 * * * /opt/services/pace-forge/run-web.sh 10278701 4.25 24
";
        let plans = import_crontab(text);
        assert_eq!(plans.len(), 2);
        assert_eq!(plans[0].slot, "07:20");
        assert_eq!(plans[0].uid, "10111826");
        // 中心值 4.25 / 24 向两侧展开，均值保持
        assert!((plans[0].distance_lo - 4.08).abs() < 1e-9);
        assert!((plans[0].distance_hi - 4.42).abs() < 1e-9);
        assert!(
            (plans[0].duration_lo - 20.0).abs() < 1e-9,
            "下界要抬到学校最短时长"
        );
        assert!((plans[0].duration_hi - 28.8).abs() < 1e-9);
        assert_eq!(plans[1].slot, "09:50");
    }

    /// 导入的计划不能留下退化区间：lo == hi 会让每天的参数完全一致。
    #[test]
    fn imported_plan_is_not_a_degenerate_range() {
        let plans = import_crontab("20 7 * * * run-web.sh 10111826 4.25 24");
        let plan = &plans[0];
        assert!(
            plan.distance_hi > plan.distance_lo,
            "距离区间退化：{plan:?}"
        );
        assert!(
            plan.duration_hi > plan.duration_lo,
            "时长区间退化：{plan:?}"
        );
    }

    /// 导入后连跑 14 天，配速必须有可见跨度，而不是每天同一个值。
    #[test]
    fn imported_plan_varies_pace_across_days() {
        let plans = import_crontab("20 7 * * * run-web.sh 10111826 4.25 24");
        let plan = &plans[0];
        let mut paces: Vec<f64> = (1..=14)
            .map(|d| {
                let (dist, dur) = sample_params(plan, &format!("2026-03-{d:02}"));
                dur / dist
            })
            .collect();
        paces.sort_by(f64::total_cmp);
        let span = paces.last().unwrap() - paces.first().unwrap();
        assert!(
            span > 0.5,
            "14 天里配速跨度只有 {span:.2} 分/公里，采样的区间不够宽"
        );
    }

    /// 计划文件往返落在注入目录里，坏文件必须报错而不是静默清空。
    #[test]
    fn config_roundtrip_in_isolated_dir() {
        let t = TestDir::new("schedule-config");
        let path = t.data().join("schedule.json");
        let cfg = ScheduleConfig {
            gap_min: 7,
            plans: vec![Plan {
                uid: "u1".into(),
                slot: "06:59".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        save_config_to(&path, &cfg).unwrap();
        let back = load_config_from(&path).unwrap();
        assert_eq!(back.gap_min, 7);
        assert_eq!(back.plans[0].slot, "06:59");

        std::fs::write(&path, b"{ broken").unwrap();
        assert!(load_config_from(&path).is_err());
    }

    /// 状态文件只留 14 天，`running` 在重启后转 `unknown` 且不重试。
    #[test]
    fn state_prunes_and_fails_running() {
        let mut state = ScheduleState::default();
        for d in 1..=20 {
            state.days.insert(
                format!("2026-12-{d:02}"),
                BTreeMap::from([(
                    "u1".to_string(),
                    Entry {
                        status: if d == 20 {
                            "running".into()
                        } else {
                            "done".into()
                        },
                        ..Default::default()
                    },
                )]),
            );
        }
        state.prune("2026-12-20");
        assert_eq!(state.days.len(), STATE_KEEP_DAYS);
        assert!(!state.days.contains_key("2026-12-06"));
        assert!(state.fail_running());
        assert_eq!(state.entry("2026-12-20", "u1").unwrap().status, "unknown");
        assert!(!state.fail_running());
    }

    #[test]
    fn validate_rejects_duplicate_and_bad_slot() {
        let mut cfg = ScheduleConfig {
            plans: vec![Plan {
                uid: "u1".into(),
                slot: "7:00".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        assert!(validate_config(&mut cfg).is_ok());
        assert_eq!(cfg.plans[0].slot, "07:00");

        cfg.plans.push(cfg.plans[0].clone());
        assert!(validate_config(&mut cfg).is_err());
    }

    /// 星期与日期写错会让计划永远不触发，保存时就该拦下。
    #[test]
    fn validate_rejects_bad_weekday_and_dates() {
        let mut cfg = ScheduleConfig {
            plans: vec![Plan {
                uid: "u1".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        assert!(validate_config(&mut cfg).is_ok());

        cfg.plans[0].days_of_week = "8".into();
        assert!(validate_config(&mut cfg).is_err());
        cfg.plans[0].days_of_week = "5-1".into();
        assert!(validate_config(&mut cfg).is_err());
        cfg.plans[0].days_of_week = "1,,7".into();
        assert!(validate_config(&mut cfg).is_err());
        cfg.plans[0].days_of_week = "6, 7".into();
        assert!(validate_config(&mut cfg).is_ok());

        cfg.plans[0].start_date = "2026-03-01".into();
        cfg.plans[0].end_date = "2026-02-01".into();
        assert!(validate_config(&mut cfg).is_err());
        cfg.plans[0].start_date = "2026-13-01".into();
        assert!(validate_config(&mut cfg).is_err());
        cfg.plans[0].start_date.clear();
        cfg.plans[0].end_date = "2026-02-01".into();
        assert!(validate_config(&mut cfg).is_ok());
    }
}

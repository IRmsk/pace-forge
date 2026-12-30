#![allow(
    clippy::cast_possible_truncation,
    reason = "浮点取整与窄化发生在坐标、像素和桶下标上，输入已由 1e4 级尺寸与 ±180° 坐标界定"
)]
#![allow(
    clippy::cast_possible_wrap,
    reason = "i64/usize 互转只发生在时间戳与下标，值域小于 2^31"
)]
#![allow(
    clippy::cast_precision_loss,
    reason = "整数转浮点是距离、像素与计数口径，值域远小于 2^53"
)]
#![allow(
    clippy::cast_sign_loss,
    reason = "先转无符号的都是长度、计数与时间差，负数在此前已过滤"
)]
#![allow(
    clippy::default_trait_access,
    reason = "显式写出 Default::default() 是为了在类型推断处一眼看出构造目标"
)]
#![allow(
    clippy::items_after_statements,
    reason = "局部 use 只服务于紧邻的几行，提到顶部会让可信范围变大"
)]
#![allow(
    clippy::many_single_char_names,
    reason = "这里就是数学公式，单字母是行内记号"
)]
#![allow(
    clippy::too_many_lines,
    reason = "这些是平铺的数据表、注册表或测试夹具，按行数切开反而看不出全貌"
)]
#![allow(
    clippy::uninlined_format_args,
    reason = "格式串单独写是为了与相邻日志模板对齐"
)]

//! 轨迹引擎：规划、采样、里程对齐、10 秒分桶。
//!
//! 全部为纯计算，不碰网络，可用单测完整验证。

pub mod biomech;
pub mod buckets;
pub mod detect;
pub mod fence_route;
pub mod geo;
pub mod kinematics;
pub mod planner;
pub mod preflight;
pub mod replay;
pub mod replay_data;
pub mod roadnet;
pub mod satellite;
pub mod simulate;
pub mod spline;
pub mod stadium;
pub mod tileroad;

pub use biomech::{
    Gait, cadence_for, fatigue_from_km, gait, ou_cadence_series, speed_from, stride_for,
};
pub use buckets::{SpeedBucket, StepBucket, make_jitter, speed_buckets, step_buckets};
pub use geo::{distance, path_length, sample_along, scale_to_length};
pub use kinematics::{
    KinParams, arc_and_curvature, pace_profile, speed_limit_ahead, turn_speed_limit,
};
pub use planner::{Checkpoint, PlanRequest, PlanResult, TrackPoint, assign_times, plan};
pub use preflight::{Check, Issue, Level, Report, inspect, inspect_at};
pub use simulate::{SimParams, SimResult, retime, simulate, validate};
pub use stadium::{
    OvalSpec, StadiumSpec, campus_oval_track, lane_radius, lap_length, looks_like_stadium,
    random_oval, stadium_track,
};

/// 起步漂移段的时长上限（固定秒数，不按比例外推）。
///
/// 旧样本 `evidence/obs_real_20261002.json`（114 点 / 555 秒 / 1683.8m）：
/// 前 18 个采样点（15.79%）、前 86 秒（15.50%）里 `totalDis` / `totalTime`
/// 恒为 0，`speed` / `bdS` / `avgSpeed` 全 0，`type` 是 7 / 5 / -1 这类灰点，
/// `bdA` / `bdD` 冻结不动——GPS 刚锁定，位移小于过滤阈值，App 把这些点当
/// 「原地」处理。这也是早先 `STARTUP_RATIO = 0.155` 的来源。
///
/// **但 86 秒不能按比例外推。** 它是「手机冷启动等定位」的一次性时长，不是
/// 跟总时长成正比的东西。2026-12 复核 3 条真机 `segment_json` 首段：
///
/// | 记录 | 总时长 | 首段 | 首段里程 | 首段均速 |
/// |---|---:|---:|---:|---:|
/// | 样本C 12-11 | 1740 s | **36 s** | 41.5 m | 1.15 m/s |
/// | 样本C 12-06 | 1470 s | **41 s** | 82.2 m | 2.00 m/s |
/// | 上面那条旧样本 | 555 s | 86 s | 18.4 m | 0.21 m/s |
///
/// 按 0.155 外推，1440 秒的记录起步窗口会到 223 秒：`segment_json` 首段报
/// 257 秒（实测），而真机是 36~41 秒；`speed_json` 前 22 个桶全是 2.0 m
/// （配速 81'），真机只有 1~2 个桶低于 10'。所以取固定秒数，不外推。
pub const STARTUP_SEC_CAP: i64 = 40;

/// 起步窗口内的移动速度（m/s），取自 555 秒真机样本：首段 86 秒走了 18.4 m。
pub const STARTUP_MPS: f64 = 18.4 / 86.0;

/// 起步窗口的秒数（`segment_json` 首段时长、速度/步频桶的 state 分界）。
///
/// 取真机实测的固定值 40 秒（36~41 秒区间），短时间内不超过总时长的 1/10，
/// 避免短记录被起步窗口吃光。
#[must_use]
pub fn startup_sec(total_sec: i64) -> i64 {
    if total_sec <= 20 {
        return 0;
    }
    STARTUP_SEC_CAP.min(total_sec / 10)
}

/// **真机**起步窗口吃掉的里程占全程的比例（1.1%）。
///
/// 时间窗口固定 40 秒，里程窗口只有 1.1%——真机 rrid 1200000001（555 秒 /
/// 1683.83m / 114 点）首段 86 秒只走了 18.4m，`18.4 / 1683.83 = 1.093%`，
/// 第 88 秒之后才进入 3~3.7 m/s 的正常配速。2026-12 复核的三条记录首段
/// 36~41 秒走 41~82 米，里程比例 0.87%~1.95%，1.1% 落在区间内。
///
/// 早先只把起步窗口的字段清零（speed / bdS / avgSpeed / stepDistance = 0），
/// 轨迹本身仍然是匀速生成的，于是「首段里字段写着 0、几何却跑了 250m」：
/// 首段 `distance` 与真机差一个数量级，而且整条轨迹在起步期就把 15% 的里程
/// 用掉了。这个常量配上 [`compress_startup`] 把时间窗口和里程窗口拆开。
///
/// ⚠️ **这是真机基准，也是默认运行值**（配置
/// [`crate::config::Run::startup_dist_ratio`] 的缺省值 = 1.1%）。
///
/// 早先运行值取 3%，理由是「1.1% 会让起步段的点挤成一坨」—— 但那正是
/// **真机形态**（真机 18 点挤在 13.6 m，密度比 18.4×）。真正需要修的不是
/// 「挤」，而是「压缩把窗口里的**打卡点**一起压扁」；修法见
/// [`apply_startup_budget`]（把里程预算挪到采样阶段的弧长分配里），
/// 修完之后 1.1% 下首过序在 5 个距离 × 24 seed 上全对。
///
/// 字段清零口径（时间窗口）与这个比例是两条独立的线，互不换算。
pub const REAL_DEVICE_STARTUP_DIST_RATIO: f64 = 0.011;

/// 起步窗口覆盖多少个采样点。
///
/// 按**时间戳**切，不按点序比例切：按点数估算（`n × 比例`）隐含
/// 「采样间隔均匀」，而实际间隔会在起步窗口（`0 / 1 / 3`）和拐角加密处
/// 偏离 5 秒，两条口径错开几个点，就会出现「点数窗口里已经出窗、时间窗口
/// 里还没出」的夹缝。点字段清零、`segment` 首段、几何压缩三处必须用同一个
/// 窗口，否则三者互相打架，所以统一走这个函数。
#[must_use]
pub fn startup_point_count(times_ms: &[i64], start_ms: i64, total_sec: i64) -> usize {
    let n = times_ms.len();
    if n <= 4 {
        return 0;
    }
    let su_sec = startup_sec(total_sec);
    if su_sec <= 0 {
        return 0;
    }
    let cut = start_ms + su_sec * 1000;
    let k = times_ms.iter().take_while(|&&t| t < cut).count();
    // 至少 2 个点（真机有「前两点 totalDis=0」这个形状），最多半程
    k.clamp(2, n / 2)
}

/// 起步窗口压平：把前 `k` 个点沿**路径弧长**压到起始的一小段上。
///
/// 这是「真机起步期几乎原地」这件事的几何实现：时间轴不动（采样间隔还是
/// [`sample_times`] 给的那套 5 秒网格），只把这些点沿路径重新定位，让它们
/// 落在全程起步里程预算（配置 `run.startup_dist_ratio`）的弧长里；窗口外的点按原弧长**比例**
/// 铺到剩下的弧长（不做等距重铺，那样会把「点距里的速度信息」抹平——等时间
/// 采样下 `ΔtotalDis` 正是靠点距起伏表达的，见 [`sample_by_time`]）。
///
/// 三条约束保证了换完还是同一条轨迹：
/// 1. 所有新坐标都由原折线插值得到——点仍然在原来那条线上，不会凭空造出
///    一条更短的路；
/// 2. 弧长序列单调不减，末点仍然落在终点（`s = 全长`），所以
///    `Σ点间距离 ≈ 原路径长度`，`totalDis` 不会因为压平而缩水；
/// 3. 时间戳一个都不改，起步窗口因此仍然是「固定 40 秒、约 1.1% 的里程」。
///
/// 窗口内按**线性**铺开（`cluster * i/(k-1)`），不做曲线缓入。
///
/// 早先是 `t^1.5` 缓入。现在窗口内的 speed/avgSpeed/bdS 一律发 0（真机
/// evidence 的口径），配速图的连续性不再由几何分布决定；保留线性是因为
/// 真机 9/16 那条窗口内是平的（起点 91' 一路平走），比缓入更贴。
/// 把 `adv`（累计弧长，`adv[0]=0`、末点=总长）的单步增量压到 `caps[i]`
/// 以内，削掉的量顺延给后面有余量的步。总长不变、单调不减；实在兜不住
/// （全程贴着上限跑）就按比例少削，不做强切。
pub fn cap_advances(adv: &mut [f64], caps: &[f64], total: f64) {
    let n = adv.len();
    if n < 3 || caps.len() + 1 != n || total <= 0.0 {
        return;
    }
    // 两轮足够：第一轮削峰顺延，第二轮处理顺延造成的新超限
    for _round in 0..2 {
        let mut debt = 0.0f64;
        for i in 0..caps.len() {
            let step = adv[i + 1] - adv[i];
            if step > caps[i] {
                // 先记债务再削，债务由后面的步吸收
                debt += step - caps[i];
                adv[i + 1] = adv[i] + caps[i];
            } else if debt > 0.0 {
                let room = caps[i] - step;
                let give = debt.min(room);
                adv[i + 1] += give;
                debt -= give;
            }
        }
        if debt <= 1e-9 {
            break;
        }
        // 前面全满了还欠着：从尾步往前把债务摊回去（末点必须钉在 total）
        let mut i = caps.len();
        while debt > 1e-9 && i > 0 {
            i -= 1;
            let step = adv[i + 1] - adv[i];
            let room = (caps[i] - step).max(0.0);
            let give = debt.min(room);
            if give > 0.0 {
                adv[i + 1] += give;
                debt -= give;
            }
        }
    }
    // 末点钉回总长（浮点顺延可能有残差）
    if let Some(last) = adv.last_mut() {
        *last = total;
    }
}

/// 原地压缩起步窗口：把窗口内采样点的里程压到全程的起步里程预算，
/// 后面的点顺延补上，末点仍钉在总长。
///
/// ⚠️ **正常情况下这里是恒等操作**：里程预算已经在**采样阶段**分配好了
/// （[`sample_by_time`] → [`apply_startup_budget`]），窗口弧长已经落在预算
/// 里 ⇒ 本函数只做「打卡点锚定」，不再重铺。
///
/// 保留重铺分支是为了兜住那些**不经过 `sample_by_time`** 的调用路径（离线
/// 预览、单元测试夹具）。但重铺有代价：它会把网格沿路径整体平移（实测某校
/// 3km/18min 平移最多 167m）⇒ 打卡点的命中点被甩到别的圈 ⇒ 「首次经过」
/// 落到后面几圈 ⇒ 服务端判「按顺序通过所有点位」失败。所以重铺完要把每个
/// 打卡点**钉**回网格（见 [`anchor_checkpoints`]）。
///
/// 起步里程预算取自配置 [`crate::config::Run::startup_dist_ratio`]（默认
/// 1.1%，= 真机同款），见该字段的注释。
pub fn compress_startup(
    pts: &mut [TrackPoint],
    start_ms: i64,
    total_sec: i64,
    max_step_mps: Option<f64>,
    checkpoints: &[(f64, f64)],
) {
    let ratio = crate::config::global().run.startup_dist_ratio;
    compress_startup_with_ratio(pts, start_ms, total_sec, max_step_mps, checkpoints, ratio);
}

/// [`compress_startup`] 的可测版本：起步里程预算由参数给。
///
/// 单独拆出来是为了让「预算取多少」这件事能被测试直接驱动 —— 全局配置在
/// 测试里也能换（`config::runtime::Guard`），但把参数摊开更直接。
pub fn compress_startup_with_ratio(
    pts: &mut [TrackPoint],
    start_ms: i64,
    total_sec: i64,
    max_step_mps: Option<f64>,
    checkpoints: &[(f64, f64)],
    startup_dist_ratio: f64,
) {
    let n = pts.len();
    if n < 4 {
        return;
    }
    let times: Vec<i64> = pts.iter().map(|p| p.time_ms).collect();
    let k = startup_point_count(&times, start_ms, total_sec);
    if k < 2 || k >= n {
        return;
    }
    // 原折线的累计弧长
    let mut arc = Vec::with_capacity(n);
    let mut acc = 0.0f64;
    arc.push(0.0);
    for i in 1..n {
        acc += geo::distance((pts[i - 1].lat, pts[i - 1].lon), (pts[i].lat, pts[i].lon));
        arc.push(acc);
    }
    let total_len = acc;
    if total_len <= 0.0 {
        return;
    }
    // 采样阶段（[`sample_by_time`] → [`apply_startup_budget`]）已经按里程预算
    // 分配过弧长了 ⇒ 窗口弧长已经落在预算里 ⇒ 这里**不再重铺**。
    //
    // 重铺会把窗口**再压一次**（cluster = 目标 − 一个采样步长）⇒ 窗口外的点
    // 被仿射平移 + 拉伸 ⇒ 打卡点的命中点被甩到别的圈：实测 3.0km 与 3.2km
    // 各有 seed 出现「某个打卡点的首次经过落到下一圈」。
    //
    // 这条路径只保留「打卡点锚定」：把采样网格钉到打卡点的弧长上。
    let target_first = total_len * startup_dist_ratio;
    // 采样阶段已经把窗口压进预算 ⇒ 这里不重铺。判据要给「窗口边界点被钉到
    // 打卡点上」留余量：边界（第 k-1 点）可能被采样阶段的对齐拉到预算之外
    // 十来米，按 5% 卡会误判成「没压过」。
    let step_est = total_len / n as f64;
    if arc[k - 1] <= target_first + 2.0 * step_est {
        let mut want = arc.clone();
        anchor_checkpoints(&mut want, &arc, pts, checkpoints);
        let out = interp_on_polyline(pts, &arc, &want, total_len);
        for (i, (la, lo)) in out.into_iter().enumerate() {
            pts[i].lat = la;
            pts[i].lon = lo;
        }
        return;
    }
    // 压缩段的目标弧长：预算是全程的起步里程比，但要**预留一个采样间隔**。
    //
    // 窗口末尾那个点（索引 k）已经出了窗口、按正常间距铺开，所以
    // `segment_json` 首段的里程其实等于「压缩段预算 + 一个采样步长」。
    // 不留这个余差的话（367 点 / 1842m 实测），首段会多出一个采样步长。
    // 目标：`segment_json` 首段的里程 = 全程的 `startup_dist_ratio`。
    //
    // 首段跨到「起步窗口结束后的第一个采样点」，所以它等于「压缩段预算 +
    // 边界上那半个到一整个步长」。这一项没法用公式估准（窗口边界落在两个
    // 采样点之间，落点由速度决定），所以先按老公式给初值，再**按实测首段
    // 里程迭代收敛**：3 轮就够，映射对 cluster 近似 1:1。
    // 窗口内至少每点 0.9m —— 这是**下限**不是目标：真机是 0.76m/点，
    // 预算放大到 3% 之后每点本来就有 2.6m，下限根本不会触发。
    //
    // 真机起步窗口 18 点走 13.6m（0.76m/点），整数化后基本每点 +1——窗口内
    // speed/avgSpeed/bdS 发的是硬 0，这个分布只影响 totalDis 的整数码。
    let min_per_point = k as f64 * 0.9;
    let mut cluster = (total_len * startup_dist_ratio - step_est)
        .max(total_len * 0.002)
        .max(min_per_point);
    let target_first = total_len * startup_dist_ratio;
    let bound_time = start_ms + startup_sec(total_sec) * 1000;

    // 目标弧长：窗口内缓入 [0, cluster]，窗口外按比例铺到 [cluster, total_len]。
    // 窗口外从 `k` 号点起算，而不是让 `k-1` 和 `k` 落在同一位置（那样两点
    // 坐标重合，服务端会看到一个 0 位移的采样点）。
    let mut want = Vec::with_capacity(n);
    let denom_in = (k - 1) as f64;
    for i in 0..k {
        let t = i as f64 / denom_in;
        // 线性铺，不用 `t^1.5` 缓入。真机 9/16 那条窗口内是平的（0.18 m/s
        // 一路平走），不是从 0 爬上来；窗口内配速字段反正发硬 0。
        want.push(cluster * t);
    }
    // 窗口外是**仿射**映射 `[arc[k-1], total_len] → [cluster, total_len]`，
    // 不是等距重铺。
    //
    // 两者对「等距离采样」的输入给出逐位相同的结果（等距进 → 等距出），
    // 但等时间采样（`sample_by_time`）的输入里，点间距本身**携带速度信息**
    // （真机 `ΔtotalDis` 在 0~31m 之间起伏）。等距重铺会把这份信息抹平，
    // 报文的 `speed` / `avgSpeed` 变成一条直线；仿射映射只压起步窗口那一段，
    // 窗口外的相对间距原样保留。
    let anchor = arc[k - 1];
    let span_out = total_len - anchor;
    for &a in &arc[k..n] {
        let f = if span_out > 1e-9 {
            ((a - anchor) / span_out).clamp(0.0, 1.0)
        } else {
            1.0
        };
        want.push(cluster + (total_len - cluster) * f);
    }

    // 窗口外的仿射映射是「98.9% 里程铺进 88% 时长」，整体步长放大
    // (total-cluster)/(total-anchor) 倍（典型 1.1 倍上下）。`sample_by_time`
    // 刚把单步压到规则上限附近，这一步会把它再顶出规则带（issue #6：规则
    // 3'30"~10'00" 的跑被仿射放大出 2'39" 的尖刺）。`max_step_mps` 给了
    // 就按采样时间轴重新封顶——削掉的量顺延，总长不变；`None`（测试夹具）
    // 完全跳过，行为与原来逐字节一致。
    // 封顶的 caps 只跟**时间轴**有关（不跟 cluster 有关），所以先算一次，
    // 初始铺完用一次、下面收敛迭代每轮再用一次。
    //
    // ⚠️ 迭代里**必须**再封一次顶：收敛会改 cluster，而窗口外的放大系数是
    // (total-cluster)/(total-anchor) —— cluster 变小 ⇒ 放大更多 ⇒ 单步弧长
    // 重新顶出规则带。之前只在初始值封过一次，迭代改完 cluster 就直接拿去
    // 插值了，于是「起步预算调大」会把窗口外的步长顶破（窄规则带实测
    // 34.6m > 27.4m 上限）。
    let caps: Option<Vec<f64>> = max_step_mps.map(|vmax| {
        // 封顶必须按**报文口径**的时间差算：报文里 `totalTime` 是整秒累计
        // （真机同款），4.91 秒的采样网格落在相邻整秒上，会有一批点对点
        // 只隔 4 秒。同样的 26m 走 4 秒段就是 6.5 m/s（issue #6 的 2'39"
        // 尖刺正是这么顶到 clamp 的），按毫秒网格封顶根本拦不住它。
        pts.windows(2)
            .map(|w| {
                let dt = (((w[1].time_ms - start_ms) as f64 / 1000.0).floor()
                    - ((w[0].time_ms - start_ms) as f64 / 1000.0).floor())
                .max(1.0);
                vmax * dt * 1.15
            })
            .collect()
    });
    if let Some(caps) = &caps {
        cap_advances(&mut want, caps, total_len);
    }

    // 打卡点钉在网格上（见 [`anchor_checkpoints`]）：重铺会把网格沿路径平移，
    // 打卡点的命中点被甩到别的圈 ⇒「首次经过」次序乱。
    anchor_checkpoints(&mut want, &arc, pts, checkpoints);

    // 沿原折线插值（want 单调，游标只往前走）
    let mut out = interp_on_polyline(pts, &arc, &want, total_len);
    // 末点必须是原终点（浮点插值可能差最后一位）
    if let Some(last) = out.last_mut() {
        *last = (pts[n - 1].lat, pts[n - 1].lon);
    }

    // 按「首段实测里程」把 cluster 收敛到目标值（窗口内改 cluster 只影响首段）。
    for _ in 0..3 {
        // 量法与 `segment_json` 完全一致：在边界那一秒**插值**出累计里程，
        // 不能直接取「边界后的第一个采样点」，两者差的正是半个间隔。
        let mut measured = 0.0f64;
        for i in 1..n {
            let d = geo::distance(out[i - 1], out[i]);
            let (t0, t1) = (pts[i - 1].time_ms, pts[i].time_ms);
            if t1 <= bound_time {
                measured += d;
            } else {
                let frac = if t1 > t0 {
                    ((bound_time - t0) as f64 / (t1 - t0) as f64).clamp(0.0, 1.0)
                } else {
                    1.0
                };
                measured += d * frac;
                break;
            }
        }
        let err = target_first - measured;
        if err.abs() <= total_len * 0.0005 {
            break;
        }
        // 下限用 min_per_point：收敛的目标是「首段里程 = 起步预算」，但它会把
        // cluster 一路压回 ~8m，窗口内每点又只剩 0.36m，配速图开头重新断线。
        // 两个目标冲突时，用户看得见的那条线优先——首段里程是内部指标。
        //
        // 上界必须取 max，不能直接用 total_len*0.05：短而密的轨迹（平均点距
        // <2.79m）会让 min_per_point 大于 0.05*total_len，而 f64::clamp 在
        // min > max 时是 panic 而不是饱和截断，整条链路直接崩。
        //
        // 上界还要跟着**起步预算**走：预算调到 5% 以上时，写死的 5% 上界会把
        // cluster 卡住，旋钮拧到底也没反应。
        let hi = (total_len * startup_dist_ratio.max(0.05))
            .max(total_len * 0.05)
            .max(min_per_point);
        let next = (cluster + err).clamp(min_per_point, hi);
        if (next - cluster).abs() < 1e-6 {
            break;
        }
        cluster = next;
        // 重算 want 的窗口内段与窗口外锚点
        want.clear();
        for i in 0..k {
            let t = i as f64 / denom_in;
            want.push(cluster * t);
        }
        for &a in &arc[k..n] {
            let f = if span_out > 1e-9 {
                ((a - anchor) / span_out).clamp(0.0, 1.0)
            } else {
                1.0
            };
            want.push(cluster + (total_len - cluster) * f);
        }
        // 重新封一次顶：cluster 变了 ⇒ 窗口外的放大系数变了（见上面的 caps
        // 注释）。不重封的话，窗口外的单步弧长会重新顶出规则带。
        if let Some(caps) = &caps {
            cap_advances(&mut want, caps, total_len);
        }
        // 重新钉一次：cluster 变了，窗口内的弧长也变了。
        anchor_checkpoints(&mut want, &arc, pts, checkpoints);
        out = interp_on_polyline(pts, &arc, &want, total_len);
    }
    for (i, (la, lo)) in out.into_iter().enumerate() {
        pts[i].lat = la;
        pts[i].lon = lo;
    }
}

/// 沿原折线按目标弧长插值出坐标（`want` 必须单调不减）。
///
/// 末点强制取原折线的末点（浮点插值可能差最后一位）。
fn interp_on_polyline(
    pts: &[TrackPoint],
    arc: &[f64],
    want: &[f64],
    total_len: f64,
) -> Vec<(f64, f64)> {
    let n = pts.len();
    let mut out = Vec::with_capacity(n);
    let mut j = 0usize;
    for &s in want {
        let target = s.clamp(0.0, total_len);
        while j + 1 < n && arc[j + 1] < target {
            j += 1;
        }
        let hi = (j + 1).min(n - 1);
        let seg = arc[hi] - arc[j];
        let frac = if seg > 0.0 {
            ((target - arc[j]) / seg).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let (p0, p1) = (pts[j], pts[hi]);
        out.push((
            p0.lat + (p1.lat - p0.lat) * frac,
            p0.lon + (p1.lon - p0.lon) * frac,
        ));
    }
    if let Some(last) = out.last_mut() {
        *last = (pts[n - 1].lat, pts[n - 1].lon);
    }
    out
}

/// 把重铺后的采样网格「钉」在打卡点上。
///
/// 每个打卡点找重铺网格里离它最近的那个采样点，把该点的目标弧长改成打卡点
/// 在折线上的投影弧长（落在相邻两个采样点之间）。网格因此在打卡点附近有一处
/// 轻微的疏密调整（真机的点距本来就在 0~31m 之间晃），但**打卡点一定被命中**。
///
/// 不钉会怎样（实测，某校 3km/18min / 5 个打卡点）：
///
/// - 窗口外的重铺是仿射映射（`[anchor, total_len] → [cluster, total_len]`），
///   整段网格沿路径**平移**，起步段平移最多 167m；
/// - 平移之后压缩出来的路径离打卡点最远能差 19.9m —— 打卡点的命中点没了；
/// - 服务端按 10m 半径找「首次经过」，找不到第一圈的那次，于是首次经过落到
///   后面几圈，「按顺序通过所有点位」失败（24 个种子 4 个乱序；生产上自检
///   直接报「#4 先于 #0 被经过」）。
fn anchor_checkpoints(
    want: &mut [f64],
    arc: &[f64],
    pts: &[TrackPoint],
    checkpoints: &[(f64, f64)],
) {
    if checkpoints.is_empty() || want.len() < 3 {
        return;
    }
    let xy: Vec<(f64, f64)> = pts.iter().map(|p| (p.lat, p.lon)).collect();
    // 打卡点 → 它在折线**首次经过段**里最近点的弧长（不是进入半径的那个点：
    // 钉在进入点会让采样点离点位差出大半个半径，见 [`first_pass_arc_on`]）。
    let mut items: Vec<f64> = checkpoints
        .iter()
        .filter_map(|cp| first_pass_arc_on(&xy, arc, *cp, CHECKPOINT_SNAP_MAX_M))
        .map(|(a, _)| a)
        .collect();
    if items.is_empty() {
        return;
    }
    // 按弧长排序：先钉前面的，后面的钉点才不会把前面的挤掉。
    items.sort_by(f64::total_cmp);
    let mut taken: Vec<usize> = Vec::with_capacity(items.len());
    for arc_cp in items {
        let mut idx = usize::MAX;
        let mut best = f64::INFINITY;
        for (i, &w) in want.iter().enumerate() {
            if taken.contains(&i) || i == 0 || i + 1 >= want.len() {
                continue;
            }
            let d = (w - arc_cp).abs();
            if d < best {
                best = d;
                idx = i;
            }
        }
        if idx == usize::MAX {
            continue;
        }
        // 钉在相邻两个采样点之间：网格的单调性不能破。
        let lo = want[idx - 1] + MIN_SAMPLE_GAP_M;
        let hi = want[idx + 1] - MIN_SAMPLE_GAP_M;
        if lo >= hi {
            continue;
        }
        want[idx] = arc_cp.clamp(lo, hi);
        taken.push(idx);
    }
}

// ===================== 上报采样节奏（等时间，不是等距离） =====================
//
// 真机对象 `evidence/obs_real_20261002.json`（114 点 / 555 秒 / 1683.83m）
// 逐点统计出来的结论只有一句话：**设备按时间取样，距离是测出来的结果**。
//
// | 量 | 真机分布 |
// |---|---|
// | `ΔtotalTime` | 5 秒 × 109、4 秒 × 1、3 秒 × 2、0 秒 × 1（起步两个点同一秒）→ 均值 **4.9115** |
// | `ΔtotalDis`  | 0 ~ 31.07 m，均值 14.90、标准差 9.44；只有 38.9% 落在 10~20 m |
//
// 时间是常量、距离是变量 —— 反过来（等距离 5 m/点）就是 1.65 秒/点，
// 一条 1683m / 555s 的轨迹会出 337 个点，是**真机采样率的三倍**。形状对、
// 节奏错，服务端只要看一眼 `ΔtotalTime` 的分布就能分辨。

/// 生产上报采样间隔（秒/点）。
///
/// 与真机稳态完全一致：真机 113 个间隔里 109 个恰好 5 秒。
pub const SAMPLE_INTERVAL_SEC: f64 = 5.0;

/// 真机实测平均间隔：555 秒 ÷ 113 个间隔 = 4.9115 秒/点。
///
/// 报文里的 `totalTime` 只到秒，这个值就是判断「节奏对不对」的标尺：
/// 自己的采样如果偏离它，说明上报的点数和真机不是同一个量级。
pub const REAL_MEAN_INTERVAL_SEC: f64 = 4.9115;

/// 逐点速度下限相对「规则配速下限」的比例。
///
/// 规则里的配速是一个**平均**约束，不是逐点约束。按 1.0 倍当逐点下限时，
/// `ΔtotalDis` 标准差只有真机的 1/5；放宽到 0.3 倍后实测标准差 9.41 米、
/// 最大 31.45 米，与真机的 9.44 / 31.07 同一量级（见 `kinematics::KinParams`
/// 的 `sigma`）。
pub const SPEED_FLOOR_RATIO: f64 = 0.3;

/// 逐点速度的绝对下限（m/s）。真机最慢的采样点落到过 0.06 m/s，
/// 再低就等价于「完全静止」，会被服务端的分桶判成停车。
pub const MIN_POINT_SPEED_MPS: f64 = 0.25;

/// 起步窗口里额外那个点的时间戳（秒）。
///
/// 5 秒网格对 555 秒只能给出 112 个点（0,5,…,555），真机是 114 个：
/// 前三个时间戳是 `0 / 0 / 3`（两个点的 `totalTime` 都是 0），也就是说
/// **起步窗口里多上报了两个点**。这也正是「平均 4.91 秒」而不是 5.00 秒的成因，
/// 以及 `queueNum` 起步段 19 个点这个形状的来源（见 [`queue_num`]）。
///
/// 那两个点里只有 `3` 发得出去：重复的 `0` 会被 `preflight` 的
/// `TRACK_TIME_ORDER`（严格递增）拦下。所以这里**只保留 3 秒那一个**，
/// 代价是比真机少一个点（113 vs 114），换来的是发出去的每一个
/// `ΔtotalTime` 都真的出现在真机直方图里（3 / 4 / 5 秒），不会凭空造出
/// 1 秒、2 秒这种真机一次都没有的间隔。
const STARTUP_HEAD_SEC: i64 = 3;

/// 收尾段允许的最短间隔（秒）。
///
/// 真机末端是 `5 / 5 / 4`、中段偶发 3 秒，最短非零间隔就是 3 秒。
/// 收尾若只剩 1~2 秒，宁可把余数摊进倒数第二格（3~4 秒），
/// 也不要在报文尾部留一个真机不存在的短间隔。
const MIN_TAIL_SEC: i64 = 3;

/// 上报点的拐角保护容差（米）。
///
/// 采样从 5 m 放大到 15 m 之后，`[i, i+1]` 两点之间的弦会切掉折线拐角：
/// 5 m 时间距下切角上限约 2.5 m，15 m 时涨到约 7.5 m——楼体外扩只有 3 m，
/// 这个量级足以让轨迹从楼角穿过去。所以任何一个区间的弦只要偏离原折线
/// 超过这个值，就把被切掉的顶点补成额外上报点。
pub const CORNER_CHORD_TOL_M: f64 = 2.0;

/// 只对**折返级**的急转做切角保护的最小转角（度）。
///
/// 为什么不是「所有转角」：密采样折线上本来就带着 GPS 抖动
/// （`campus_oval_track` 的 OU 噪声 σ=1.1m），5m 一步的横向抖动能让相邻三点
/// 转出 45~55°——实测一条干净的操场轨迹会被补上 6 个点（114 → 120），
/// 点数与 5 秒节奏当场双双失真。而真拐角（折返、入场尾巴接跑道）在 120° 以上，
/// 这个阈值把「数据抖动」和「几何急转」彻底分开。
///
/// 真正必须防的是**穿墙**，那条走 `blockers` 判据（弦与楼体/水面相交就补点），
/// 与转角无关。
pub const CORNER_MIN_TURN_DEG: f64 = 120.0;

/// 上报采样时间轴：等时间网格（整数秒，严格递增）。
///
/// - 主体是 `interval_sec` 的等时间网格，末点精确落在 `total_sec`；
/// - 起步窗口（时长 ≥20 秒时）多一个 `STARTUP_HEAD_SEC`（3 秒）的点，
///   复现真机 `0 / 0 / 3` 里那个能发出去的 3 秒——重复的 `0` 因严格递增
///   要求发不出去（见该常量的说明）；
/// - **收尾余数摊进最后两格**：余数只有 1~2 秒时，宁可把它并进倒数第二格
///   （落点仍是 3~5 秒），也不在尾部留一个真机没有的 1 秒 / 2 秒间隔。
///
/// 这样 555 秒出 113 个点、`ΔtotalTime` 直方图是 `{3:2, 4:1, 5:109}`，
/// 与真机的 `{0:1, 3:2, 4:1, 5:109}` 只差那个发不出去的重复 0。
///
/// 返回绝对毫秒戳，`times[0] == start_ms`、`times[last] == start_ms + total_sec*1000`。
#[must_use]
pub fn sample_times(total_sec: i64, start_ms: i64, interval_sec: f64) -> Vec<i64> {
    if total_sec <= 0 {
        return vec![start_ms];
    }
    let step_ms = ((interval_sec.max(1.0) * 1000.0).round() as i64).max(1000);
    let total_ms = total_sec * 1000;
    let mut rel: Vec<i64> = vec![0];
    // 起步额外点只在「时长够长 + 间隔够宽」时才有意义（否则挤不出 ≥3 秒的段）
    let mut cursor = 0i64;
    if total_sec >= 20 && step_ms >= STARTUP_HEAD_SEC * 1000 {
        rel.push(STARTUP_HEAD_SEC * 1000);
        cursor = STARTUP_HEAD_SEC * 1000;
    }
    // 主体：等时间台阶。格子数按「末格至少 MIN_TAIL_SEC」反推，
    // 这样余数天然落在 [MIN_TAIL_SEC, MIN_TAIL_SEC+step) 而不是 [0, step)。
    let min_tail_ms = (MIN_TAIL_SEC * 1000).min(step_ms);
    let cells = ((total_ms - cursor - min_tail_ms) / step_ms).max(0);
    for i in 1..=cells {
        rel.push(cursor + i * step_ms);
    }
    let body_end = cursor + cells * step_ms;
    let tail = total_ms - body_end;
    if tail > 0 {
        if tail > step_ms {
            // 余数超过一格：拆成两格。落点取整到秒，避免 3.5 秒这种真机没有的值。
            let half = ((tail / 2) / 1000) * 1000;
            if half >= min_tail_ms && tail - half >= min_tail_ms {
                rel.push(body_end + half);
            }
        }
        rel.push(total_ms);
    }
    rel.dedup();
    rel.into_iter().map(|d| start_ms + d).collect()
}

/// 相邻采样点在弧长上至少留出的间距（米）。
///
/// 打卡点对齐时把某个采样点推到点位弧长上，两侧会被压缩；没有这条下限，
/// 极端情况下两个采样点会落到同一点（位移 0 的采样点比位置略偏更可疑）。
pub const MIN_SAMPLE_GAP_M: f64 = 0.5;

/// 折线上离 `p` 最近的点，返回 `(弧长, 距离)`。
///
/// `arc[i]` 是第 `i` 个顶点的累计弧长。逐段投影，取最近的一段。
#[must_use]
pub fn nearest_arc_on(path: &[(f64, f64)], arc: &[f64], p: (f64, f64)) -> (f64, f64) {
    let n = path.len();
    if n == 0 {
        return (0.0, f64::INFINITY);
    }
    if n == 1 || arc.len() != n {
        return (0.0, geo::distance(path[0], p));
    }
    let mut best = (0.0f64, f64::INFINITY);
    for i in 0..n - 1 {
        let (a, b) = (path[i], path[i + 1]);
        let seg = arc[i + 1] - arc[i];
        if seg <= 1e-9 {
            let d = geo::distance(a, p);
            if d < best.1 {
                best = (arc[i], d);
            }
            continue;
        }
        // 米制平面上的投影（校园尺度足够：几十公里内误差可忽略）
        let mlat = geo::M_PER_DEG_LAT;
        let mlng = geo::m_per_deg_lng(p.0);
        let (ax, ay) = ((a.1 - p.1) * mlng, (a.0 - p.0) * mlat);
        let (bx, by) = ((b.1 - p.1) * mlng, (b.0 - p.0) * mlat);
        let (dx, dy) = (bx - ax, by - ay);
        let len2 = dx * dx + dy * dy;
        let t = if len2 > 1e-12 {
            -((ax * dx) + (ay * dy)) / len2
        } else {
            0.0
        }
        .clamp(0.0, 1.0);
        let (px, py) = (ax + dx * t, ay + dy * t);
        let d = (px * px + py * py).sqrt();
        if d < best.1 {
            best = (arc[i] + seg * t, d);
        }
    }
    best
}

/// 折线上**首次**经过 `p` 的位置（半径 `radius_m` 内），返回 `(弧长, 距离)`。
///
/// 与 [`nearest_arc_on`] 的区别在**多圈轨迹**上很要命：同一个打卡点每一圈都会
/// 经过，「全局最近」落在哪一圈完全由 GPS 噪声决定（同一份轨迹、不同种子实测
/// 落在不同圈）。而服务端判「按顺序通过所有点位」看的是**首次**经过的次序，
/// 所以对齐与吸附都必须落在**首次**经过的那一圈上——落错圈，首次经过就被推到
/// 后面几圈，次序直接乱掉（实测某校 3km/18min：24 个种子里 3 个乱序，
/// 生产上表现为自检报「#4 先于 #0 被经过」）。
///
/// 返回的是首次进入 `radius_m` 的那一趟里**离 `p` 最近**的投影点（垂足），
/// 不是「刚跨过半径边界」的那个入口：入口离点位几乎正好 `radius_m`，拿它当
/// 钉扎/对齐目标，采样点会被放到点位前方 10~20m 的弧长上，服务端的首次命中
/// 反而漂到后面几圈（实测 P3 的首次命中被推到第 3 圈、次序变 P1→P2→P4→P5→P3）。
///
/// 半径内一次都没经过 ⇒ 返回 `None`（整条轨迹压根不经过它，交给
/// [`crate::track::preflight`] 报 `CP_MISS`，不硬拽）。
#[must_use]
pub fn first_arc_on(
    path: &[(f64, f64)],
    arc: &[f64],
    p: (f64, f64),
    radius_m: f64,
) -> Option<(f64, f64)> {
    let n = path.len();
    if n == 0 || arc.len() != n {
        return None;
    }
    if n == 1 {
        let d = geo::distance(path[0], p);
        return if d < radius_m { Some((0.0, d)) } else { None };
    }
    // 米制平面上的投影（校园尺度足够：几十公里内误差可忽略）
    let mlat = geo::M_PER_DEG_LAT;
    let mlng = geo::m_per_deg_lng(p.0);
    // 第 i 段上的垂足：(弧长, 距离)
    let proj = |i: usize| -> (f64, f64) {
        let (a, b) = (path[i], path[i + 1]);
        let seg = arc[i + 1] - arc[i];
        let (ax, ay) = ((a.1 - p.1) * mlng, (a.0 - p.0) * mlat);
        let (bx, by) = ((b.1 - p.1) * mlng, (b.0 - p.0) * mlat);
        let (dx, dy) = (bx - ax, by - ay);
        let len2 = dx * dx + dy * dy;
        let t = if len2 > 1e-12 {
            (-((ax * dx) + (ay * dy)) / len2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let (px, py) = (ax + dx * t, ay + dy * t);
        (arc[i] + seg * t, (px * px + py * py).sqrt())
    };
    // ① 首次进入半径：第一段垂距 < radius 的段
    let mut start = None;
    for i in 0..n - 1 {
        if proj(i).1 < radius_m {
            start = Some(i);
            break;
        }
    }
    let start = start?;
    // ② 这一趟的连续段（直到某段垂距 ≥ radius 离开）里取最小距离
    let mut best = proj(start);
    for i in start + 1..n - 1 {
        let (a, d) = proj(i);
        if d >= radius_m {
            break;
        }
        if d < best.1 {
            best = (a, d);
        }
    }
    Some(best)
}

/// 折线上**首次经过段里离 `p` 最近**的位置，返回 `(弧长, 距离)`。
///
/// 与 [`first_arc_on`] 的分工：那个返回「进入半径」的位置，够用来判经过次序；
/// 这个返回同一段里的最近点，用来把采样点**钉到点位上**。钉在进入点上会差
/// 出大半个半径——采样点落在服务端 10m 命中圈外，等于这个打卡点没被经过，
/// 首次经过被推到下一圈，次序就乱了。
///
/// 只在**首次**进入半径的那一段里找，不取全局最近：多圈轨迹上全局最近落在
/// 哪一圈由噪声决定（理由同 [`first_arc_on`]）。
#[must_use]
pub fn first_pass_arc_on(
    path: &[(f64, f64)],
    arc: &[f64],
    p: (f64, f64),
    radius_m: f64,
) -> Option<(f64, f64)> {
    let n = path.len();
    if n == 0 || arc.len() != n {
        return None;
    }
    if n == 1 {
        let d = geo::distance(path[0], p);
        return if d < radius_m { Some((0.0, d)) } else { None };
    }
    let mut best: Option<(f64, f64)> = None;
    for i in 0..n - 1 {
        let (s, d) = seg_projection(path[i], path[i + 1], p, arc[i], arc[i + 1]);
        if d < radius_m {
            if best.is_none_or(|(_, bd)| d < bd) {
                best = Some((s, d));
            }
        } else if best.is_some() {
            // 走出首次经过段就停，别把后面几圈的经过算进来
            break;
        }
    }
    best
}

/// 线段 `a→b` 上离 `p` 最近的点：返回 `(弧长, 距离)`。
///
/// 在米制平面上投影（校园尺度足够：几十公里内误差可忽略），弧长在
/// `[arc_a, arc_b]` 里按投影参数插值。
fn seg_projection(
    a: (f64, f64),
    b: (f64, f64),
    p: (f64, f64),
    arc_a: f64,
    arc_b: f64,
) -> (f64, f64) {
    let mlat = geo::M_PER_DEG_LAT;
    let mlng = geo::m_per_deg_lng(p.0).max(1.0);
    let (ax, ay) = ((a.1 - p.1) * mlng, (a.0 - p.0) * mlat);
    let (bx, by) = ((b.1 - p.1) * mlng, (b.0 - p.0) * mlat);
    let (dx, dy) = (bx - ax, by - ay);
    let len2 = dx * dx + dy * dy;
    let t = if len2 > 1e-12 {
        (-((ax * dx) + (ay * dy)) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let (px, py) = (ax + dx * t, ay + dy * t);
    (arc_a + (arc_b - arc_a) * t, (px * px + py * py).sqrt())
}

/// 折线上弧长 `s` 处的坐标（二分定位，零长度段按起点处理）。
fn point_at_arc(path: &[(f64, f64)], arc: &[f64], s: f64) -> (f64, f64) {
    let n = path.len();
    if n == 0 {
        return (0.0, 0.0);
    }
    if n == 1 {
        return path[0];
    }
    let target = s.clamp(0.0, arc[n - 1]);
    let (mut lo, mut hi) = (0usize, n - 1);
    while hi - lo > 1 {
        let mid = usize::midpoint(lo, hi);
        if arc[mid] <= target {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let seg = arc[hi] - arc[lo];
    let f = if seg > 1e-9 {
        ((target - arc[lo]) / seg).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (
        path[lo].0 + (path[hi].0 - path[lo].0) * f,
        path[lo].1 + (path[hi].1 - path[lo].1) * f,
    )
}

/// 点到弦 `a→b` 的距离（米）。
fn dev_from_chord(a: (f64, f64), b: (f64, f64), p: (f64, f64)) -> f64 {
    let mlat = geo::M_PER_DEG_LAT;
    let mlng = geo::m_per_deg_lng(p.0).max(1.0);
    let (ay, ax) = (a.0 * mlat, a.1 * mlng);
    let (by, bx) = (b.0 * mlat, b.1 * mlng);
    let (py, px) = (p.0 * mlat, p.1 * mlng);
    let (dy, dx) = (by - ay, bx - ax);
    let l2 = dy * dy + dx * dx;
    let t = if l2 < 1e-12 {
        0.0
    } else {
        (((py - ay) * dy + (px - ax) * dx) / l2).clamp(0.0, 1.0)
    };
    let (qy, qx) = (ay + t * dy, ax + t * dx);
    ((py - qy).powi(2) + (px - qx).powi(2)).sqrt()
}

/// 折线顶点 `j` 处的转角（度）。端点或零长度边返回 0。
fn turn_deg(path: &[(f64, f64)], j: usize) -> f64 {
    if j == 0 || j + 1 >= path.len() {
        return 0.0;
    }
    let mlat = geo::M_PER_DEG_LAT;
    let mlng = geo::m_per_deg_lng(path[j].0).max(1.0);
    let v = |a: (f64, f64), b: (f64, f64)| ((b.0 - a.0) * mlat, (b.1 - a.1) * mlng);
    let (y1, x1) = v(path[j - 1], path[j]);
    let (y2, x2) = v(path[j], path[j + 1]);
    let l1 = (y1 * y1 + x1 * x1).sqrt();
    let l2 = (y2 * y2 + x2 * x2).sqrt();
    if l1 < 1e-9 || l2 < 1e-9 {
        return 0.0;
    }
    let cross = (y1 * x2 - x1 * y2).abs();
    let dot = y1 * y2 + x1 * x2;
    cross.atan2(dot).to_degrees()
}

/// 区间 `(s0, s1)` 里偏离弦最远的折线顶点：`(该顶点的弧长, 偏离米数)`。
///
/// `min_turn_deg` 是转角门槛：`CORNER_MIN_TURN_DEG` 只挑折返级的急转，
/// `0.0` 表示不限（穿墙判据用——弦已经压到楼上了，哪个顶点能绕开就用哪个）。
fn worst_corner(
    path: &[(f64, f64)],
    arc: &[f64],
    s0: f64,
    s1: f64,
    min_turn_deg: f64,
) -> Option<(f64, f64)> {
    if s1 <= s0 + 1e-9 {
        return None;
    }
    let a = point_at_arc(path, arc, s0);
    let b = point_at_arc(path, arc, s1);
    let mut best: Option<(f64, f64)> = None;
    for j in arc.partition_point(|x| *x <= s0)..path.len() {
        if arc[j] >= s1 {
            break;
        }
        if arc[j] <= s0 || turn_deg(path, j) < min_turn_deg {
            continue;
        }
        let d = dev_from_chord(a, b, path[j]);
        if best.is_none_or(|(_, bd)| d > bd) {
            best = Some((arc[j], d));
        }
    }
    best
}

/// 两条线段是否严格相交（端点重合不算）。
///
/// 坐标必须在**米**制下调用。经纬度下这里的叉积是 ~1e-10 量级，
/// 两个叉积相乘只剩 1e-20，任何绝对 epsilon 都会把「相交」判成「不相交」
/// ——第一版就是这么漏的：弦明明从楼里穿过去，判据全给了 false。
fn seg_cross(a: (f64, f64), b: (f64, f64), c: (f64, f64), d: (f64, f64)) -> bool {
    let orient = |p: (f64, f64), q: (f64, f64), r: (f64, f64)| -> f64 {
        (q.0 - p.0) * (r.1 - p.1) - (q.1 - p.1) * (r.0 - p.0)
    };
    let (o1, o2) = (orient(a, b, c), orient(a, b, d));
    let (o3, o4) = (orient(c, d, a), orient(c, d, b));
    let eps = 1e-6;
    o1 * o2 < -eps && o3 * o4 < -eps
}

/// 线段 `a→b` 是否与任何一个障碍多边形相交（含端点落在多边形内部）。
///
/// 采样间距放大到 15 m 之后，「两端都在楼外、中间穿过楼」这种段变得常见
/// （5 m 时间距时楼体两端至少有一个点在里面，`avoid_blockers` 的逐点推出
/// 能兜住）。这是**唯一**真正会造成轨迹穿墙的情形，所以判据直接落在它上面：
/// 弦与楼体相交就补一个上报点绕开。
fn chord_hits_blocker(a: (f64, f64), b: (f64, f64), blockers: &[Vec<(f64, f64)>]) -> bool {
    let mlat = geo::M_PER_DEG_LAT;
    let mlng = geo::m_per_deg_lng(a.0).max(1.0);
    // 以 `a` 为原点换算到米，叉积的量级才够大（见 [`seg_cross`]）
    let to_m = |p: (f64, f64)| ((p.0 - a.0) * mlat, (p.1 - a.1) * mlng);
    let (am, bm) = ((0.0, 0.0), to_m(b));
    for poly in blockers {
        if poly.len() < 3 {
            continue;
        }
        if fence_route::point_in_poly(poly, a) || fence_route::point_in_poly(poly, b) {
            return true;
        }
        let mp: Vec<(f64, f64)> = poly.iter().map(|p| to_m(*p)).collect();
        for i in 0..mp.len() {
            if seg_cross(am, bm, mp[i], mp[(i + 1) % mp.len()]) {
                return true;
            }
        }
    }
    false
}

/// 起步窗口前两个桶几乎是原地（GPS 刚锁定的漂移期）——**下界**。
///
/// 真机 20 条样本的前两桶合计是 5.3 ~ 86.9 米，中位 33.2 米，≤10 米只有 2/20。
/// 取 5.5 作下界是「物理上最保守」的一端：12 米/桶已经等于 2.4 m/s，再往上
/// 就会撞上逐点速度闸门（`MAX_POINT_SPEED_MPS`）。
pub const STARTUP_HOLD_M: f64 = 5.5;

/// 起步窗口保持段的**上界**（米）。
///
/// 12 米 / 5 秒 = 2.4 m/s，落在真机「起步后立刻进正常带」的区间里，不会顶到
/// 逐点速度上限。见 [`startup_hold_m`]。
pub const STARTUP_HOLD_M_MAX: f64 = 12.0;

/// 本条记录的起步保持距离：在 `[STARTUP_HOLD_M, STARTUP_HOLD_M_MAX]` 里按 `seed`
/// 取一个确定值。
///
/// 为什么不能是固定常量：把 5.5 钉死等于让**每条记录**的前两桶都恒定在 2.x 米，
/// 而真实数据里 ≤10 米只有 2/20（10 分位以下）。单条看没问题，跨记录完全一致
/// 就是规律特征——同一账号连跑十几次，起步两桶一模一样。
///
/// 按 `seed` 取值而不是全局随机：同一组参数 + 同一 `start_ms` 必须可复现，
/// 否则 golden 与种子扫描都会随机变红。
#[must_use]
pub fn startup_hold_m(seed: u64) -> f64 {
    // splitmix64 尾段：一次混合就够，不需要引入 rand 依赖。
    let mut x = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^= x >> 31;
    // 取高 53 位的定点小数，得到 [0, 1) 的均匀值。
    let u = (x >> 11) as f64 / (1u64 << 53) as f64;
    STARTUP_HOLD_M + (STARTUP_HOLD_M_MAX - STARTUP_HOLD_M) * u
}

/// 起步窗口的弧长按**里程预算**重新分配。
///
/// 真机形态：起步 36~41 秒（固定 40 秒）里只走完全程 1.1% 的里程（555 秒
/// 那份 114 点样本里前 18 点走 13.6 m，0.76 m/点），之后一路加速到主体配速。
///
/// ⚠️ 原来这一步是 [`compress_startup`] 在**采样之后**做的「弧长重铺」。
/// 那时起步窗口里已经坐满了采样点（实测某校 5 个打卡点有 4 个落在窗口内），
/// 重铺把整个窗口压到预算里 ⇒ **连打卡点一起压扁**：实测压缩后相邻打卡点
/// 只剩 5.5 m，而服务端按 10 m 半径判「首次经过」⇒ 两次经过撞成同一下标 ⇒
/// 「按顺序通过所有点位」失败。
///
/// 改在**采样之前**做：弧长分配阶段就把窗口压进预算，采样点自然落在压扁后
/// 的窗口上。窗口内没有打卡点被撑开的位置 ⇒ 打卡点留在窗口外 ⇒ 首过序不再
/// 被压缩破坏。窗口外的点按比例铺到剩余弧长（总里程不变，主体段因此略快
/// ——「前慢后快」正是真机的形态）。
fn apply_startup_budget(s: &mut [f64], k: usize, target_window: f64, total_len: f64, hold_m: f64) {
    let n = s.len();
    if k < 2 || k > n || target_window <= 0.0 || target_window >= total_len {
        return;
    }
    let anchor = s[k - 1];
    let span = total_len - anchor;
    if span <= 1e-9 {
        return;
    }
    let old: Vec<f64> = s.to_vec();
    // 窗口内分两段：前一半几乎不动，后一半把剩余预算铺开。
    //
    // 真机 1200000003（173 桶）前 4 个桶是 3.1 / 2.4 / 24.0 / 26.7 米：
    // 前两个桶合计只占首段里程的 9.8%，第 3 个桶起就是主体配速。线性平铺
    // 会让 40 秒里的 4 个桶各拿四分之一预算（约 12 米/桶，配速 12'），
    // 配速图上一整段偏慢，不是真机的「起跑后立刻进正常带」。
    //
    // `+1` 是因为桶边界落在两个采样点之间、按时间插值：不把下一格也算进
    // 保持段，第 2 个桶会吃到跨度跳变的一部分，落到 27'/km。
    let hold = ((k - 1) / 2 + 1).min(k - 2);
    if hold >= 1 {
        let hold_dist = hold_m.min(target_window);
        for (i, v) in s.iter_mut().enumerate().take(hold + 1) {
            *v = hold_dist * (i as f64) / (hold as f64);
        }
        let rest_points = (k - 1 - hold) as f64;
        for (i, v) in s.iter_mut().enumerate().take(k).skip(hold + 1) {
            *v = hold_dist + (target_window - hold_dist) * ((i - hold) as f64) / rest_points;
        }
    } else {
        for (i, v) in s.iter_mut().enumerate().take(k) {
            *v = target_window * (i as f64) / ((k - 1) as f64);
        }
    }
    let rest = total_len - target_window;
    for i in k..n {
        let f = ((old[i] - anchor) / span).clamp(0.0, 1.0);
        s[i] = target_window + rest * f;
    }
}

/// GPS 掉点比例。
///
/// 上游基准（rrid 1200000001，114 点 / 113 段，`evidence/obs_real_20261002.json`）：
/// `ΔtotalDis` 的 `==0` 段有 12 段（10.6%）。那条记录的分布是均值 14.90、
/// sd 9.40、最大 31.07、`>20m` 36 段、`<5m` 28 段。
///
/// fork 标定（2026-12-14 真机记录，2.49 km / 24'35"，约 298 个采样点）：
/// App 配速图里「红线扎到底」的深刺只有 3 次，约 1% 的点。按 10.6% 掉点，
/// 41 分钟的跑步会有 53 根深刺，真机同长度的记录里是 5 根左右。
/// 深刺数是按配速图数出来的，不是逐点 `ΔtotalDis`，所以这里是推断值。
///
/// 掉点的形态是「位移计数器冻结在原地，下一段再把里程补回来」。
pub const GPS_DROPOUT_RATIO: f64 = 0.010;

/// 掉点落点与打卡点的净空（米）。
///
/// 打卡点的「命中点」是**欧氏最近**的那个采样点（`snap_checkpoints` 的手法）。
/// 掉点会把一个采样点**往回拉**（`s[i+1] = s[i]`）⇒ 如果它恰好是某个打卡点
/// 的最近点，那个打卡点的命中点就换成了后面一个 ⇒ 「首次经过」次序乱
/// （实测 dist 2900 / seed 12：cp#3 的命中点从 60 跳到 100）。
///
/// ⇒ 掉点落点离任何打卡点不足这个距离的候选，一律放弃。
pub const GPS_DROPOUT_CLEAR_M: f64 = 30.0;

/// 让少数采样点的位移**恰好为 0**（真机的「GPS 冻结」形态）。
///
/// ## 为什么需要
///
/// 真机的 `ΔtotalDis` 分布里有 12 个**真正的 0**；我们此前一个都没有
/// —— `MIN_SAMPLE_GAP_M = 0.5` 把相邻采样点钉开，于是我们的分布变成
/// 「更散但没有零点」（`>20m` 47 / `<5m` 44 / `==0` 0），
/// 真机是「多数落在中段 + 少数几乎不动」。这个差别逐点可见。
///
/// ## 怎么做（**在弧长上做 ⇒ 总里程天然守恒**）
///
/// ```text
/// s[i+1] = s[i]     这一段位移 0（计数器冻结在原地）
/// s[i+2] 不动       下一段把两步的里程一起走完（补回来）
/// ```
///
/// 于是总里程一点不变，而 `ΔtotalDis` 的分布里多出真机那样的 0，
/// 同时紧跟着的一段变长（≈2 倍）—— 真机的最大 `ΔtotalDis` 31.07m
/// 就是这么来的。
///
/// ## 约束
///
/// - 不落在起步窗口里（窗口内的点本来就挤在一起，而且真机窗口内速度写 0）；
/// - 离打卡点弧长 ≥ [`GPS_DROPOUT_CLEAR_M`]（钉在打卡点上的点不能动）；
/// - 相邻两段不同时掉（否则会连着两段 0，真机没有这种形状）。
///
/// 返回掉了几段。
#[expect(
    clippy::too_many_arguments,
    reason = "掉点要同时拿到弧长网格、几何、打卡点与三档阈值"
)]
pub fn apply_gps_dropouts(
    s: &mut [f64],
    path: &[(f64, f64)],
    arc: &[f64],
    blockers: &[Vec<(f64, f64)>],
    seed: u64,
    startup_k: usize,
    protected: &[(f64, f64)],
    max_catchup_m: f64,
) -> usize {
    let n = s.len();
    if n < 6 {
        return 0;
    }
    // 目标个数：真机比例（12/113）。
    let target = (((n - 1) as f64) * GPS_DROPOUT_RATIO).round() as usize;
    if target == 0 {
        return 0;
    }
    // 候选：起步窗口之外、离打卡点足够远。
    let mut cands: Vec<usize> = Vec::new();
    for i in (startup_k + 1)..(n - 2) {
        // ⚠️ 净空按**打卡点坐标**算，不按弧长。
        //
        // 打卡点的「命中点」是**欧氏最近**的那个采样点（`snap_checkpoints`
        // 的手法）。掉点会把一个采样点往回拽 ⇒ 如果它恰好是某个打卡点的
        // 最近点，那个打卡点的命中点就换成了后面一个 ⇒ 「首次经过」次序
        // 乱（实测 dist 2900 / seed 12：cp#3 的命中点从 60 跳到 100 ⇒
        // cp#4（71）反而先到 ⇒ 次序反了）。
        //
        // ⇒ 掉点落点离任何打卡点太近就放弃这一段。
        let landed = point_at_arc(path, arc, s[i]);
        if protected
            .iter()
            .any(|&cp| geo::distance(landed, cp) < GPS_DROPOUT_CLEAR_M)
        {
            continue;
        }
        // 补回来的那一段 = 掉点段 + 它后面那段。掉点把两段里程压进一段，
        // 长度翻倍 ⇒ 真机 `ΔtotalDis` 的 p99 是 30.6m、硬上限 50m
        //（「不像走出来的」）⇒ 候选必须满足补段不超长。
        if s[i + 2] - s[i] > max_catchup_m {
            continue;
        }
        // ⚠️ **补段那条弦不许触发拐角/穿墙补位**。
        //
        // 补位会把「下一个采样点」挪到折线顶点上 ⇒ 几何变了 ⇒ 打卡点的
        // 命中点可能被挪走 ⇒ 「首次经过」次序乱（实测 5 距离 × 24 seed
        // 里 2 个组合乱序：dist 2900/seed 20、dist 3500/seed 7）。
        //
        // 所以候选先自检：补段那条弦如果会压楼、或者切角切得比容差还狠，
        // 这一段就不掉（宁可少掉几个，也不改几何）。
        let pa = point_at_arc(path, arc, s[i]);
        let pb = point_at_arc(path, arc, s[i + 2]);
        if chord_hits_blocker(pa, pb, blockers) {
            continue;
        }
        let cuts_corner = worst_corner(path, arc, s[i], s[i + 2], CORNER_MIN_TURN_DEG)
            .is_some_and(|(_, dev)| dev > CORNER_CHORD_TOL_M);
        if cuts_corner {
            continue;
        }
        // ⚠️ 候选不许落在**路径折返**（发夹）附近。
        //
        // 掉点把点往回拽 ⇒ 发夹处那一批点被拽散 ⇒ 上报折线在那里出现
        // 125°~163° 的尖刺（生产实测，真机没有）。机制：发夹的顶点前后两个
        // 点只差 0.2m（路径自己折回来），掉点把前面那个点拽走 20m ⇒
        // 折线变成「出去 21.9m 再回来 0.2m」⇒ 一个尖刺。
        //
        // 判据 = **弧长 / 弦长**：正常路段 ≈ 1.0；路径折返的区间里
        // 弧长远大于弦长（实测 60×）⇒ 用 2.0 当门槛。
        //
        // 掉点的影响范围是它自己 + 后面两段（补段会把后面两段都拉长），
        // 所以这三段里不许有折返。
        let mut folds = false;
        for j in i..(i + 3).min(n - 1) {
            let pa = point_at_arc(path, arc, s[j]);
            let pb = point_at_arc(path, arc, s[j + 1]);
            let chord = geo::distance(pa, pb).max(0.5);
            if (s[j + 1] - s[j]) > 2.0 * chord {
                folds = true;
                break;
            }
        }
        if folds {
            continue;
        }
        cands.push(i);
    }
    if cands.is_empty() {
        return 0;
    }
    // 伪随机地挑，同 seed 可复现。
    //
    // 必须是真正的哈希。早先用 `i * 0x9E3779B97F4A7C15`（黄金比例常数）再乘一个
    // 常数、取结果最小的那些 i。`i * φ mod 1` 是低差异序列（三距离定理）：
    // 落在任意窄带里的 i 近似等间距。实测 4.91 km / 41 分钟：53 次掉点里 41 次
    // 的间隔恰好是 6 个点（30 秒），其余是 13 / 19 / 25 个点——App 配速图上的
    // 红刺于是成了一把等间距的梳子。
    //
    // 用 splitmix64 的终结混合处理 `(i, seed)`：每一位都参与雪崩，输出与 i 的
    // 大小没有格点结构。
    let mix = |mut z: u64| {
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    };
    let seed_mix = mix(seed ^ 0x9E37_79B9_7F4A_7C15);
    // 用哈希排序而不是 RNG 状态机：挑完就结束，不需要顺序状态。
    let mut ranked: Vec<(u64, usize)> = cands
        .iter()
        .map(|&i| {
            (
                mix((i as u64)
                    .wrapping_add(seed_mix)
                    .wrapping_mul(0x9E37_79B9_7F4A_7C15)),
                i,
            )
        })
        .collect();
    ranked.sort_unstable();
    let mut picked: Vec<usize> = Vec::new();
    for (_, i) in ranked {
        // 相邻两段不同时掉。
        if picked.iter().any(|&j| j.abs_diff(i) < 2) {
            continue;
        }
        picked.push(i);
        if picked.len() >= target {
            break;
        }
    }
    picked.sort_unstable();
    // 落地：这一段位移 0，下一段把两步的里程一起走完（总里程守恒）。
    for &i in &picked {
        s[i + 1] = s[i];
    }
    picked.len()
}

/// 沿折线按**时间**取上报点（等时间采样）。
///
/// 与 [`retime`] 的分工：`retime` 是「几何定了，反推时间」（等距离采样的
/// 配套，段时长随风速抖动）；这里是「时间定了，反推位置」（真机的做法，
/// 时间恒定、距离起伏）。生产走上报采样，`retime` 只剩 CLI 预览在用。
///
/// 几何不受影响：拐角、绕楼、摆动都算在**密采样**的折线上
/// （`RunParams::sample_step_m`，默认 5 m），这里只决定上报哪几个点。
/// 两件事拆开之后，「拐角需要更密」和「节奏必须是 5 秒」不再互斥。
///
/// 位置由速度剖面对时间积分得到：`pace_profile`（OU + 热身 + 终点冲刺 +
/// 弯道预判刹车，与 `retime` 同一套）给出每个上报间隔的平均速度，按
/// `s_i = Σ v·dt` 累计弧长，再在折线上插值。迭代两轮是因为弯道限速依赖
/// 取点位置、取点位置又依赖限速，一轮不够自洽。
///
/// 三条修正规则（都在起步窗口之外才生效——起步窗口里的几何会被
/// [`compress_startup`] 压到几米以内，那一段的弦没有几何意义）：
///
/// 1. **穿墙**：弦与 `blockers`（楼体/水面）相交 → 把下一个采样点挪到那个
///    最能绕开的顶点上。这是 5m → 15m 放大之后唯一真正危险的后果，判据直接
///    落在墙上；
/// 2. **折返**：转角 ≥ [`CORNER_MIN_TURN_DEG`] 且偏离弦超过
///    [`CORNER_CHORD_TOL_M`] → 同样挪到顶点上。只对急转生效，GPS 抖动（能把
///    相邻三点转出 45~55°）不在此列，否则一条干净的操场轨迹会凭空多出 6 个点；
/// 3. **打卡点对齐**：见 [`align_samples_to_checkpoints`]。
///
/// 这些修正都是**挪点**，不往时间网格里插点：插点会把 5 秒间隔切成 1~2 秒，
/// 而真机一次都没有出现过这种间隔（`ΔtotalTime` 直方图只有 {0,3,4,5}），
/// `preflight::SAMPLE_RATE_SHORT`（Fatal）会直接拦。挪点不动时间戳，
/// 节奏零代价。
// 8 个参数看着多，但每一项都是独立的物理/轨控输入（几何、时间轴、噪声种子、
// 速度剖面、上下限、障碍、打卡点）。打包成结构体只会把这些直白的调用点
// 变成一行字面量，读起来更绕。
#[expect(
    clippy::too_many_arguments,
    reason = "the parameters mirror the fields of the sampled track; see
    `sample_by_time` for what each one controls"
)]
#[must_use]
pub fn sample_by_time(
    path: &[(f64, f64)],
    times_ms: &[i64],
    seed: u64,
    kin: &kinematics::KinParams,
    v_floor: f64,
    v_ceil: f64,
    blockers: &[Vec<(f64, f64)>],
    checkpoints: &[(f64, f64)],
) -> Vec<TrackPoint> {
    sample_by_time_with_ratio(
        path,
        times_ms,
        seed,
        kin,
        v_floor,
        v_ceil,
        blockers,
        checkpoints,
        crate::config::global().run.startup_dist_ratio,
    )
}

/// [`sample_by_time`] 的**起步里程预算**可调版本。
///
/// 预算必须**采样与压缩两边一致**（本项目踩过的又一次「量具口径不一致」）：
/// 采样阶段按 1.1% 分配、压缩阶段按 3% 重铺 ⇒ 压缩把窗口外的点平移+拉伸
/// ⇒ 打卡点的命中点被甩到下一圈 ⇒ 首过序乱。
#[expect(
    clippy::too_many_arguments,
    reason = "参数扫描要同时驱动形状、采样与起步预算"
)]
#[must_use]
pub fn sample_by_time_with_ratio(
    path: &[(f64, f64)],
    times_ms: &[i64],
    seed: u64,
    kin: &kinematics::KinParams,
    v_floor: f64,
    v_ceil: f64,
    blockers: &[Vec<(f64, f64)>],
    checkpoints: &[(f64, f64)],
    startup_dist_ratio: f64,
) -> Vec<TrackPoint> {
    let n = times_ms.len();
    if path.len() < 2 || n < 2 {
        return Vec::new();
    }
    let mut arc = Vec::with_capacity(path.len());
    let mut acc = 0.0f64;
    arc.push(0.0);
    for w in path.windows(2) {
        acc += geo::distance(w[0], w[1]);
        arc.push(acc);
    }
    let total_len = acc;
    if total_len <= 0.0 {
        return Vec::new();
    }
    let total_sec = ((times_ms[n - 1] - times_ms[0]) as f64 / 1000.0).max(1.0);
    let dts: Vec<f64> = times_ms
        .windows(2)
        .map(|w| ((w[1] - w[0]) as f64 / 1000.0).max(0.001))
        .collect();
    let v0 = total_len / total_sec;
    // 逐点速度上下限。
    //
    // `v_floor` 来自服务端规则里的配速下限，它约束的是**整条记录的平均配速**；
    // 拿它当逐点下限会把瞬时速度压在一个很窄的带子里——实测真机 `ΔtotalDis`
    // 标准差 9.44 米、最大 31.07 米，而我们按 `v_floor` 硬卡只有 1.76 米的标准差。
    // 所以逐点下限放宽到规则下限的 `SPEED_FLOOR_RATIO`（真机最慢的点
    // 确实跑到过 0.06 m/s），平均配速仍由末尾那道「累计弧长归一」保证，
    // `preflight` 的 `PACE_OUT` 看的也是平均值。
    let floor = (v_floor * SPEED_FLOOR_RATIO).max(MIN_POINT_SPEED_MPS);
    // 上限同时受「规则上限」和真机实测上限约束：真机最快的采样点 6.21 m/s
    // （31.07m / 5s），按 8 m/s 放开能跑出 40m 的相邻间隔，
    // `detect` 会当场报「不像走出来的」。
    let ceil = v_ceil
        .min(crate::api::submit::MAX_POINT_SPEED_MPS)
        .max(floor + 0.1);

    // 弧长初值等分，再迭代两轮让「按位置取点 → 速度剖面 → 按速度积分」自洽
    // 第五代（真机模板回放）：回放是**纯函数**——只依赖 `(seed, t)`，
    // 不依赖点位位置，两轮迭代取到同一条曲线，不存在「弯道限速依赖
    // 取点位置」的耦合，迭代只为几何修点服务。
    // `floor`/`ceil` 是服务端策略口径；模板形状来自被服务端接受过的
    // 真机记录（其停步/慢走段本来就低于策略下限），不再拿策略区间硬卡
    // 逐点速度——`preflight` 的 `PACE_OUT` 看的是**平均**配速，仍由
    // 末尾的「累计弧长归一」保证贴着目标。
    let replay_ctx = replay::ReplayCtx {
        total_sec,
        v0,
        seed,
    };
    let mut s: Vec<f64> = (0..n)
        .map(|i| total_len * i as f64 / (n - 1) as f64)
        .collect();
    // 起步窗口（固定 40 秒）按**里程预算**分配弧长。
    //
    // 这一步必须在采样**之前**做（见 [`apply_startup_budget`] 的注释）：
    // 采样之后再压，窗口里的打卡点会被一起压扁，首过序就乱了。
    let startup_k = startup_point_count(times_ms, times_ms[0], total_sec as i64);
    for _ in 0..2 {
        let pts: Vec<(f64, f64)> = s.iter().map(|&x| point_at_arc(path, &arc, x)).collect();
        let speeds = if replay::replay_enabled() {
            dts.iter()
                .scan(0.0f64, |t, &dt| {
                    let mid = *t + dt * 0.5;
                    *t += dt;
                    Some(replay::speed_at(&replay_ctx, mid))
                })
                .collect()
        } else {
            kinematics::pace_profile(&pts, v0, &dts, total_len, seed, kin, floor, ceil, 1.0)
        };
        let mut cum = 0.0f64;
        let mut ns = Vec::with_capacity(n);
        ns.push(0.0);
        for (i, &dt) in dts.iter().enumerate() {
            cum += speeds.get(i).copied().unwrap_or(v0) * dt;
            ns.push(cum);
        }
        let scale = if cum > 1e-9 { total_len / cum } else { 1.0 };
        let mut prev = 0.0f64;
        for x in &mut ns {
            *x = (*x * scale).clamp(prev, total_len);
            prev = *x;
        }
        if let Some(last) = ns.last_mut() {
            *last = total_len;
        }
        s = ns;
        // 每一轮积分之后都把起步窗口按里程预算重新分配：归一化（`scale`）
        // 是全局的，会把窗口里省下的里程按比例摊回窗口外 ⇒ 不重新分配的话，
        // 窗口弧长会随迭代一路涨回全程比例。
        apply_startup_budget(
            &mut s,
            startup_k,
            total_len * startup_dist_ratio,
            total_len,
            startup_hold_m(seed),
        );
    }

    // 单步位移封顶：收敛迭代按比例拉伸网格，顶在规则上限的那批点会被再
    // 放大百分之几到十几——真机里瞬时速度确实能越过规则带（31m/5s 的
    // 实测点存在），但那是有惯性的孤立尖峰，不是一整段贴着「规则上限 ×
    // 拉伸系数」的整排平顶（issue #6 手绘场景实测最快 2'39"，而规则带是
    // 3'30"~10'00"，快出 36%，App 配速图上肉眼可见的假）。这里把每个
    // 间隔的弧长压到「规则上限 × 间隔 × 1.15」以内（15% 余量给真机式的
    // 有机越界），削下来的量顺延到后面有余量的间隔，总里程一点不变。
    // v_ceil 宽松（测试夹具 8.0 m/s）时这个上限远大于实际步长，是无操作。
    {
        let caps: Vec<f64> = dts.iter().map(|&dt| ceil * dt * 1.15).collect();
        cap_advances(&mut s, &caps, total_len);
    }

    // 打卡点在路径上的**首次**经过弧长：先算出来。
    //
    // 两处要用：① 钉扎（把最近的采样点拉到点位上）；② GPS 掉点的净空判断
    // （钉在打卡点上的采样点不能被拉回，见 [`apply_gps_dropouts`]）。
    let cp_targets: Vec<f64> = if checkpoints.is_empty() {
        Vec::new()
    } else {
        checkpoints
            .iter()
            // **首次**经过的那一段，不是全局最近的那一段：多圈轨迹上同一个
            // 打卡点每圈都经过，全局最近落在哪一圈由 GPS 噪声决定（详见
            // `first_arc_on`）。对齐错了圈，服务端看到的首次经过次序就乱。
            //
            // 取「最近点」而不是「进入半径点」：钉扎要的是把采样点放到点位上，
            // 钉在进入点会让它离点位差出大半个半径，命中圈里没有点。
            .filter_map(|&cp| first_pass_arc_on(path, &arc, cp, CHECKPOINT_SNAP_MAX_M))
            .map(|t| t.0)
            .collect()
    };
    // GPS 掉点：让少数采样点的位移恰好为 0（真机 113 段里 12 段）。
    //
    // ⚠️ 必须在**钉扎之前**：钉扎把点拉到打卡点上，掉点把后一个点往回拉，
    // 两者撞在一起就会把「首次经过」的命中点拽偏 ⇒ 首过序可能乱。
    apply_gps_dropouts(
        &mut s,
        path,
        &arc,
        blockers,
        seed,
        startup_k,
        checkpoints,
        // 补段上限：真机 `ΔtotalDis` 的 p99 是 30.6m，体检按 p99 卡 ⇒ 取 30m。
        30.0,
    );

    // 把最近的采样弧长**对齐到打卡点**（在弧长空间做，不是事后挪点）。
    //
    // 5 秒网格在真机速度下相邻两点 5~31m，打卡点落在两点之间时最近采样点
    // 可以差 20m 以上（实测 24.8m）。靠 `snap_checkpoints` 事后瞬移补救会
    // 把轨迹扯出 40m 的相邻间距（`GEO_JUMP` 风险），所以这里直接让网格
    // 对齐：采样点落在点位弧长上，两侧间距只被拉伸 ≤ 半个步长。
    // 被钉到打卡点上的采样下标：后面的拐角 override 不许再挪它们。
    let mut pinned: Vec<usize> = Vec::new();
    if !cp_targets.is_empty() && n >= 3 {
        for target in cp_targets {
            // 按「离目标弧长多远」排候选，逐个试：最近的那个可能**挪不动**
            // （两侧邻居太近，`lo >= hi`），这时换下一个候选，而不是直接放弃
            // ——放弃就等于这个打卡点没被命中，服务端的「首次经过」会落到
            // 后面几圈，次序就乱了。
            let mut cands: Vec<(f64, usize)> = s
                .iter()
                .enumerate()
                .filter(|(i, _)| *i > 0 && *i + 1 < n)
                .map(|(i, x)| ((*x - target).abs(), i))
                .collect();
            cands.sort_by(|a, b| a.0.total_cmp(&b.0));
            for (_, idx) in cands.iter().take(6) {
                let lo = s[idx - 1] + MIN_SAMPLE_GAP_M;
                let hi = s[idx + 1] - MIN_SAMPLE_GAP_M;
                if lo < hi {
                    s[*idx] = target.clamp(lo, hi);
                    if !pinned.contains(idx) {
                        pinned.push(*idx);
                    }
                    break;
                }
            }
        }
    }

    let mut out: Vec<TrackPoint> = Vec::with_capacity(n);
    // 拐角 / 穿墙的处理方式是**把下一个采样点挪到那个顶点上**，
    // 不再往网格里插点。插点会把 5 秒间隔切成 1~2 秒，而真机的
    // `ΔtotalTime` 里根本没有 1 秒和 2 秒（`preflight` 的 `SAMPLE_RATE_SHORT`
    // 现在会直接拦）。挪点不改时间戳，节奏零代价，几何照样绕开拐角——
    // 和 `snap_checkpoints` 是同一个手法。
    // 补位结果 = (位置, 该位置的弧长)。
    let mut override_pos: Option<((f64, f64), f64)> = None;
    // 上一条**实际发出去**的弦的起点弧长。
    //
    // ⚠️ 拐角补位会把点**往回挪**（挪到弦区间里的折线顶点），所以下一条弦
    // 必须从「实际发出去的那个位置」算，不能还用 `s[i]`。
    //
    // 实测（这条判据自己会错的又一次）：补位前检测的是 `s[i] → s[i+1]`，
    // 补位后真正的弦变成了「顶点 → s[i+2]」，**更长**、起点更靠前 ⇒
    // 可能压到楼，而检测器从没见过它 ⇒ 采样反而**新增**穿墙。
    // 夹具（33m 楼 + `avoid_blockers` 绕行折线，15 点采样）实测：
    // 补位把点 7 挪到弧长 102.1（原 114.4），于是真正的弦
    // 「(-18.0, 0.0) → (-16.3, 18.6)」蹭进楼角 9cm，而检测器量的是
    // 「弧长 114.4 → …」那段短的 ⇒ 判成「没穿墙」⇒ 漏放。
    let mut cur_arc;
    for i in 0..n {
        let (q, q_arc) = match override_pos.take() {
            Some((pos, a)) => (pos, a),
            None => (point_at_arc(path, &arc, s[i]), s[i]),
        };
        cur_arc = q_arc;
        out.push(TrackPoint {
            lat: q.0,
            lon: q.1,
            time_ms: times_ms[i],
        });
        if i + 1 == n {
            break;
        }
        // 起步窗口里的弦不动（那段几何随后会被压到几米以内）
        if times_ms[i] < times_ms[0] + startup_sec(total_sec as i64) * 1000 {
            continue;
        }
        let (pa, pb) = (
            point_at_arc(path, &arc, cur_arc),
            point_at_arc(path, &arc, s[i + 1]),
        );
        // ① 穿墙优先：弦压到楼上就一定要绕开
        let is_wall = chord_hits_blocker(pa, pb, blockers);
        let picked = if is_wall {
            let hit = worst_corner(path, &arc, cur_arc, s[i + 1], 0.0);
            if hit.is_none() {
                // 区间里没有可用的折线顶点：整条折线就是这条直线，
                // 只能如实穿过去（与 `avoid_blockers` 的「避不开就保持原样」一致）
            }
            hit
        } else {
            // ② 折返级急转 + 偏离超容差
            worst_corner(path, &arc, cur_arc, s[i + 1], CORNER_MIN_TURN_DEG)
                .filter(|(_, dev)| *dev > CORNER_CHORD_TOL_M)
        };
        let Some((vc, _dev)) = picked else {
            continue;
        };
        // **不许挪走钉在打卡点上的采样点**：那会让打卡点的命中点凭空消失
        // ——服务端的「首次经过」于是落到后面几圈，「按顺序通过所有点位」
        // 判失败（实测 dist 2500 / seed 2：#4 的首过从 22 跳到 102）。
        if pinned.contains(&(i + 1)) {
            continue;
        }
        // **也不许把点挪进某个打卡点的命中半径内**（服务端按这个半径判
        // 「经过」）：路径在发夹处自折，拐角顶点有时离某个打卡点只有几米；
        // 把采样点挪到那个拐角，就等于替它「提前经过」了那个打卡点 ⇒
        // 首次经过次序乱（实测 dist 2900 / seed 2：#4 的首过从 104 提前到
        // 27，而 #2/#3 还在 63/70 ⇒ 顺序反了）。
        let vc_pt = point_at_arc(path, &arc, vc);
        if checkpoints
            .iter()
            .any(|cp| geo::distance(vc_pt, *cp) < crate::api::submit::FIXED_POINT_HIT_M)
        {
            continue;
        }
        override_pos = Some((vc_pt, vc));
    }
    out
}

/// 上报节奏的实测统计（`ΔtotalTime` / `ΔtotalDis`）。
///
/// 真实性的判据不是「平均值看着像」，而是**时间间隔的分布**：真机 113 个
/// 间隔里 109 个恰好 5 秒。这里是给自检与日志用的同一把尺子。
#[derive(Debug, Clone, Copy, Default)]
pub struct CadenceStats {
    /// 点数。
    pub points: usize,
    /// 平均时间间隔（秒）。
    pub mean_dt_sec: f64,
    /// 时间间隔中位数（秒）。
    pub median_dt_sec: f64,
    /// `Δt` 落在 5±0.5 秒的比例。
    pub dt_within_5s: f64,
    /// 平均距离间隔（米）。
    pub mean_dd_m: f64,
    /// 距离间隔标准差（米）。
    pub dd_stdev_m: f64,
}

/// 统计一条轨迹的上报节奏。
#[must_use]
pub fn cadence_stats(pts: &[TrackPoint]) -> CadenceStats {
    let n = pts.len();
    if n < 2 {
        return CadenceStats {
            points: n,
            ..Default::default()
        };
    }
    let dt: Vec<f64> = pts
        .windows(2)
        .map(|w| (w[1].time_ms - w[0].time_ms) as f64 / 1000.0)
        .collect();
    let dd: Vec<f64> = pts
        .windows(2)
        .map(|w| geo::distance((w[0].lat, w[0].lon), (w[1].lat, w[1].lon)))
        .collect();
    let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len().max(1) as f64;
    let mut sorted_dt = dt.clone();
    sorted_dt.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let median = sorted_dt[sorted_dt.len() / 2];
    let ddm = mean(&dd);
    let var = dd.iter().map(|x| (x - ddm).powi(2)).sum::<f64>() / dd.len().max(1) as f64;
    CadenceStats {
        points: n,
        mean_dt_sec: mean(&dt),
        median_dt_sec: median,
        dt_within_5s: dt.iter().filter(|x| (4.5..=5.5).contains(*x)).count() as f64
            / dt.len() as f64,
        mean_dd_m: ddm,
        dd_stdev_m: var.sqrt(),
    }
}

/// 把采样点**沿着折线**对齐到打卡点（改坐标，不改时间戳）。
///
/// 与 [`snap_checkpoints`] 的区别：这里移动的是「离点位最近的那个采样点，
/// 沿轨迹挪到点位在轨迹上的投影」，位移上限是半个采样间隔；吸附则是直接把
/// 点拽到点位坐标，两者配合用：
///
/// 1. [`sample_by_time`] 采完 → 本函数对齐（此时网格刚生成，偏差 ≤ 半个步长）；
/// 2. [`compress_startup`] 压平起步段（会整体挪动网格，所以必须**再对齐一次**）；
/// 3. [`snap_checkpoints`] 收最后的厘米级残距。
///
/// 没有第 1、2 步时，5 秒网格的最近采样点可以离点位 20m 以上（实测 24.8m），
/// 全靠吸附去拽就会扯出 40m 的相邻间距（`GEO_JUMP` /「不像走出来的」）。
///
/// 返回对齐了几个点位。
pub fn align_samples_to_checkpoints(pts: &mut [TrackPoint], cps: &[(f64, f64)]) -> usize {
    let n = pts.len();
    if n < 3 || cps.is_empty() {
        return 0;
    }
    let xy: Vec<(f64, f64)> = pts.iter().map(|p| (p.lat, p.lon)).collect();
    let mut arc = Vec::with_capacity(n);
    let mut acc = 0.0f64;
    arc.push(0.0);
    for i in 1..n {
        acc += geo::distance(xy[i - 1], xy[i]);
        arc.push(acc);
    }
    if acc <= 0.0 {
        return 0;
    }
    let mut done = 0usize;
    let mut taken: Vec<usize> = Vec::with_capacity(cps.len());
    for &cp in cps {
        // **首次**经过的那一段（不是全局最近）：多圈轨迹上全局最近落在哪一圈
        // 由 GPS 噪声决定，落到后面几圈就等于把「首次经过」推后 ⇒ 顺序乱。
        //
        // 半径取**服务端的命中半径**（`FIXED_POINT_HIT_M` = 10m）：服务端判
        // 「经过」就是这个半径，压缩出来的起步小碎段有时会从 15~20m 外擦过
        // 打卡点，那种「擦过」不算经过，用它当锚点会把锚点钉到碎段上。
        let Some((arc_cp, _dist_cp)) =
            first_arc_on(&xy, &arc, cp, crate::api::submit::FIXED_POINT_HIT_M)
        else {
            // 轨迹压根没经过它：不动，让 preflight 如实报 CP_MISS
            continue;
        };
        // 按「离目标弧长多远」排候选，逐个试：最近的那个可能挪不动（两侧邻居
        // 太近 ⇒ `lo >= hi`），换下一个候选而不是放弃——放弃就等于这个打卡点
        // 没被命中，首次经过会落到后面几圈。
        let mut cands: Vec<(f64, usize)> = arc
            .iter()
            .enumerate()
            .filter(|(i, _)| !taken.contains(i) && *i > 0 && *i + 1 < n)
            .map(|(i, a)| ((*a - arc_cp).abs(), i))
            .collect();
        cands.sort_by(|a, b| a.0.total_cmp(&b.0));
        // 位移边界由下面那对 clamp 兜住（只在 idx-1 和 idx+1 之间挪），
        // 所以不再额外用「半个步长」提前放弃——那会让 12m 的偏差漏给吸附去
        // 硬拽，反而扯出更大的相邻间距。
        for (_, idx) in cands.iter().take(6) {
            let lo = arc[idx - 1] + MIN_SAMPLE_GAP_M;
            let hi = arc[idx + 1] - MIN_SAMPLE_GAP_M;
            // 起步段被压平后相邻点可能只差几厘米，这时候 lo > hi，`clamp` 会 panic；
            // 那种位置的网格本来就在几米内穿过所有点位，不需要对齐。
            if lo >= hi {
                continue;
            }
            let target = point_at_arc(&xy, &arc, arc_cp.clamp(lo, hi));
            pts[*idx].lat = target.0;
            pts[*idx].lon = target.1;
            taken.push(*idx);
            done += 1;
            break;
        }
    }
    done
}

/// 打卡点吸附的最大容忍距离（米）。
///
/// 超过这个距离就不再「吸」，如实留给 [`preflight`] 报 `CP_MISS`：那说明规划
/// 路径压根没经过点位，把轨迹硬拽过去等于伪造，服务端也不会认。
///
/// 这个数是「最近采样点可能有多远」的上界，不是随手定的尺子：5 秒网格在
/// 真机速度分布下相邻两点最多 31 m（`ΔtotalDis` 的 p100），打卡点落在两点
/// 正中时最近采样点就是 15.5 m——实测有一段跑到 16.6 m，卡在 15 m 上会
/// 报「吸附后残距 17.6 m」却怎么都吸不上。取 20 m 覆盖这个上界。
pub const CHECKPOINT_SNAP_MAX_M: f64 = 20.0;

/// 压缩之后要求达到的打卡点残距（米）。
///
/// `preflight` 的 `CP_MISS` 是 0.5 m 且 Fatal，这里留一个数量级的余量：
/// 采样点被**精确**放到打卡点上时残距是 0，报完 BD-09 → GCJ-02 → BD-09
/// 的往返（`gLat/gLng` 存 1e-7 度）之后最多也就一两厘米。要求 ≤0.05 m
/// 才叫「命中了」，不是「差一点」。
pub const CHECKPOINT_HIT_M: f64 = 0.05;

/// 一个打卡点的吸附结果。
#[derive(Debug, Clone, Copy)]
pub struct CheckpointSnap {
    /// 这个结果属于第几个打卡点（`cps` 的下标）。
    pub cp: usize,
    /// 吸附用的轨迹下标。
    pub index: usize,
    /// 吸附前残距（米）。
    pub before_m: f64,
    /// 吸附后该打卡点与**最终几何**的最近距离（米）。
    pub after_m: f64,
    /// 是否真的改动了坐标。
    pub shifted: bool,
}

/// 一批吸附的汇总。
#[derive(Debug, Clone, Default)]
pub struct SnapReport {
    /// 每个打卡点的吸附结果。
    pub items: Vec<CheckpointSnap>,
    /// 吸附后相邻采样点的最大间距（米）——用来确认没把轨迹扯出 `GEO_JUMP`。
    pub max_gap_m: f64,
    /// 单点最大位移（米）。
    pub max_shift_m: f64,
    /// 因为超出 [`CHECKPOINT_SNAP_MAX_M`] 而没有吸附的打卡点下标。
    pub skipped: Vec<usize>,
}

impl SnapReport {
    /// 实际改动过坐标的打卡点个数。
    #[must_use]
    pub fn moved(&self) -> usize {
        self.items.iter().filter(|s| s.shifted).count()
    }

    /// 吸附前最差残距（米）。
    pub fn worst_before(&self) -> f64 {
        self.items.iter().map(|s| s.before_m).fold(0.0, f64::max)
    }

    /// 吸附后最差残距（米）。
    pub fn worst_after(&self) -> f64 {
        self.items.iter().map(|s| s.after_m).fold(0.0, f64::max)
    }
}

/// 把打卡点重新吸附回轨迹上——**压缩之后**必须再跑一遍。
///
/// [`compress_startup`] 会把**所有**点（含窗口外的点）按目标弧长重新插值铺
/// 一遍，于是 `planner` / `resample_with_checkpoints` 那套「采样点精确落在
/// 打卡点上」的硬约束被当场打散：原来残距 0.000 m 的顶点被挪到别的弧长
/// 位置，最近采样点变成「新网格间距的一半」以内的随机值（实测 0.33~2.24 m），
/// 而 `preflight` 的 `CP_MISS` 阈值是 0.5 m 且 Fatal —— 有必到点的跑一单都
/// 发不出去。
///
/// 方向选择：**改轨迹、不改打卡点**。
///
/// 另一种写法是把轨迹点坐标写回打卡点（"以轨迹为准"），那是反过来让上报的
/// `fixed_point_json` 偏离服务端自己下发的点位——服务端拿它自己的坐标判
/// 「经过点位」，改我们这份只会把 `type=2` 标记与真实经过位置错开。而轨迹
/// 侧本来就有 GPS 抖动，采样点落在点位 ±3 m 内是自然区间，所以把哪个顶点
/// 挪过去代价最小。
///
/// 位移用 [`geo::nudge_to`] 摊到邻域（中心点精确命中，两侧按 1/(k+1) 衰减），
/// 不在折线上留单点尖刺；位移上限是「吸附前残距」本身（≤ 半个采样间隔），
/// 所以相邻间距最多涨 50%，碰不到 `GEO_JUMP_SOFT` 的 60 m。
///
/// 调用顺序有硬要求：必须在 `real_len` 重算**之前**，否则上报的 `totalDis`
/// 与最终几何不同源（`DIST_MISMATCH` 会当场拦下）。
pub fn snap_checkpoints(pts: &mut [TrackPoint], cps: &[(f64, f64)]) -> SnapReport {
    let mut rep = SnapReport::default();
    if pts.len() < 3 || cps.is_empty() {
        return rep;
    }
    let mut xy: Vec<(f64, f64)> = pts.iter().map(|p| (p.lat, p.lon)).collect();
    let mut used: Vec<usize> = Vec::with_capacity(cps.len());

    for (ci, &cp) in cps.iter().enumerate() {
        // **首次经过**的那一圈，不是全局最近：多圈轨迹上同一个点位每圈都经过，
        // 全局最近落在哪一圈由采样相位/噪声决定。落错圈（比如后段某圈恰好
        // 擦得更近）会把预测的首次命中点钉到后面几圈，按顺序经过就乱了。
        // 选点规则与 `align_samples_to_checkpoints` 一致：在首次进入容忍半径的
        // 那一趟里，挑弧长离最近投影点最近、且未被占用的采样点。
        let mut idx = usize::MAX;
        let mut before = f64::INFINITY;
        let mut first = None;
        if xy.len() >= 2 {
            let mut arc = Vec::with_capacity(xy.len());
            let mut acc = 0.0f64;
            arc.push(0.0);
            for i in 1..xy.len() {
                acc += geo::distance(xy[i - 1], xy[i]);
                arc.push(acc);
            }
            // 首次经过的判据用服务端命中半径（10m）：20m 外的「擦过」不算经过
            // （实测操场入场尾巴从 P4 旁 13.5m 掠过，按 20m 判会把 P4 钉到起点
            // 附近 ⇒ 首过序变成 P4→P1→P2→P3→P5）。只有整条轨迹在 10m 内都没
            // 经过时才退到 20m 兜底（采样弦切掉拐角但规划确实穿过了点位）。
            first = first_arc_on(&xy, &arc, cp, crate::api::submit::FIXED_POINT_HIT_M)
                .or_else(|| first_arc_on(&xy, &arc, cp, CHECKPOINT_SNAP_MAX_M));
            if let Some((a_cp, _)) = first {
                let mut gap = f64::INFINITY;
                for (i, a) in arc.iter().enumerate() {
                    if used.contains(&i) {
                        continue;
                    }
                    let g = (*a - a_cp).abs();
                    if g < gap {
                        gap = g;
                        idx = i;
                    }
                }
            }
        }
        if idx == usize::MAX {
            // 轨迹没在容忍半径内经过它：仍然记下全局最近点，留给 preflight
            // 如实报 `CP_MISS`（不硬贴）。
            for (i, p) in xy.iter().enumerate() {
                if used.contains(&i) {
                    continue;
                }
                let d = geo::distance(*p, cp);
                if d < before {
                    before = d;
                    idx = i;
                }
            }
        } else {
            before = geo::distance(xy[idx], cp);
        }
        if idx == usize::MAX {
            continue;
        }
        used.push(idx);
        let mut shifted = false;
        if first.is_some() && before > 1e-6 {
            if before <= CHECKPOINT_SNAP_MAX_M {
                geo::nudge_to(&mut xy, idx, cp, 2);
                shifted = true;
                rep.max_shift_m = rep.max_shift_m.max(before);
            } else {
                // 太远说明规划没经过它，不硬贴，留给 preflight 报 CP_MISS
                rep.skipped.push(ci);
            }
        } else if first.is_none() {
            rep.skipped.push(ci);
        }
        rep.items.push(CheckpointSnap {
            cp: ci,
            index: idx,
            before_m: before,
            after_m: 0.0,
            shifted,
        });
    }

    if rep.items.iter().all(|s| !s.shifted) {
        return rep;
    }

    for (i, (la, lo)) in xy.iter().enumerate() {
        pts[i].lat = *la;
        pts[i].lon = *lo;
    }
    // 最后一步：把命中的那几个点**精确钉住**。
    //
    // `nudge_to` 会把两侧邻居按 1/(k+1) 一起平移（避免瞬移出尖角），于是后一个
    // 打卡点的平滑又会把前一个已经命中的点拽走——实测这里能剩 3.36m 残距，
    // 表现为 `CP_MISS`「最近距离 3.5m，未命中」。钉一下就好，邻居的平滑保留。
    // Pin every *matched* checkpoint, not only the `shifted` ones: `nudge_to`
    // drags neighbours along, so a neighbour that was already dead-centre can be
    // pulled off by a later, coarser match (first-pass scan may stop ~7m short).
    // Re-pinning an exact hit is a no-op, so this costs nothing.
    for s in rep
        .items
        .iter()
        .filter(|s| s.before_m <= CHECKPOINT_SNAP_MAX_M)
    {
        if let Some(p) = pts.get_mut(s.index) {
            p.lat = cps[s.cp].0;
            p.lon = cps[s.cp].1;
        }
    }
    // 用**最终**几何重新量：after_m 必须是 preflight 会看到的那个数，
    // 不是「刚设完就宣布成功」的那个。
    for s in &mut rep.items {
        let cp = cps[s.cp];
        s.after_m = pts
            .iter()
            .map(|p| geo::distance((p.lat, p.lon), cp))
            .fold(f64::INFINITY, f64::min);
    }
    rep.max_gap_m = pts
        .windows(2)
        .map(|w| geo::distance((w[0].lat, w[0].lon), (w[1].lat, w[1].lon)))
        .fold(0.0, f64::max);
    rep
}

/// 在不移动打卡点和时间戳的前提下，均匀分配主体段的采样位置。
///
/// 速度剖面、掉点、拐角补位和打卡点吸附叠加后，主体段可能出现成片的
/// 快慢越界。每两个固定点之间沿已有折线按时间插值，不改变经过路线；
/// 若越界段没有减少或折线里程变化超过 5%，保持原轨迹。
///
/// 低于此速度视为站定（与预演 `v < 1.0` 跳过同口径），不参与配速判坏。
const STATIONARY_SPEED: f64 = 1.0;

/// 返回实际移动的采样点数。
#[must_use]
pub fn redistribute_body_samples(
    pts: &mut [TrackPoint],
    start_ms: i64,
    total_sec: i64,
    fixed: &[usize],
    target_m: f64,
    v_floor: f64,
    v_ceil: f64,
) -> usize {
    if pts.len() < 4 || v_floor <= 0.0 || v_ceil <= v_floor {
        return 0;
    }
    let times: Vec<i64> = pts.iter().map(|p| p.time_ms).collect();
    let startup = startup_point_count(&times, start_ms, total_sec);
    if startup >= pts.len() - 2 {
        return 0;
    }
    // 与预演同口径的「坏段」计数：站定段（v < 1 m/s）不算坏。
    //
    // 原地停着的两点速度必然接近 0，任何重分配都改不动它；把它算进
    // `before_bad` 会让「重排后一定更差」在带停顿的轨迹上恒成立，
    // 重分配等于空跑。停段只要求时间单调（dt > 0），速度不参与判定。
    let bad_count = |track: &[TrackPoint]| -> usize {
        track
            .windows(2)
            .skip(startup)
            .filter(|pair| {
                let dt = (pair[1].time_ms - pair[0].time_ms) as f64 / 1000.0;
                if dt <= 0.0 {
                    return true;
                }
                let speed =
                    geo::distance((pair[0].lat, pair[0].lon), (pair[1].lat, pair[1].lon)) / dt;
                speed >= STATIONARY_SPEED && (speed < v_floor || speed > v_ceil)
            })
            .count()
    };
    let before_bad = bad_count(pts);
    if before_bad == 0 {
        return 0;
    }

    let path: Vec<(f64, f64)> = pts.iter().map(|p| (p.lat, p.lon)).collect();
    let mut arc = Vec::with_capacity(path.len());
    arc.push(0.0);
    for pair in path.windows(2) {
        arc.push(arc.last().copied().unwrap_or(0.0) + geo::distance(pair[0], pair[1]));
    }
    let mut anchors = vec![startup, pts.len() - 1];
    anchors.extend(
        fixed
            .iter()
            .copied()
            .filter(|&i| i >= startup && i < pts.len()),
    );
    anchors.sort_unstable();
    anchors.dedup();

    let mut candidate = pts.to_vec();
    for pair in anchors.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let span_ms = times[b] - times[a];
        if span_ms <= 0 || b <= a + 1 {
            continue;
        }
        let span_m = arc[b] - arc[a];
        for i in a + 1..b {
            let progress = (times[i] - times[a]) as f64 / span_ms as f64;
            let (lat, lon) = point_at_arc(&path, &arc, arc[a] + span_m * progress);
            candidate[i].lat = lat;
            candidate[i].lon = lon;
        }
    }
    let before_len = arc[arc.len() - 1];
    if before_len <= 0.0 || target_m <= 0.0 {
        return 0;
    }
    // Full redistribution can cut corners in a sampled polyline. Try the strongest
    // blend that clears both pace checks without pushing total distance outside
    // the preview's 5% tolerance. Check the same body and bucket ratios as preflight.
    let mut selected = None;
    for alpha in [1.0, 0.875, 0.75, 0.625, 0.5, 0.375, 0.25] {
        let mut trial = pts.to_vec();
        for (point, smoothed) in trial.iter_mut().zip(&candidate) {
            point.lat += (smoothed.lat - point.lat) * alpha;
            point.lon += (smoothed.lon - point.lon) * alpha;
        }
        let trial_len: f64 = trial
            .windows(2)
            .map(|pair| geo::distance((pair[0].lat, pair[0].lon), (pair[1].lat, pair[1].lon)))
            .sum();
        if trial_len < target_m * 0.955
            || trial_len > target_m * 1.05
            || (trial_len - before_len).abs() / before_len > 0.05
            || bad_count(&trial) >= before_bad
        {
            continue;
        }
        let mut body = 0usize;
        let mut body_out = 0usize;
        for pair in trial.windows(2) {
            let dt = (pair[1].time_ms - pair[0].time_ms) as f64 / 1000.0;
            if dt <= 0.0 {
                continue;
            }
            let speed = geo::distance((pair[0].lat, pair[0].lon), (pair[1].lat, pair[1].lon)) / dt;
            if speed < 1.0 {
                continue;
            }
            body += 1;
            if speed < v_floor || speed > v_ceil {
                body_out += 1;
            }
        }
        if body >= 20 && (body_out as f64 / body as f64) > 0.15 {
            continue;
        }
        let coordinate_times: Vec<_> = trial.iter().map(|p| (p.lat, p.lon, p.time_ms)).collect();
        let buckets = speed_buckets(&coordinate_times, start_ms, total_sec);
        let active: Vec<_> = buckets.iter().filter(|b| b.distance > 0.0).collect();
        if active.len() >= 6 {
            let out = active
                .iter()
                .filter(|b| {
                    let dt = (b.end_time - b.begin_time) as f64 / 1000.0;
                    let speed = b.distance / dt;
                    speed < v_floor || speed > v_ceil
                })
                .count();
            if out as f64 / active.len() as f64 > 0.40 {
                continue;
            }
        }
        selected = Some(trial);
        break;
    }
    let Some(candidate) = selected else {
        return 0;
    };
    let mut moved = 0;
    for (dst, src) in pts.iter_mut().zip(candidate) {
        if geo::distance((dst.lat, dst.lon), (src.lat, src.lon)) > 0.01 {
            dst.lat = src.lat;
            dst.lon = src.lon;
            moved += 1;
        }
    }
    moved
}

/// 吸附之后把「被拉开的相邻间距」压回限值内。
///
/// `snap_checkpoints` 会把采样点挪到打卡点上、邻居按 1/(k+1) 一起平移。挪完
/// **没有复查间距**——原本已经贴着上限的间隔（`v_ceil × dt`，6.3 m/s × 5s =
/// 31.5m）再被两侧各拉开几米，就成了 38.7m / 7.74 m/s：
///
///   · 服务端 `detect` 有速度上限判据，超了判异常；
///   · App 详情页按点序连线，这一段在图上是一条斜穿场地的直线。
///
/// 修正时**不碰打卡点自己**（那是 `CP_MISS` 的唯一保障），只把另一端拉近。
/// 代价是那个邻居点偏离路径几米，比「速度超限 + 图上一条斜线」划算。
///
/// 返回被修正的段数。
pub fn clamp_sample_gaps(pts: &mut [TrackPoint], pinned: &[usize], max_gap_m: f64) -> usize {
    if pts.len() < 2 || max_gap_m <= 0.0 {
        return 0;
    }
    let is_pinned = |i: usize| pinned.contains(&i);
    let mut fixed = 0usize;
    // 要迭代：压一段会让邻居那段的间距变大（点被拽过来），一轮扫完还剩超限的。
    // 实测 38.69m 一轮只到 33.82m，三轮落到 31.5m。
    for _ in 0..6 {
        let mut round = 0usize;
        for i in 0..pts.len() - 1 {
            let a = (pts[i].lat, pts[i].lon);
            let b = (pts[i + 1].lat, pts[i + 1].lon);
            let gap = geo::distance(a, b);
            if gap <= max_gap_m || gap <= 1e-9 {
                continue;
            }
            // 两端怎么分配修正量：打卡点不动，另一端全担；都不是就各让一半。
            let (wa, wb) = match (is_pinned(i), is_pinned(i + 1)) {
                (true, true) => continue, // 两点都被钉住，动不了，交给服务端判
                (true, false) => (0.0, 1.0),
                (false, true) => (1.0, 0.0),
                (false, false) => (0.5, 0.5),
            };
            let pull = (gap - max_gap_m) / gap;
            let (dlat, dlon) = ((b.0 - a.0) * pull, (b.1 - a.1) * pull);
            pts[i].lat += dlat * wa;
            pts[i].lon += dlon * wa;
            pts[i + 1].lat -= dlat * wb;
            pts[i + 1].lon -= dlon * wb;
            round += 1;
        }
        fixed += round;
        if round == 0 {
            break;
        }
    }
    fixed
}

/// 点到线段的最短距离（米）。
fn point_to_segment_m(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    // 用米制近似投影：把经纬度按所在纬度的米/度换算成平面坐标再算。
    let lat0 = f64::midpoint(a.0, b.0);
    let mx = 111_320.0 * lat0.to_radians().cos();
    let my = 110_540.0;
    let to_xy = |q: (f64, f64)| ((q.1 - a.1) * mx, (q.0 - a.0) * my);
    let (px, py) = to_xy(p);
    let (bx, by) = to_xy(b);
    let (dx, dy) = (bx, by);
    let len2 = dx * dx + dy * dy;
    if len2 <= 1e-12 {
        return (px * px + py * py).sqrt();
    }
    let t = ((px * dx + py * dy) / len2).clamp(0.0, 1.0);
    let (cx, cy) = (t * dx, t * dy);
    ((px - cx).powi(2) + (py - cy).powi(2)).sqrt()
}

/// 把跨过拐角的上报点**挪到**拐角上（不插点、不改时间戳）。
///
/// ## 为什么不插点
///
/// 另一种做法是在相邻采样点之间插入拐角顶点，时间戳线性插值。那套做法在
/// 别处成立，在我们这里会被自己的检查拦下：5 秒网格中间插一个点就是 2.5 秒，
/// 而 `preflight` 的
/// `SAMPLE_RATE_SHORT` 是 Fatal ——「真机最短非零间隔是 3s」。
///
/// 所以这里只**移动**已经存在的那一个点：点数不变、`ΔtotalTime` 仍是 5 秒，
/// 代价是这一点到上一点的距离会变短（拐角半径），换来连线不再斜切过拐角。
/// 真机本身 `ΔtotalDis` 就在 0~31m 之间跳（标准差 9.44），这点变化落在
/// 它的正常范围里。
///
/// ## 只挪确实绕路的段
///
/// 只有「密折线在两点之间偏离直线超过 `dev_m`」时才动。我们的几何是 5m
/// 密采样、上报间隔 5 秒（约 15m），绝大多数相邻对本来就在直线上，硬挪只会
/// 制造不必要的抖动。
///
/// 返回移动的点数。
pub fn nudge_to_corners(
    pts: &mut [TrackPoint],
    dense: &[(f64, f64)],
    dev_m: f64,
    pinned: &[usize],
) -> usize {
    if pts.len() < 3 || dense.len() < 3 || dev_m <= 0.0 {
        return 0;
    }
    // 每个上报点在密折线上的最近下标：只在这些下标之间找拐角，避免把
    // 别的圈次的位置错配到这一段。
    let nearest = |p: (f64, f64)| -> usize {
        let mut best = (usize::MAX, f64::MAX);
        for (i, q) in dense.iter().enumerate() {
            let d = geo::distance(p, *q);
            if d < best.1 {
                best = (i, d);
            }
        }
        best.0
    };
    let mut idx: Vec<usize> = pts.iter().map(|q| nearest((q.lat, q.lon))).collect();
    // 最近下标必须单调（同一圈内），否则说明密折线在这里折返过——
    // 那样按区间找中间点会跨圈，直接放弃这一段。
    for i in 1..idx.len() {
        if idx[i] < idx[i - 1] {
            idx[i] = idx[i - 1];
        }
    }
    let mut moved = 0usize;
    for i in 0..pts.len() - 1 {
        let (a, b) = ((pts[i].lat, pts[i].lon), (pts[i + 1].lat, pts[i + 1].lon));
        // 位移恰好 0 的**掉点段**（GPS 冻结，见 [`apply_gps_dropouts`]）：
        // 不能拿它去找拐角 —— 退化线段的「偏离」其实是到那一点的距离，
        // 会把点拽到一个不相干的拐角上，掉点就没了。
        if geo::distance(a, b) <= 1e-9 {
            continue;
        }
        let (lo, hi) = (idx[i], idx[i + 1]);
        if hi <= lo + 1 {
            continue;
        }
        // 找这段密折线里离直线 a→b 最远的点
        let mut worst = (0usize, 0.0f64);
        for (j, q) in dense.iter().enumerate().take(hi).skip(lo + 1) {
            let d = point_to_segment_m(*q, a, b);
            if d > worst.1 {
                worst = (j, d);
            }
        }
        if worst.1 <= dev_m {
            continue;
        }
        // 把终点挪到拐角上。起点不动——起点是上一点，动它会让前一段也跟着变。
        // 末点不挪：它是收尾哨兵，位置有语义。
        if i + 1 == pts.len() - 1 {
            continue;
        }
        // **钉在打卡点上的点不许挪**：挪了打卡点的命中点就没了。
        if pinned.contains(&(i + 1)) {
            continue;
        }
        // **挪动距离必须设上限**。拐角半径通常十几米，挪得比这多说明最近
        // 的密折线下标配错了（比如跨了另一圈），那已经不是「补拐角」而是
        // 「换位置」。里程层面的兜底在 `flow` 里（挪完量总长，偏差 >1.5%
        // 就整段回退），这里只挡明显离谱的。
        //
        // 没有这个上限时实测把 2km/12min 的平均速度从 2.69 m/s 顶到
        // 3.67 m/s（里程虚增 36%），还制造出 43.9 m/s 的相邻跳变——
        // 那是比「斜切过楼角」严重得多的问题。
        //
        // ⚠️ **上限必须跟局部点间距挂钩**，不能是写死的绝对值。
        //
        // 起步窗口里上报点被刻意压到 1~3 米一个（见 `compress_startup`），
        // 而 `dense` 是 5 米一格的密折线 ⇒ 这一段的 a→b 弦只有 1.3 米，
        // `dense` 里的中间点离这条 1.3 米的短线却有十几米 ⇒ 「偏离 >
        // dev_m」必然成立 ⇒ 把点挪 5 米出去，而**相邻间距只有 1.3 米**
        // ⇒ 方向突变 ⇒ 上报层出现 170° 的尖刺（实测：12 个 seed 里有 5 个
        // 的 max 转角从 78° 跳到 170°，全部由这一步引入）。
        //
        // ⇒ 上限取「局部间距的 1.5 倍」与 20 米里的**小者**：
        // 正常段（间距 15 米）上限仍是 20 米（行为不变），密集段（间距
        // 1.3 米）上限只有 2 米 ⇒ 5 米的那种挪动直接被拒。
        let gap = geo::distance(a, b);
        let limit = (gap * 1.5).min(20.0);
        let shift = geo::distance((pts[i + 1].lat, pts[i + 1].lon), dense[worst.0]);
        if shift > limit || shift <= 1e-9 {
            continue;
        }
        pts[i + 1].lat = dense[worst.0].0;
        pts[i + 1].lon = dense[worst.0].1;
        moved += 1;
    }
    moved
}

/// 排队序号 `queueNum`：真机起步段恒 0，之后**固定步长的 floor 分区**从 1 到 24。
///
/// 真机（`raw_points` 114 点 / `speed_json` 55 桶，rrid 1200000001）不是按位置
/// 比例插值，而是把起步段之后的采样格切成 24 段等宽的**整数台阶**：
///
/// - 点：`n=114, su=19` → 起步段 19 个点全 0；`ceil((114-1-19)/24) = 4`，
///   **每 4 个点 +1**（`19→1、23→2、27→3、…、103→22`）；
/// - 桶：`n=55, su=8` → 前 8 个桶全 0；`ceil((55-1-8)/24) = 2`，
///   **每 2 个桶 +1**（`8→1、10→2、…、54→24`，55 个桶逐元素完全吻合）。
///
/// 早先是 `(1.0 + (pos-su)/span*23.0).round()` 的线性插值：真机 4 个点一档，
/// 插值出来是「4.09 个点一档」，于是 `22,26,30,…,107,111` 这 14 个下标全部
/// 偏移一档（`docs/audit/AUDIT-round.md` A5）。等宽台阶不会有这个累积漂移。
///
/// 尾部：真机的最后三档是 5 点 / 4 点 / 2 点（22 档占 5 个点、24 档只占 2 个），
/// 等宽网格给的是 4/4/3，逐点对拍时 `末尾 107、111` 两个下标各差一档——
/// 这是**等宽网格表达不了**的尾部余数分配，不是公式写错（数学上无解：
/// 前 21 档要求步长恰为 4，而 `107` 保持 22 档要求步长 > 4）。见
/// `queue_num_tests::point_queue_num_matches_real_device` 的逐项断言。
#[must_use]
pub fn queue_num(pos: usize, n: usize, startup: usize) -> i32 {
    if n == 0 || pos < startup || n <= startup + 1 {
        return 0;
    }
    // 起步段之后还有多少个采样格，24 档按 ceil 取整宽（余数归入最后一档）。
    let span = n - 1 - startup;
    let step = span.div_ceil(24).max(1);
    (1 + (pos - startup) / step).min(24) as i32
}

#[cfg(test)]
mod tests {
    include!("track_tests_1.rs");
    include!("track_tests_2.rs");
    include!("track_tests_3.rs");
}

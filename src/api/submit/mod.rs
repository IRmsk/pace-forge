#![allow(
    clippy::assert_is_empty,
    reason = "断言统一写成 assert_eq! 形态，与相邻的长度断言保持一致"
)]
#![allow(
    clippy::bool_to_int_with_if,
    reason = "这里要的是字节值 0/1，from(bool) 的可读性反而差"
)]
#![allow(
    clippy::case_sensitive_file_extension_comparisons,
    reason = "只认小写扩展名是故意的：大写不是本工具导出的格式"
)]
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
    clippy::cloned_instead_of_copied,
    reason = "元素类型不是 Copy（含 String / Map），copied 编译不过"
)]
#![allow(
    clippy::doc_markdown,
    reason = "文档里这些是专有名词和路径，加反引号会把正文切碎"
)]
#![allow(
    clippy::implicit_hasher,
    reason = "签名要对调用方稳定，不引入自定义 hasher 泛型"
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
    clippy::map_unwrap_or,
    reason = "unwrap_or 与 map_or 的求值时机在这里有语义差别"
)]
#![allow(
    clippy::match_same_arms,
    reason = "合并不相关的分支会让「每个变体各自处理」读不出来"
)]
#![allow(
    clippy::missing_errors_doc,
    reason = "这个入口的错误类别已在返回值与调用方注释里说明"
)]
#![allow(
    clippy::redundant_closure_for_method_calls,
    reason = "闭包写法与相邻的 map 链一致，换成方法引用会让类型推断更绕"
)]
#![allow(
    clippy::similar_names,
    reason = "几何公式里 lat/lng/x/y 是通用记号，改名反而看不清式子"
)]
#![allow(
    clippy::too_many_lines,
    reason = "这些是平铺的数据表、注册表或测试夹具，按行数切开反而看不出全貌"
)]
#![allow(
    clippy::used_underscore_binding,
    reason = "下划线前缀是这个字段的既有命名（来自真机报文），改名会丢掉原意"
)]

//! 提交报文构建。
//!
//! 两条约束最容易踩：
//! 1. **签名参与字段 ≠ 报文字段**。签名字段 31 个，报文字段 45 个，
//!    差集是 `allLocJson` / `fivePointJson` / `signature` 等大字段（不进签名，
//!    否则报文太大且服务端也是这么算的）。
//! 2. **`speed` 是配速（分/公里）× 1000**，不是速度 m/s × 1000。
//!    判据是规则字段 `speedTop/speedBottom` 的单位为分/公里。
//!
//! 报文里 `allLocJson` / `fivePointJson` / `speedPerTenSec` 等是**字符串化的 JSON**
//! （双重序列化），不是嵌套对象。服务端按字符串取出来再解析一层。

use serde_json::{Value, json};

use super::client::Client;
use crate::api::obs::{civil_from_days, tz_offset_sec};
use crate::error::{Error, ErrorKind};

// 定义搬进了 `pace_forge_protocol::wire`（#38 第二层）：报文结构要用同一套
// 类型，放在 crate 外才能让「结构定义 = 报文契约」这一条成立。这里只重导出，
// 上层仍写 `submit::MetersPerSec`。
pub use crate::protocol::wire::{
    MetersPerSec, PaceMinPerKm, PointWire, R2, R4, SpeedFields, SubmitBodyWire,
};

mod audit;
mod fixed;
mod marks;
mod points;
mod speed;

pub use self::audit::{VerifyView, audit_derived, verify_view};
use self::fixed::fixed_strict;
pub use self::fixed::{
    FIXED_POINT_HIT_M, FIXED_POINT_ID_BASE, FixedPoint, FixedPointItem, FixedPointMode,
    fixed_marks, fixed_point_items, fixed_point_mode, force_normal_point, payload_run_area_id,
};
pub use self::marks::{
    MarkMatch, MissReason, checkpoint_track_indexes, checkpoint_track_indexes_reserved,
    match_checkpoints,
};
use self::points::point_type_scheme;
pub use self::points::{
    PointCursor, PointRunCtx, PointTypeScheme, build_laps_from_points, build_segments_from_points,
    lap_pace_unit, point_json_full,
};
pub use self::speed::{
    MAX_POINT_SPEED_MPS, MIN_REPORTED_SPEED_MPS, MIN_SEGMENT_SEC, avg_power_for, calorie_for,
    met_for_pace, smooth_point_speed, speed_field, total_ascent_from_points,
};

/// 两点间方位角（度，0=正北，顺时针）。
///
/// `bdD` 恒为 0 等于「这个点一直朝正北移动」，一条折线轨迹全程朝北是没法
/// 解释的。真机的 `bdD` 在整条轨迹里连续变化 0~360，跟着路径拐。
fn bearing_deg(from: (f64, f64), to: (f64, f64)) -> f64 {
    let (lat1, lat2) = (from.0.to_radians(), to.0.to_radians());
    let dlon = (to.1 - from.1).to_radians();
    let y = dlon.sin() * lat2.cos();
    let x = lat1.cos() * lat2.sin() - lat1.sin() * lat2.cos() * dlon.cos();
    ((y.atan2(x).to_degrees()) + 360.0) % 360.0
}

/// 定位时刻格式化成真机 `gainTime` 的 `YYYY-MM-DD HH:MM:SS`（本地时区）。
///
/// 日历换算复用 [`civil_from_days`]，时区复用 [`tz_offset_sec`]，两处都不再
/// 各自实现一份——时区规则要改的时候只改一个地方。
pub(crate) fn fmt_run_time(ms: i64) -> String {
    let secs = ms / 1000 + tz_offset_sec();
    let days = secs.div_euclid(86_400);
    let tod = secs.rem_euclid(86_400);
    let (h, mi, s) = (tod / 3600, (tod % 3600) / 60, tod % 60);
    let (y, m, d, _) = civil_from_days(days, h);
    format!("{y:04}-{m:02}-{d:02} {h:02}:{mi:02}:{s:02}")
}

use crate::crypto::sign::{SignFields, sport_signature};
use crate::track::TrackPoint;

/// 默认体重（kg）。
///
/// 官方卡路里不是「每公里固定千卡」，而是 MET × 体重 × 时长：
/// 配速越慢，单位时间消耗越低，但单位距离消耗反而更高。用固定 62 kcal/km
/// 会让「慢跑 3 公里」和「快跑 3 公里」报出同一个卡路里，与同时上报的
/// 配速、步频自相矛盾（官方用的是按配速分档的公式，这里对齐）。
pub const DEFAULT_WEIGHT_KG: f64 = 68.0;
/// 最长允许跑步时长（秒）。
pub const MAX_RUN_TIME: i64 = 7200;
/// 最少步数。
pub const MIN_STEPS: i32 = 2000;

/// 构建参数。
#[derive(Debug, Clone)]
pub struct SubmitParams {
    /// 用户 id。
    pub uid: String,
    /// 会话标识。
    pub unid: String,
    /// 这次提交的本地唯一 id。
    pub uuid: String,
    /// 运动类型码（服务端的 `sportType`）。
    pub sport_type: i32,
    /// 目标里程（米）。
    pub total_distance_m: i64,
    /// 目标时长（秒）。
    pub total_time_sec: i64,
    /// 总步数。
    pub total_steps: i32,
    /// 起跑时间（毫秒）。
    pub start_time_ms: i64,
    /// 结束时间（毫秒）。
    pub stop_time_ms: i64,
    /// 学期目标距离（米），决定 `complete`。
    pub sel_distance_m: i64,
    /// 学期目标时长（秒）。
    pub sel_run_time_sec: i64,
    /// 规则串，服务端原样回显。
    pub policy: String,
    /// 围栏 id（`runAreaId`）。
    pub run_area_id: i64,
    /// 围栏 JSON 串，服务端原样存。
    pub geo_fences_json: String,
    /// 累计爬升（米）。
    pub total_ascent: i32,
    /// 海拔区间 `(最低, 最高)`，米。`None` 用默认 150±8m（142~158，取自真机
    /// `bdA` 实测 142.4~158.5）。
    ///
    /// 不同校区海拔差得远（沿海 5m、高原 2000m 以上），写死一个基准值
    /// 等于把「在哪跑」这件事暴露出来。给定区间后基准取中点、幅值按
    /// 半宽分配，生成的序列保证落在区间内。
    pub alt_range: Option<(f64, f64)>,
}

/// 构建结果。
#[derive(Debug, Clone)]
pub struct Submission {
    /// `save/record` 的 body。
    pub save_record: Value,
    /// OBS 直传的对象 key。
    pub object_key: String,
    /// 供排查用的签名原文。
    pub canonical: String,
    /// 点位数组（`allLocJson` 那份，28 字段/点）。报文里 `allLocJson` 现在发
    /// 空串（真机样本如此，轨迹只走 OBS），所以派生字段自检从这里取点。
    ///
    /// **与自检、OBS 明细是同一份实例**：由 [`build_points`] 造一次，
    /// [`build_from_points`] 原样收下，`flow` 直接交给明细上传。
    pub points: Vec<Value>,
}

/// 构建完整提交报文。
///
/// # Errors
///
/// 失败时返回 [`Error`]：`ErrorKind` 区分登录态、限频、网络、厂商拒绝、围栏几何
/// 与本机 IO，调用方按类别决定提示与是否重试。
pub fn build(
    params: &SubmitParams,
    points: &[TrackPoint],
    fixed: &[FixedPoint],
    sim: &crate::track::SimResult,
) -> Result<Submission, Error> {
    let loc_items = build_points(points, fixed, params.start_time_ms, params.alt_range)?;
    build_from_points(params, points, fixed, sim, loc_items)
}

/// **唯一点位构造点**：自检、提交报文、OBS 明细三处从这里取同一份数组。
///
/// 在此之前同一条轨迹被造过两次点位，两次入参不同：
///
/// | | 自检那份（`build`） | 上传那份（`flow::detail_payload_rrid`） |
/// |---|---|---|
/// | seed | `start_ms ^ φ` | `start_ms` |
/// | 平滑 | `smooth_point_speed` | 不做 |
/// | 打卡点 | `fixed` | 传 `&[]` |
///
/// 于是 `id` / `count` / `radius` / `type` / `bdA` 逐点不同，`isFixed` 与
/// `type=2` 的打卡标记只有上传那份才有——自检一路绿灯，守的却是另一份没人
/// 会看到的报文（AUDIT-round A4，`docs/fix/FIX-A4-SINGLE-POINT-SOURCE.md`）。
///
/// 现在点位只有这一个构造函数：`build()` 用它，OBS 明细直接接收它的产物，
/// 谁都不许自己再拼一遍。入参就是点位的全部输入：
///
/// - `track`：几何 + 时间戳（坐标、`totalDis`/`totalTime`、速度三兄弟、`bdA` 相位）；
/// - `fixed`：必到点。决定 `type` 口径（计分跑恢复 `type=2` 打卡标记）与
///   标记落点；传空 = 无必到点的跑法，走新口径；
/// - `start_ms`：seed（`id`/`count`/`radius`/`type`/`bdA` 的相位）、`flag`、
///   `stepDistance`、起步窗口；
/// - `alt_range`：`bdA` 区间。
///
/// # Errors
///
/// 失败时返回 [`Error`]：`ErrorKind` 区分登录态、限频、网络、厂商拒绝、围栏几何
/// 与本机 IO，调用方按类别决定提示与是否重试。
pub fn build_points(
    track: &[TrackPoint],
    fixed: &[FixedPoint],
    start_ms: i64,
    alt_range: Option<(f64, f64)>,
) -> Result<Vec<Value>, Error> {
    if track.is_empty() {
        return Err(ErrorKind::client("轨迹为空，无法组装点位".into()));
    }
    // 逐点生成，累计量必须顺序推进。游标状态收成一个 `PointCursor`（#38）：
    // 首点坐标进 prev，last_time 取首点时间戳，bdS 的上一拍速度从 0 起。
    let mut cursor = PointCursor {
        prev: (track[0].lat, track[0].lon),
        last_time: track[0].time_ms,
        ..Default::default()
    };
    let seed = start_ms as u64 ^ 0x9E37_79B9_7F4A_7C15;
    // 起步窗口的点数：按时间戳数一遍（含末点时间戳），点字段、`queueNum`、
    // `segment_json` 首段、几何压缩共用这一个窗口，不再各自按比例估算。
    let startup = {
        let times: Vec<i64> = track.iter().map(|p| p.time_ms).collect();
        let total_sec = times
            .iter()
            .map(|&t| (t - start_ms) / 1000)
            .max()
            .unwrap_or(0);
        crate::track::startup_point_count(&times, start_ms, total_sec)
    };
    // `type` 口径按跑法分流（见 `PointTypeScheme`）：带必到点 = 计分跑，
    // 恢复 `type=2` 打卡标记——撤掉它，服务端会把整条记录判成自由跑
    // 不计成绩（issue #8）。
    let scheme = point_type_scheme(!fixed.is_empty());
    // 这些下标会被 `type` 赋成 7/6/5/-1（起点、终点、第二个点、起步灰点），
    // 全部排在 `type=2` 之前。打卡点若落在这里就标不出标记，App 少画一个点。
    let reserved: std::collections::HashSet<usize> = std::iter::once(0)
        .chain(std::iter::once(1))
        .chain(std::iter::once(track.len().saturating_sub(1)))
        .chain(0..startup.min(track.len()))
        .collect();
    // **不要**把起步窗口的采样点让给必到点。
    //
    // 试过一版（dd15c1c）：把「必到点 10m 内最近的采样点」从保留集里放开，
    // 想让落在这个窗口里的必到点也能标上 type=2。结果是 App 从 5 绿变 4 绿 1 橙
    // ——起点附近轨迹还没真正经过那个点，硬标一个 type=2 在那里，服务端/App
    // 反而不认。回退后恢复正常（20:02 那条 5 绿就是回退前的行为）。
    //
    // 真正该做的是「生成时让轨迹经过」，不是「在这里挪标记」。
    // 每个必到点的匹配结果（避开上面的保留下标）。用带结果的结构而不是
    // 光秃秃的下标数组：没命中的点也占一位，下面配 fixed[i] 才不会错位。
    let cp_marks = match_checkpoints(
        track,
        &fixed.iter().map(|f| (f.lat, f.lon)).collect::<Vec<_>>(),
        &reserved,
        fixed_strict(),
    );
    let cp_idxs: Vec<usize> = cp_marks.iter().filter_map(MarkMatch::index).collect();
    // 命中下标必须两两不同：`type=2` 只标一个采样点，两个点位落到同一个
    // 下标就会被 `contains` 合并成一次标记，App 详情页于是少画一个点。
    if scheme == PointTypeScheme::WithCheckpointMarks {
        let mut seen = std::collections::HashSet::new();
        let dup: Vec<usize> = cp_idxs
            .iter()
            .copied()
            .filter(|i| !seen.insert(*i))
            .collect();
        if !dup.is_empty() {
            eprintln!(
                "! [points] {} 个必到点只命中 {} 个不同采样点，重复下标 {dup:?}（App 会少画点）",
                fixed.len(),
                cp_idxs.len() - dup.len()
            );
        }
    }
    // 第二轮放开半径命中的点位：偏出 10m 命中圈多远必须可见——「宁可标记
    // 偏几米也不能少画一个点」是兜底，不是免费午餐；偏到几十米通常说明
    // 点位压根不在轨迹上（画错围栏 / 人在围栏外），人工看一眼能省一次
    // 白跑。目前只告警不改标记：官方客户端在「10m 内全被起点/灰点占用」
    // 时怎么放标记没有样本依据，乱挪比偏着更危险。
    if scheme == PointTypeScheme::WithCheckpointMarks {
        for (i, m) in cp_marks.iter().enumerate() {
            match m {
                MarkMatch::Relaxed { dist_m, .. } if dist_m > &FIXED_POINT_HIT_M => {
                    eprintln!(
                        "! [points] 必到点「{}」{FIXED_POINT_HIT_M:.0}m 内没有可用采样点（被起点/灰点占住），标记落在 {dist_m:.0}m 外的最近采样上",
                        fixed[i].point_name
                    );
                }
                MarkMatch::Missing(MissReason::StrictRadius) => {
                    eprintln!(
                        "! [points] 必到点「{}」严格半径下没命中（PACE_FIXED_STRICT=1，不放开 10m）",
                        fixed[i].point_name
                    );
                }
                MarkMatch::Missing(_) => {
                    eprintln!(
                        "! [points] 必到点「{}」没有任何可用采样点",
                        fixed[i].point_name
                    );
                }
                _ => {}
            }
        }
    }
    // 海拔噪声的点距缩放：标定记录 14.9m/点，密采样（慢跑 6~7m/点）时
    // 噪声的「每公里含量」会随点数翻倍，按点距折算回去。≥标定点距时为
    // 1.0（标定区间逐字节不变）。
    let alt_scale = if track.len() >= 2 {
        let len_m: f64 = track
            .windows(2)
            .map(|w| crate::track::geo::distance((w[0].lat, w[0].lon), (w[1].lat, w[1].lon)))
            .sum();
        ((len_m / (track.len() - 1) as f64) / 14.9).clamp(0.40, 1.0)
    } else {
        1.0
    };
    // 全程时长：海拔回放时间轴（replay::altitude_shape_at）按它决定拉伸/真实速率。
    // 与 `point_json_full` 里 `cum.1 = (p.time_ms - start_ms)/1000` 同一原点。
    let total_sec = track.last().map_or(0.0, |last| {
        ((last.time_ms - start_ms) as f64 / 1000.0).max(0.0)
    });
    // 整场不变量（#38）：同一条链上每个采样点共享，只构造一次。
    let run_ctx = PointRunCtx {
        start_ms,
        n: track.len(),
        startup,
        seed,
        scheme,
        alt_range,
        alt_scale,
        total_sec,
    };
    let mut items: Vec<Value> = track
        .iter()
        .enumerate()
        .map(|(i, p)| {
            // `total_steps` 是 `point_json_full` 的历史入参，函数体内已不使用
            // （点位里没有 steps 字段），这里传 0 以免让调用方以为它影响点位。
            point_json_full(p, i, &run_ctx, &mut cursor, &cp_idxs)
        })
        .collect();

    // 配速平滑必须在这里做：逐点 speed 是「相邻两点位移 / 间隔」，轨迹带 GPS
    // 抖动时 App 的配速图满屏锯齿。真机是 GPS 多普勒测速，曲线本来就平滑。
    smooth_point_speed(&mut items);
    Ok(items)
}

/// 把实体里的整型字段从内部字符串转成数字。
///
/// 真机 `UploadFormatEntity.uid` / `selectedUnid` / `policy` 都是 `int`
/// （7.4.30 脱壳确认），报文里是数字字面量。空串只对 `selectedUnid` 合法
/// （未选学校时服务端也给 0），其它字段空串或非十进制内容一律报错——
/// 静默发 0 会把记录挂到别的账号上。
fn entity_int(field: &str, raw: &str, empty_is_zero: bool) -> Result<i64, Error> {
    let s = raw.trim();
    if s.is_empty() {
        if empty_is_zero {
            return Ok(0);
        }
        return Err(ErrorKind::client(format!(
            "{field} 为空，无法按真机 int 发送"
        )));
    }
    s.parse::<i64>().map_err(|_| {
        ErrorKind::client(format!(
            "{field}={raw:?} 不是十进制整数，无法按真机 int 发送"
        ))
    })
}

/// 用**已经造好的点位数组**组装报文。
///
/// `loc_items` 必须是 [`build_points`] 的产物，并且会被原样放进
/// [`Submission::points`]——一个字节都不重算。`flow::dry_run` 拿这份做自检，
/// `flow::run_full` 把同一份提交并上传 OBS，所以「自检校验的 == 上传的」。
///
/// # Errors
///
/// 失败时返回 [`Error`]：`ErrorKind` 区分登录态、限频、网络、厂商拒绝、围栏几何
/// 与本机 IO，调用方按类别决定提示与是否重试。
pub fn build_from_points(
    params: &SubmitParams,
    points: &[TrackPoint],
    fixed: &[FixedPoint],
    sim: &crate::track::SimResult,
    loc_items: Vec<Value>,
) -> Result<Submission, Error> {
    if points.is_empty() {
        return Err(ErrorKind::client("轨迹为空，无法组装报文".into()));
    }
    if loc_items.len() != points.len() {
        return Err(ErrorKind::client(format!(
            "点位数组 {} 条与轨迹 {} 点不一致，不能当同一份数据用",
            loc_items.len(),
            points.len()
        )));
    }
    if params.total_distance_m <= 0 || params.total_steps < 0 {
        return Err(ErrorKind::client("距离必须为正，步数不能为负".into()));
    }

    let complete = params.total_distance_m >= params.sel_distance_m
        && params.total_time_sec >= params.sel_run_time_sec;
    let un_complete_reason = if complete { 0 } else { 10 };
    let avg_step_freq = if params.total_time_sec > 0 {
        (f64::from(params.total_steps) * 60.0 / params.total_time_sec as f64).round() as i64
    } else {
        0
    };
    let speed_val = speed_field(params.total_distance_m as f64, params.total_time_sec);
    // 卡路里与功率用官方折算，不再用固定 62 kcal/km、也不再恒发 0 功率
    let calorie = calorie_for(
        params.total_distance_m as f64,
        params.total_time_sec,
        DEFAULT_WEIGHT_KG,
    );
    let avg_power: i64 = avg_power_for(
        params.total_distance_m as f64,
        params.total_time_sec,
        DEFAULT_WEIGHT_KG,
    );
    // 整数类型下 to_string 与 serde 序列化必然一致，不需要再做文本对齐。
    let avg_power_str = avg_power.to_string();

    // 轨迹点带瞬时速度（中心差分），服务端画图会用到
    // 单一数据源：直接用 simulate() 产出的桶。
    //
    // 之前这里拿 make_jitter(amp=1.0) **重新生成**了一套桶写进报文，而自检
    // 校验的是 sim.step_buckets、OBS 明细传的也是 sim.step_buckets——
    // 自检守 A、提交发 B、明细传 A，反检测设计整个落空。
    // amp=1.0 还是 ±100% 的均匀抖动，会造出 0 步桶（10 秒静止）。
    let sb: Vec<crate::track::SpeedBucket> = sim.speed_buckets.clone();
    let stb: Vec<crate::track::StepBucket> = sim.step_buckets.clone();

    // 累计爬升必须从**已生成的点位**反算，与 allLocJson 里的 bdA 物理同源。
    // 原来恒发 0：点位有起伏、总爬升却是 0，服务端按两点海拔差累计时立刻
    // 得到与上报值冲突的两套数字。
    let total_ascent = total_ascent_from_points(&loc_items);

    // 必到点数组：序号类字段（position / id / isFixed / flag）统一由
    // fixed_point_items 按真机规则发号，数组顺序也按途经顺序重排。
    // 早先这一层是「原样回显服务端的顺序 + position 填轨迹下标」，正是
    // App 详情页只显示一部分点位的原因，见函数注释与 docs/fix/FIXED-POINT-PARITY.md。
    let fp_items: Vec<Value> = fixed_point_items(fixed, points, params.start_time_ms);
    // 主报文这一层要 envelope：改成裸数组服务端直接 -10000
    // （成绩上传失败）。记录详情里 fivePointJson 回显 "" 是正常的，
    // 点位数据走的是 OBS 明细里的 fixed_point_json。
    // 键序按真机样本排列（五个键），字段集合与真机完全一致。
    let five_envelope = json!({
        "fivePointJson": serde_json::to_string(&fp_items)?,
        "freedomShowFence": false,
        "geoFencesJson": params.geo_fences_json,
        // 真机这份对象里是 -1（真实围栏 id 只在 geoFencesJson[0].id 里），
        // 见 payload_run_area_id 的注释。顶层 save_record 那个 runAreaId
        // 保持真实 id 不变。
        "runAreaId": payload_run_area_id(params.run_area_id),
        "useZip": false,
    });
    let five_pt_json = serde_json::to_string(&five_envelope)?;

    // 提交报文的桶 id 规则：60000+i；`queueNum` 不是 `i`，走与点位同一套
    // floor 分区（桶网格上的起步窗口 = startup_sec/10 整桶），见 apply_submit_ids
    let mut sb = sb;
    let mut stb = stb;
    crate::track::buckets::apply_submit_ids(&mut sb, &mut stb);
    // 服务端要的是**数组**，不是字符串化的 JSON。
    // 早先按 allLocJson 的模式套成了字符串，结果提交回来 -10000。
    let speed_arr = serde_json::to_value(&sb)?;
    let step_arr = serde_json::to_value(&stb)?;

    // ---- geeToken ----
    //
    // 真机的 geeToken 是本地算的（AES-256-CBC 套 GEE\0 帧），不依赖极验
    // 回调，所以离线也能生成。原来两处都发空串。
    //
    // 发空串的后果不是直接报错拒单，而是服务端把整次 run 的所有采样点
    // 统一打上「未通过校验」的兜底类型标记——表现就是里程、时长、步频、
    // 配速四项全过，只有「通过点位」那一项永远 false，而轨迹怎么调都是
    // 干净的。这条线很容易把排查带到轨迹上去。
    //
    // 签名侧和 body 侧必须引用同一个 String，否则签名串和回执体里的
    // token 不一致，服务端直接 10501。
    // ---- 身份与策略：真机实体是 int ----
    //
    // `UploadFormatEntity.uid` / `selectedUnid` / `policy` 都是 `int`，报文里
    // 必须是数字；以前一路按 String 拼，签名串的十进制文本虽然一样，但报文体
    // 的 JSON 类型和真机对不上。改完签名串逐字不变（`String.valueOf(int)`）。
    let uid_num = entity_int("uid", &params.uid, false)?;
    let unid_num = entity_int("selectedUnid", &params.unid, true)?;
    let policy_num = entity_int("policy", &params.policy, false)?;
    let uid_text = uid_num.to_string();

    let gee_token = crate::crypto::geetoken::token_for_run(&uid_text, &params.uuid);

    // ---- 签名（31 字段）----
    let sign_fields: SignFields = vec![
        ("address".into(), Some(String::new())),
        ("avgPower".into(), Some(avg_power_str.clone())),
        ("avgStepFreq".into(), Some(avg_step_freq.to_string())),
        ("calorie".into(), Some(calorie.to_string())),
        ("complete".into(), Some(complete.to_string())),
        ("errorCode".into(), Some("0".into())),
        ("faceCheck".into(), Some("0".into())),
        ("geeToken".into(), Some(gee_token.clone())),
        // Android 的 String.valueOf(false) 是小写；写成 "False" 签名必然不过（10501）
        ("getPrize".into(), Some("false".into())),
        // 签名侧固定字符串 "null"，body 侧才是 JSON null
        ("goalId".into(), Some("null".into())),
        ("policy".into(), Some(policy_num.to_string())),
        (
            "selDistance".into(),
            Some(params.sel_distance_m.to_string()),
        ),
        (
            "selRunTime".into(),
            Some(params.sel_run_time_sec.to_string()),
        ),
        ("selectedUnid".into(), Some(unid_num.to_string())),
        ("speed".into(), Some(speed_val.to_string())),
        ("sportType".into(), Some(params.sport_type.to_string())),
        ("startTime".into(), Some(params.start_time_ms.to_string())),
        ("status".into(), Some("0".into())),
        ("stopTime".into(), Some(params.stop_time_ms.to_string())),
        ("themeId".into(), Some("0".into())),
        ("totalAscent".into(), Some(total_ascent.to_string())),
        ("totalDis".into(), Some(params.total_distance_m.to_string())),
        ("totalSteps".into(), Some(params.total_steps.to_string())),
        ("totalTime".into(), Some(params.total_time_sec.to_string())),
        ("uid".into(), Some(uid_text.clone())),
        (
            "unCompleteReason".into(),
            Some(un_complete_reason.to_string()),
        ),
        ("unauthorized".into(), Some("0".into())),
        ("useMobilityTools".into(), Some("0".into())),
        ("uuid".into(), Some(params.uuid.clone())),
        ("validDis".into(), Some(params.total_distance_m.to_string())),
        ("validTime".into(), Some(params.total_time_sec.to_string())),
    ];
    let signature = sport_signature(&sign_fields);
    let canonical = crate::crypto::sign::canonical_string(&sign_fields);

    // 报文主体走 `SubmitBodyWire`（#38 第二层）：字段名、顺序、类型都在
    // protocol crate 里定义，这里只填值。签名串与 body 的字段集合不是同一个
    // （签名侧 `goalId` 是字符串 "null"，body 侧是 JSON null），两边都从这里派生。
    let save_record = SubmitBodyWire {
        address: String::new(),
        // 轨迹不进 body：真机发空串，点集只走 OBS 的 run_data。
        //
        // 详情接口对这类提交一律回 allLocJson=null、jsonFromObs=1（实测 50/50），
        // 所以塞不塞点都不会让详情带回坐标。发空串是为了跟真机报文一致，
        // 少一个可能被判「非真机」的差异字段。App 拿 jsonFromObs=1 之后到底
        // 会不会去 OBS 拉，见 docs/notes/TRAJECTORY-DISPLAY.md 的「未定项」。
        all_loc_json: String::new(),
        avg_power,
        avg_step_freq,
        calorie,
        complete,
        error_code: 0,
        face_check: 0,
        five_point_json: five_pt_json,
        gee_token,
        get_prize: false,
        goal_id: None,
        // 真机走 Gson serializeNulls，`prizeName` 虽然没值也会出现在报文里。
        // 缺字段和 null 对服务端的解析不是一回事（脱壳确认 7.4.0/7.4.20 都有）。
        prize_name: None,
        is_upload: false,
        latitude: points[0].lat,
        longitude: points[0].lon,
        // 服务端从策略里取，客户端传 0
        max_run_time: 0,
        min_steps: 0,
        policy: policy_num,
        record_url: String::new(),
        room_id: 0,
        // 顶层**不发** `runAreaId`：7.4.21 的 `UploadFormatEntity` 47 个字段里
        // 没有它，只有 `fivePointJson` envelope（`PointJsonEntity`）那一层有。
        //
        // 真机 `CreditRunPIml.setSegmentJson` 算完反作弊后把 segmentJson 清成
        // 空串，实际**上传空串**，不是空数组（对 7.4.20 真 dex 的脱壳确认）。
        segment_json: String::new(),
        sel_distance: params.sel_distance_m,
        sel_run_time: params.sel_run_time_sec,
        selected_unid: unid_num,
        // 两份脱壳证据冲突，**不要**按单份改：
        // - JustLikeCheese fork 3616b217（7.4.20 /proc/mem carve）：true
        // - Inverx FridaDump（7.4.20，8 dex 明文，见 FRIDADUMP-7420-CHECK.md）：
        //   全量只有一个 setMore 调用点，在补传路径，取值来自服务端 bean.isMore()；
        //   正常运行路径里没有写入，字段保持默认 false。该包盲区是 classes7 有
        //   2,354 个 com/zjwh 方法被抽成 native，写入点可能就在里面。
        // 7.4.30 的 `UploadFormatEntity` 直接写着 `private boolean more = true;`
        // （字段初始化，不是 setter），即正常运行路径默认 true —— 与 JustLikeCheese
        // 那份一致，所以保持 true。
        more: true,
        original_sign: crate::crypto::sign::original_sign(&sign_fields),
        signature,
        speed: speed_val,
        speed_per_ten_sec: speed_arr,
        sport_type: params.sport_type,
        start_time: params.start_time_ms,
        status: 0,
        steps_per_ten_sec: step_arr,
        stop_time: params.stop_time_ms,
        theme_id: 0,
        total_ascent,
        total_dis: params.total_distance_m,
        total_steps: params.total_steps,
        total_time: params.total_time_sec,
        uid: uid_num,
        un_complete_reason,
        unauthorized: 0,
        // 官方判定为 (int)((float)未达标段 / 总段 * 100) >= unqualifiedRate && openTimeInterval
        // 时置 1；这两个键来自学校规则，本侧未解析，保持 0。
        use_mobility_tools: 0,
        uuid: params.uuid.clone(),
        valid_dis: params.total_distance_m,
        valid_time: params.total_time_sec,
    }
    .to_value();

    // 真正的 objectKey 要等提交返回 rrid 才能算，这里先给出 detail key 的雏形
    let object_key = crate::api::obs::detail_key(params.start_time_ms, &params.uuid);

    Ok(Submission {
        save_record,
        object_key,
        canonical,
        points: loc_items,
    })
}

#[cfg(test)]
mod tests {
    include!("submit_tests_1.rs");
    include!("submit_tests_2.rs");
    include!("submit_tests_3.rs");
    include!("submit_tests_4.rs");
}

/// 提交成绩：`POST /api/v70260/runnings/save/record`。
///
/// 这是整条链路唯一会产生真实记录的请求。失败要区分两类：
/// - 网络/加密失败 → 可重试
/// - 业务驳回 → **不能重试**，错误次数会累积
///
/// 成功码是 **10000**，不是 0。这一点很容易踩：接口在顶层 `error` 里回
/// `{"error":10000,"message":"成功"}`，照「err != 0 就是失败」判断就会把
/// 一次成功的提交当成驳回，用户看到「提交被驳回 error=10000: 成功」。
/// 高频驳回码对应的引导文案。空串表示没有针对性提示，沿用原错误文案。
///
/// 抽成独立函数是为了能单测：这段逻辑早先被 `?` 之后恒假的条件挡在外面，
/// 四条提示一行都执行不到（`expect_ok` 只放行 10000）。
fn reject_hint(code: i64) -> &'static str {
    match code {
        11016 => "（不在有效跑步时段，记分跑有固定时段限制，等等再来）",
        10003 => "（签名错误，检查 device_id 是否被重置）",
        10121 => "（账号已在其他设备登录，先退出或等 1 小时）",
        10603 => "（请求过于频繁，被限流）",
        _ => "",
    }
}

/// 一次提交的失败，带上「能不能确定没入账」这个关键区分。
///
/// 这里没有换成 `ErrorKind`：调用方要的是「明确驳回还是结果未知」，文案可能
/// 还拼了针对该错误码的提示，类别本身没有消费者。
#[derive(Debug)]
pub struct SubmitFailure {
    /// 给用户看的失败说明。
    pub message: String,
    /// `true` = 服务端明确驳回（有业务错误码），可以确定没有入账；
    /// `false` = 网络错误 / HTTP 层异常 / 响应看不懂，**结果未知**。
    ///
    /// 这个区分决定了提交台账怎么写：明确驳回可以释放时间段，让用户重来；
    /// 未知必须留着 pending，因为「查不到」不等于「没入账」。
    pub rejected: bool,
}

/// 提交记录。失败统一归为厂商协议错误；
/// 需要区分「明确驳回 / 结果未知」的调用方请用 `save_record_detailed`。
///
/// # Errors
///
/// 失败时返回 [`Error`]：`ErrorKind` 区分登录态、限频、网络、厂商拒绝、围栏几何
/// 与本机 IO，调用方按类别决定提示与是否重试。
pub fn save_record(
    client: &Client,
    body: &Value,
    runes: &str,
    runef: &str,
) -> Result<Value, Error> {
    save_record_detailed(client, body, runes, runef).map_err(|f| ErrorKind::protocol(f.message))
}

/// 同 [`save_record`]，但把「明确驳回」和「结果未知」分开回报。
///
/// # Errors
///
/// 失败时返回 [`Error`]：`ErrorKind` 区分登录态、限频、网络、厂商拒绝、围栏几何
/// 与本机 IO，调用方按类别决定提示与是否重试。
pub fn save_record_detailed(
    client: &Client,
    body: &Value,
    runes: &str,
    runef: &str,
) -> Result<Value, SubmitFailure> {
    // 真机提交会额外带 runes / runef 两个关联头：
    //   runes = 策略时间戳 + uid      （这条记录基于哪一次策略下发）
    //   runef = 运行 uuid + startTime （这份轨迹属于哪一次运行）
    // 缺了它们提交照样能成，但风控侧少了把「策略→运行→成绩」串起来的
    // 线索，关联性更弱。见 Miempire src/api/submit.rs:228-237。
    // 网络层失败一律算「未知」：请求可能已经到达服务端并入了账，
    // 只是响应没回来。这种时候自动重试就是制造重复记录。
    let raw = client
        .request_with_headers(
            "POST",
            &format!(
                "{}/api/v70260/runnings/save/record",
                crate::crypto::consts::hosts::RUN
            ),
            Some(body),
            &[("runes", runes), ("runef", runef)],
        )
        .map_err(|e| SubmitFailure {
            message: e.to_string(),
            rejected: false,
        })?;
    // 业务层：`expect_ok` 只放行 10000，失败时直接给 Err。为了同时拿到
    // 「明确驳回 / 结果未知」这个区分和四条高频驳回提示，这里自己回读原始
    // 响应取错误码 —— 早先那段 `if err != 0 && err != 10000 { …hint… }`
    // 在 `?` 之后恒假，提示一行都执行不到，而且明确的业务驳回会被当成「未知」。
    let v = match crate::api::client::expect_ok(&raw) {
        Ok(v) => v,
        Err(e) => {
            let code = serde_json::from_str::<Value>(&raw)
                .ok()
                .and_then(|v| v.get("error").and_then(serde_json::Value::as_i64));
            let hint = match code {
                Some(c) => reject_hint(c),
                None => "",
            };
            return Err(SubmitFailure {
                message: if hint.is_empty() {
                    e.to_string()
                } else {
                    format!("{e}{hint}")
                },
                // 正数业务码 = 服务端明确驳回，可以释放时间段；
                // -10000 集群故障、解析不出码 = 结果未知，台账留 pending
                rejected: matches!(code, Some(c) if c > 0),
            });
        }
    };
    Ok(v.get("data").cloned().unwrap_or(Value::Null))
}

/// 提交后的记录 id。
#[must_use]
pub fn extract_record_id(data: &Value) -> Option<i64> {
    data.get("rrid")
        .or_else(|| data.get("id"))
        .and_then(serde_json::Value::as_i64)
        .or_else(|| {
            data.get("recordId")
                .and_then(|x| x.as_str())
                .and_then(|s| s.parse().ok())
        })
}

#![allow(
    clippy::assigning_clones,
    reason = "克隆赋值是两段所有权独立的路径，改成 clone_from 会改变借用关系"
)]
#![allow(
    clippy::bool_to_int_with_if,
    reason = "这里要的是字节值 0/1，from(bool) 的可读性反而差"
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
    clippy::default_trait_access,
    reason = "显式写出 Default::default() 是为了在类型推断处一眼看出构造目标"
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
    clippy::map_unwrap_or,
    reason = "unwrap_or 与 map_or 的求值时机在这里有语义差别"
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
    clippy::single_match_else,
    reason = "两个分支语义不同（正常 / 异常），if let 会把异常分支埋掉"
)]
#![allow(
    clippy::too_many_lines,
    reason = "这些是平铺的数据表、注册表或测试夹具，按行数切开反而看不出全貌"
)]

//! 完整提交流程编排。
//!
//! 顺序不能乱，每一步的产物都是下一步的输入：
//!
//! ```text
//! ① policy   → policy 串、minDistance
//! ② fence    → 选中校区、runAreaId、围栏几何
//! ③ points   → 打卡点（BD-09）
//! ④ 规划轨迹 → 必经点全部命中的闭环
//! ⑤ 采样     → 等时间 5 秒沿几何折线取上报点（真机节奏）
//! ⑥ simulate → 步数、10 秒分桶
//! ⑦ preflight→ 本地自检，不过就不发
//! ⑧ OBS      → 上传轨迹明细，拿 objectKey
//! ⑨ submit   → 提交结算
//! ⑩ 静默窗口 → 提交后一段时间内不能再有跑步请求
//! ```
//!
//! 第 ⑦ 步是安全闸：**宁可本地失败，也不要把注定被驳回的报文发出去**。
//! 驳回会记错误次数，异常多了触发风控。

use serde_json::Value;

use super::client::Client;
use super::fence::FencePick;
use super::points::PointsContext;
use super::policy::PolicyInfo;
use crate::error::{Error, ErrorKind};
use crate::track::{Report, SimParams, simulate};

mod route;
mod sample;
mod stadium;
mod stage;
mod upload;

use self::sample::{
    SampleStage, audit_points, inspect_probe, log_point_distances, sample_stage, warn_point_order,
};
use self::stage::{
    TrackStage, plan_stage, rerun_start_ms, stage_fence, stage_points, stage_policy,
    start_for_immediate_run,
};
pub(crate) use upload::day_key_of;
pub use upload::{
    SILENCE_SEC, body_pace_note, detail_payload, detail_payload_rrid, omit_five_point_for_free_run,
    run_full, silence_ok, upload_detail,
};

/// 操场模式采用的点位经过顺序。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum StadiumOrder {
    /// 按服务端下发的点位数组序。
    #[default]
    Service,
    /// 按点位在场地周围的空间环序。
    Spatial,
}
/// 一次跑步的参数。
#[derive(Debug, Clone)]
pub struct RunParams {
    /// 中心点纬度（WGS84）。
    pub center_lat: f64,
    /// 中心点经度（WGS84）。
    pub center_lng: f64,
    /// 目标里程（米）。
    pub distance_m: f64,
    /// 目标时长（秒）。
    pub duration_sec: i64,
    /// 运动类型（提交报文里的 sportType）。
    pub sport_type: i32,
    /// runMode：1=校园跑，2=户外跑，3=室外锻炼。
    pub run_mode: i64,
    /// 指定步数，`None` 由模型推算。
    pub steps: Option<i32>,
    /// 随机种子。
    pub seed: u64,
    /// 几何采样间距（米）。
    ///
    /// **只管几何**：拐角、绕线、摆动都在这条密采样折线上算。上报节奏由
    /// [`Self::sample_interval_sec`] 决定，两者不要混——早先这一个字段同时
    /// 兼任两件事，于是「5 米一个点」就等于「1.65 秒一个点」，采样率是真机
    /// 的三倍（真机 4.91 秒/点）。
    pub sample_step_m: f64,
    /// 上报采样间隔（秒/点）。真机实测 4.91 s/点、稳态严格 5 秒。
    ///
    /// 这是**报文里那个节奏**：`allLocJson` 相邻点的 `totalTime` 差。
    /// 改成别的值就等于放弃与真机对齐，`preflight` 的 `SAMPLE_RATE` 会拦。
    pub sample_interval_sec: f64,
    /// 是否优先沿真实道路规划（OSM）。查不到路网时自动降级。
    pub prefer_roads: bool,
    /// 指定开始时刻（毫秒戳）。`None` 表示现在开跑。
    ///
    /// 补跑时由 `start_time` 模块算好传进来——那边已经保证了
    /// 「开始 + 用时 + 抖动余量 ≤ 现在」，所以这里不再二次校验。
    pub start_at_ms: Option<i64>,
    /// 手绘轨迹（BD-09 经纬度对）。`Some` 时跳过 planner，直接采用。
    ///
    /// 用户清楚哪栋楼在哪，手画比算法猜靠谱——尤其 OSM 在该校区
    /// 零建筑数据、几何规划只能凭直线连点的时候。
    pub custom_path: Option<Vec<(f64, f64)>>,
    /// 终点（可选）：给了就让轨迹收在这里，而不是绕回起点。
    pub end: Option<(f64, f64)>,
    /// 是否尝试「按打卡点反推操场」。
    ///
    /// 控制台有「自动规划 / 操场绕圈」两个选项，这里必须如实反映用户选的那个：
    /// 早先只判 `run_mode == 1`，于是选了「自动规划」也会被拿去试操场，打卡点
    /// 恰好围成长方形就被判成跑道，画出一条不在任何跑道上的椭圆——用户的
    /// 选择被静默改写。issue #37 起默认 `false`（走路网/按序串点），操场是
    /// 显式选项：CLI 用 `PACE_PREFER_STADIUM=1`、web 用 mode=stadium 打开。
    pub prefer_stadium: bool,
    /// 显式按操场的空间环序经过点位；不强制服务端下发的数组序。
    pub stadium_order: StadiumOrder,
    /// 海拔区间 `(最低, 最高)`，米。`None` 用默认 150±8m（真机 bdA 实测 142.4~158.5）。
    pub alt_range: Option<(f64, f64)>,
    /// 自由跑 / 户外跑：不拉围栏、不拉打卡点，轨迹绕锚点自由生成，
    /// 提交报文**省略** `fivePointJson`（OBS 明细仍发空数组 envelope）。
    ///
    /// 依据 neko（NekoSportsWorldTool）实测：sportType=4 自由跑（不计学期
    /// 成绩）、6 户外跑，策略走 runMode=2（无时段限制、geoFence=null）；
    /// 2/5 服务端拒「uid 不存在」，3 有特殊 roomId 签名规则。
    /// 记分跑保持 `false`，行为不变。
    pub free_run: bool,
}

impl RunParams {
    /// 统一校验。CLI、Web、库调用都必须走这里。
    ///
    /// 之前三个入口各写一套：Web 拦到 300 分钟，CLI 什么都不拦，
    /// `MAX_RUN_TIME`（7200 秒 = 120 分钟）这个常量定义了却从没被引用。
    /// 结果 `run 2 200` 能一路走到提交，必然被服务端驳回，还累计风控次数。
    ///
    /// # Errors
    ///
    /// 失败时返回 [`Error`]：`ErrorKind` 区分登录态、限频、网络、厂商拒绝、围栏几何
    /// 与本机 IO，调用方按类别决定提示与是否重试。
    pub fn validate(&self) -> Result<(), Error> {
        if !self.distance_m.is_finite() || self.distance_m <= 0.0 {
            return Err(ErrorKind::client(format!(
                "距离必须是正数，收到 {}",
                self.distance_m
            )));
        }
        if self.distance_m > 42_000.0 {
            return Err(ErrorKind::client(format!(
                "距离 {} m 超过上限 42000 m（42 公里）",
                self.distance_m
            )));
        }
        if self.duration_sec <= 0 {
            return Err(ErrorKind::client(format!(
                "时长必须为正，收到 {} 秒",
                self.duration_sec
            )));
        }
        if self.duration_sec > crate::api::submit::MAX_RUN_TIME {
            return Err(ErrorKind::client(format!(
                "时长 {} 秒超过上限 {} 秒（{} 分钟）——超过这个值服务端必然驳回",
                self.duration_sec,
                crate::api::submit::MAX_RUN_TIME,
                crate::api::submit::MAX_RUN_TIME / 60
            )));
        }
        if let Some(st) = self.steps
            && st < 0
        {
            return Err(ErrorKind::client(format!("步数不能为负，收到 {st}")));
        }
        if !(-90.0..=90.0).contains(&self.center_lat)
            || !(-180.0..=180.0).contains(&self.center_lng)
        {
            return Err(ErrorKind::client(format!(
                "定位锚点越界: ({}, {})",
                self.center_lat, self.center_lng
            )));
        }
        if self.sample_step_m <= 0.0 || self.sample_step_m > 100.0 {
            return Err(ErrorKind::client(format!(
                "几何采样间距不合理: {} m",
                self.sample_step_m
            )));
        }
        // 上报节奏校验。
        //
        // 老代码校验的是「采样间距 ÷ 平均速度 ≥ 1 秒」，也就是只防「两个点
        // 时间戳相同、画出 0 时长段」这一种显错，5 米（1.65 秒）轻松过关——
        // **没有任何地方比对真机那个 4.91 秒的节奏**，采样率是真机三倍却
        // 一路绿灯。现在节奏是独立参数，直接按秒卡：
        //
        // - 下界 1 秒：报文 `totalTime` 精度是秒，再小必然出现 0 时长段；
        // - 上界：与真机 4.9115 s 比，超过 3 倍就不是同一类数据了。
        //   （硬拦在 15 秒，容忍度留给压测；更严的「必须贴着 5 秒」在
        //   `preflight::SAMPLE_RATE` 里，那里看的是**生成结果**的分布。）
        if !self.sample_interval_sec.is_finite() || self.sample_interval_sec < 1.0 {
            return Err(ErrorKind::client(format!(
                "上报采样间隔 {}s 不合理：报文时间精度是秒，小于 1 秒会画出 0 时长段",
                self.sample_interval_sec
            )));
        }
        if self.sample_interval_sec > 15.0 {
            return Err(ErrorKind::client(format!(
                "上报采样间隔 {}s 超过真机节奏（{:.2}s）的三倍，点数会明显偏少",
                self.sample_interval_sec,
                crate::track::REAL_MEAN_INTERVAL_SEC
            )));
        }
        // 点数下界：一条轨迹至少要有两个点，且起步额外点需要时长够长。
        let est = crate::track::sample_times(self.duration_sec, 0, self.sample_interval_sec);
        if est.len() < 4 {
            return Err(ErrorKind::client(format!(
                "时长 {}s / 间隔 {}s 只能采出 {} 个点，至少要 4 个",
                self.duration_sec,
                self.sample_interval_sec,
                est.len()
            )));
        }
        if est.len() > 40_000 {
            return Err(ErrorKind::client(format!(
                "时长 {}s / 间隔 {}s 会采出 {} 个点，报文过大",
                self.duration_sec,
                self.sample_interval_sec,
                est.len()
            )));
        }
        Ok(())
    }
}

impl Default for RunParams {
    fn default() -> Self {
        Self {
            center_lat: 30.5,
            center_lng: 104.0,
            distance_m: 2000.0,
            duration_sec: 720,
            sport_type: 1,
            run_mode: 1,
            steps: None,
            seed: 0,
            // 几何采样间距：**只管形状，不管节奏**。
            //
            // 曾经改成 10m，理由抄自 fork「真机 2km 约 200 点」。但从 OBS
            // 里把真机对象取出来数过：1200000008 是 1.93km / **406 点**
            // = 4.75m/点，1200000010 是 1.81km / 375 点 = 4.8m/点，
            // 1200000011 是 2.04km / 419 点 = 4.9m/点。三条都是 4.8m 左右，
            // 没有一条是 10m——但那是**上报点**的间距，不是几何步长。
            //
            // 现在两者拆开了：几何继续 5m（拐角、绕楼要密），上报点由
            // `sample_interval_sec` 沿这条折线按时间取（真机 4.91s/点）。
            // 5m 几何 + 5s 上报 = 1683m 出 114 点、14.9m/点，与真机同构。
            sample_step_m: 5.0,
            // 上报节奏：与真机对齐（等时间 5 秒，见 `track::sample_times`）。
            sample_interval_sec: crate::track::SAMPLE_INTERVAL_SEC,
            prefer_roads: true,
            start_at_ms: None,
            custom_path: None,
            end: None,
            alt_range: None,
            prefer_stadium: false,
            stadium_order: StadiumOrder::Service,
            free_run: false,
        }
    }
}

/// 每一步的日志。
pub type Log = dyn FnMut(&str);

/// 流程产物。
#[derive(Debug, Clone)]
pub struct RunOutcome {
    /// 学校规则。
    pub policy: PolicyInfo,
    /// 选中的围栏和兜底标记。
    pub fence: Option<FencePick>,
    /// 打卡点上下文。
    pub points: PointsContext,
    /// 轨迹点数。
    pub track_points: usize,
    /// 轨迹实际长度（米）。
    pub actual_length_m: f64,
    /// 总步数。
    pub total_steps: i32,
    /// 平均步频（步/分钟）。
    pub avg_cadence: f64,
    /// 自检报告。
    pub report: Report,
    /// 轨迹点（含时间戳），提交与明细上传都要用。
    pub track: Vec<crate::track::TrackPoint>,
    /// 合成的步数/分桶数据。
    pub sim: crate::track::SimResult,
    /// 本次跑步的起始时间戳（毫秒）。
    pub start_ms: i64,
    /// 几何实测里程（可能和目标有小偏差）。
    pub real_length_m: i64,
    /// OBS 上传用的对象 key 列表。
    pub obs_keys: Vec<String>,
    /// 是否已提交。
    pub submitted: bool,
    /// 服务端记录 id，提交成功后才有。
    pub record_id: Option<i64>,
    /// 本次报文用的点位数组（28 字段/点，与 `allLocJson` 同构）。
    ///
    /// **同一份实例**：`dry_run` 里由 `submit::build_points` 造一次，自检按它
    /// 校验（`verify_view` / `audit_derived`），`run_full` 把同一份交给报文与
    /// OBS 明细上传，再也不重建（见 `docs/fix/FIX-A4-SINGLE-POINT-SOURCE.md`）。
    pub submission_points: Vec<Value>,
    /// 本次的必到点（服务端点位 → `submit::FixedPoint`）。
    ///
    /// 自检与提交共用同一份。早先 probe 传的是空数组，于是 `type=2` 的打卡
    /// 标记与 `fivePointJson` 的 `isFixed` 只有上传那份才有——自检守着另一份报文。
    pub fixed: Vec<crate::api::submit::FixedPoint>,
    /// 轨迹实际走的支路：`"stadium"` 操场绕圈 / `"route"` 围栏路线 /
    /// `"draw"` 手绘。
    pub track_mode: &'static str,
    /// 请求了操场绕圈但判定「打卡点不像操场」而回退到路线规划。
    pub stadium_fallback: bool,
    /// 每个被轨迹经过的点位：`(点位下标 0-based, 首次经过的采样点下标)`。
    ///
    /// 与 `[point-dist]` / `[point-order]` 日志同源——在线预演原样发给前端，
    /// 地图据此标出「错序」的打卡点，编号与日志 `#N` 保持同一套（issue #193）。
    pub point_order: Vec<(usize, i64)>,
}

/// 只做到自检为止（不发任何写请求）。
///
/// 用来在提交前确认数据没问题——大部分坑在这一步就能发现。
///
/// # Errors
///
/// 失败时返回 [`Error`]：`ErrorKind` 区分登录态、限频、网络、厂商拒绝、围栏几何
/// 与本机 IO，调用方按类别决定提示与是否重试。
pub fn dry_run(client: &Client, p: &RunParams, log: &mut Log) -> Result<RunOutcome, Error> {
    p.validate()?;
    // 校时：之后所有时间戳都必须落在服务器时间轴上。
    // 「开始时间 + 时长 ≤ 服务器现在」是服务端硬判据，本机时钟偏十几分钟
    // 就直接驳回，而本地自检用同一个时钟，永远发现不了这个偏差。
    // 阶段计时：每一步都报耗时，卡住时日志里能直接看出卡在哪一段。
    let dry_t0 = std::time::Instant::now();
    let mut stage_t = dry_t0;

    let (server_now, skew) = super::gmttime::server_now_ms(client);
    match skew {
        Some(off) if off.abs() >= 1000 => log(&format!(
            "√ [clock] 已校时：服务器比本机{}{}ms",
            if off > 0 { "快" } else { "慢" },
            off.abs()
        )),
        Some(_) => log("√ [clock] 已校时：与本机一致"),
        None => log("· [clock] 校时失败，按本机时钟继续"),
    }
    let start_ms = match p.start_at_ms {
        // 补跑：时间是外部算好的，但**必须搬到服务器时间轴上**再发。
        //
        // `start_time` 模块用的是本机时钟（它没有服务器时间），算出来的 `t`
        // 带本机误差。校时拿到的 `skew` 原来只写进日志就丢了——本机快 10 分钟
        // 时，补跑记录会原样落到服务器未来轴，同样被「开始 + 时长 ≤ 现在」
        // 驳回。`skew = 服务器 - 本机`，所以是加。
        Some(t) => {
            use rand::RngExt;
            let mut r = rand::rng();
            let wanted = rerun_start_ms(t, skew) + r.random_range(0..4_000i64);
            // 上界钳制：补跑时刻加时长越过服务器现在，服务端按
            // 「开始 + 时长 ≤ 现在」直接驳回，且失败计入错误次数。
            // 以前只校了下界（72 小时），上界靠调用方自觉，`startAtMs` 直接
            // 传未来时刻时必然踩。这里统一压到 `latest_start_ms` 以内。
            let clamped = crate::api::start_time::clamp(wanted, server_now, p.duration_sec);
            if clamped.clamped {
                log(&format!(
                    "! [clock] 补跑时刻太靠近现在，已提前 {:.0} 秒（否则结束时间落在服务器未来，必被驳回）",
                    (wanted - clamped.ms) as f64 / 1000.0
                ));
            }
            clamped.ms
        }
        // 「现在跑」= 补一条**刚跑完**的记录，不是「从现在开始跑」。
        //
        // 早先这里取 `server_now + 0~5s`，而 `stop = start + duration*1000`，
        // 于是整条记录的时间窗必然落在服务器未来——服务端按「开始 + 时长 ≤
        // 服务器当前时间」判据会驳回，且失败计入错误次数。现在把结束时刻压到
        // 服务器现在之前的 5~9 秒（留余量吸收往返延迟与毫秒抖动），
        // 起跑时刻随之倒推一整个时长。
        None => {
            use rand::RngExt;
            let mut r = rand::rng();
            // 5~9 秒余量：吸收提交往返延迟与服务端毫秒级抖动
            start_for_immediate_run(
                server_now,
                p.duration_sec,
                5_000 + r.random_range(0..4_000i64),
            )
        }
    };

    // 补跑时间窗口：服务端按**滚动 72 小时**判（#97 实测：距起跑 66.6 小时、
    // 已跨 3 个自然日仍然通过；78.7 小时被拒 11518），所以按毫秒下界校验。
    //
    // CLI 的 `at`/`ago`/`rand` 在 `start_time` 里已经查过一遍，但网页
    // `/api/run` 是**直接传 `startAtMs`** 进来的，绕过了那条检查；而且显式
    // 时刻这里还要叠加 `skew` 搬到服务器时间轴。放在这一个点上，两条入口
    // 一次覆盖，用的是服务器时钟而不是本机时钟。
    crate::api::start_time::check_window(start_ms, server_now)?;

    // ⓿ 学期进度：记分跑要先知道还差多少
    if p.run_mode == 1 {
        match super::semester::fetch_summary(client) {
            Ok(sm) => log(&format!("√ [semester] {}", sm.summary())),
            Err(e) => log(&format!("· [semester] 查询失败（不影响流程）: {e}")),
        }
        match super::semester::fetch_goal(client, p.run_mode) {
            Ok(g) if g.target_dis > 0.0 => {
                let left = g.remaining_dis(0.0) / 1000.0;
                log(&format!(
                    "√ [goal] 学期目标 {:.1}km / {} 次{}",
                    left,
                    g.target_count,
                    if g.days_left(server_now) >= 0 {
                        format!("，还剩 {} 天", g.days_left(server_now))
                    } else {
                        String::new()
                    }
                ));
            }
            Ok(_) => {}
            Err(e) => log(&format!("· [goal] 查询失败（不影响流程）: {e}")),
        }
    }

    // ① policy
    let pol = stage_policy(client, p, log)?;
    log(&format!(
        "[耗时] 校时+策略 {:.1}s",
        stage_t.elapsed().as_secs_f64()
    ));
    stage_t = std::time::Instant::now();

    // ② fence
    let pick = stage_fence(client, p, log)?;
    log(&format!(
        "[耗时] 围栏 {:.1}s",
        stage_t.elapsed().as_secs_f64()
    ));
    stage_t = std::time::Instant::now();

    // ③ points
    let pt = stage_points(client, p, pick.as_ref(), log);
    log(&format!(
        "[耗时] 打卡点 {:.1}s",
        stage_t.elapsed().as_secs_f64()
    ));
    stage_t = std::time::Instant::now();

    // ④ 规划
    // 规划也打一条设备摘要：这时还没发出提交请求，但用的就是这套设备身份，
    // 前面几步的请求（policy / fence / points）已经带着它出去了。
    log(&client.device_log_line_tagged("规划"));
    let stage = plan_stage(p, &pt, pick.as_ref(), start_ms, log)?;
    let TrackStage {
        cps,
        blockers_used,
        track,
        track_mode,
        stadium_fallback,
    } = stage;

    log(&format!(
        "[耗时] 规划 {:.1}s",
        stage_t.elapsed().as_secs_f64()
    ));
    stage_t = std::time::Instant::now();

    // ⑤ 上报采样
    let SampleStage {
        track_points,
        real_len,
        timed,
    } = sample_stage(p, &pol, &track, &cps, &blockers_used, start_ms, log)?;

    // ⑥ simulate
    let sp = SimParams {
        total_distance_m: real_len as f64,
        total_sec: p.duration_sec,
        start_ms,
        target_steps: p.steps,
        seed: if p.seed != 0 { p.seed } else { start_ms as u64 },
        ..Default::default()
    };
    let sim = simulate(&timed, &sp)?;
    log(&format!(
        "√ [simulate] {} 步，平均步频 {:.1} 步/分，{} 个分桶",
        sim.total_steps,
        sim.avg_cadence,
        sim.step_buckets.len()
    ));

    // ⑦ 自检
    //
    // 校验对象必须是**报文里那份数据**，不是内存里的 sim/params。
    // 之前 preflight 吃的是 sim，而报文是 build() 另外拼的——两边一旦
    // 分叉（历史 bug：桶被重新生成过），自检就在守一份发不出去的数据。
    let cp_tuples: Vec<(f64, f64, String)> =
        cps.iter().map(|c| (c.lat, c.lng, c.name.clone())).collect();
    // 先按真实参数把报文组装出来（纯本地计算，不联网），再把它反解成
    // 校验视图。这一步是「自检守 A、提交发 B」的根治：检查对象从内存结构
    // 换成报文 JSON 反解的结果，两者物理上是同一份数据。
    // uid/unid 用占位符——校验不看身份字段。
    let probe = crate::api::submit::SubmitParams {
        uid: "10000000".into(),
        unid: "0".into(),
        uuid: "00000000-0000-4000-8000-000000000000".into(),
        sport_type: p.sport_type,
        total_distance_m: real_len,
        total_time_sec: p.duration_sec,
        total_steps: sim.total_steps,
        start_time_ms: start_ms,
        stop_time_ms: start_ms + p.duration_sec * 1000,
        sel_distance_m: pol.min_distance,
        sel_run_time_sec: p.duration_sec,
        policy: pol.policy.to_string(),
        run_area_id: -1,
        geo_fences_json: "[]".into(),
        total_ascent: 0,
        alt_range: p.alt_range,
    };
    // 必到点：这里只挑「是哪个点」（两套坐标 + 名字），**不发号**。
    //
    // `position` / `id` / `isFixed` / `flag` 全部交给 submit::fixed_point_items
    // 按真机规则统一发号，原因见那里的注释与 docs/fix/FIXED-POINT-PARITY.md。
    // 早先这里把 `position` 填成「该点在轨迹点数组里的首次经过下标」
    // （实测 0/71/88/170/51），真机填的是 0..N-1 的连续序号；App 详情页按
    // position 排序/取下标，非连续值就只显示得出其中一部分必到点。
    //
    // **这一份必须自检与提交共用**：点位里的 `type=2` 打卡标记、报文
    // `fivePointJson` 的 `isFixed`/`isPass` 都由它派生。早先 probe 传的是
    // 空数组，自检校验的点位里一个打卡标记都没有，而上传那份有——两份实例。
    let fixed: Vec<crate::api::submit::FixedPoint> = pt
        .points
        .iter()
        .map(|raw| {
            let bd = (
                raw.get("lat")
                    .and_then(serde_json::Value::as_f64)
                    .unwrap_or(0.0),
                raw.get("lon")
                    .and_then(serde_json::Value::as_f64)
                    .unwrap_or(0.0),
            );
            crate::api::submit::FixedPoint {
                lat: bd.0,
                lon: bd.1,
                point_name: raw
                    .get("pointName")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
                // 缺 GCJ 坐标（点位接口只给 BD-09）时留 0，由
                // fixed_point_items 反算——真机两套坐标都是真值。
                glat: raw
                    .get("glat")
                    .and_then(serde_json::Value::as_f64)
                    .unwrap_or(0.0),
                glon: raw
                    .get("glon")
                    .and_then(serde_json::Value::as_f64)
                    .unwrap_or(0.0),
                // 服务端说哪个是固定打卡点就是哪个，别按排序猜。
                // 缺失时按 0（普通点）处理：`isFixed=1` 会让 App 换一种样式渲染，
                // 猜成固定点比漏一个固定点更容易看出异常。
                is_fixed: raw
                    .get("isFixed")
                    .and_then(serde_json::Value::as_i64)
                    .unwrap_or(0),
            }
        })
        .collect();

    // 服务端的 reasonList 里「必经点位」和「普通点位」是分开判的，普通点还要
    // 「至少通过 2 个」（实测某校第 2 条规则）。点位数由服务端下发，我们改不了，
    // 但如果只给到 1 个普通点，这条无论如何都判不达标——提前说一声，别白跑。
    {
        let normal = fixed.iter().filter(|f| f.is_fixed == 0).count();
        let must = fixed.len() - normal;
        log(&format!(
            "[points] 点位构成：{must} 个必经 + {normal} 个普通"
        ));
        if !fixed.is_empty() && normal < 2 {
            log(&format!(
                "! [points] 本场只有 {normal} 个普通点位，服务端规则要求「至少通过 2 个普通点位」——\n    这条大概率判不达标，换一天或换个跑法再看"
            ));
        }
    }

    let probe_sub = crate::api::submit::build(&probe, &track_points, &fixed, &sim)?;
    let view = crate::api::submit::verify_view(&probe_sub.save_record, &probe_sub.points)?;
    log(&format!(
        "√ [verify] 从报文反解：{} 点 / {:.0}m / {}s / {} 步 / {} 个步数桶",
        view.point_count,
        view.total_distance_m,
        view.total_time_sec,
        view.total_steps,
        view.step_buckets.len()
    ));
    let report = inspect_probe(
        &view,
        &pol,
        &cp_tuples,
        &sp,
        p.sample_interval_sec,
        server_now,
        log,
    )?;

    audit_points(&probe_sub, &fixed, log)?;

    let order_seen = log_point_distances(&pt, &view, log);

    warn_point_order(&order_seen, p.stadium_order == StadiumOrder::Spatial, log);

    let point_order: Vec<(usize, i64)> =
        order_seen.iter().map(|&(i, first, _)| (i, first)).collect();

    log(&format!(
        "[耗时] 采样+自检 {:.1}s · 全程 {:.1}s",
        stage_t.elapsed().as_secs_f64(),
        dry_t0.elapsed().as_secs_f64()
    ));

    Ok(RunOutcome {
        policy: pol,
        fence: pick,
        points: pt,
        track_points: track.points.len(),
        actual_length_m: track.actual_length_m,
        total_steps: sim.total_steps,
        avg_cadence: sim.avg_cadence,
        report,
        track: track_points,
        sim,
        start_ms,
        real_length_m: real_len,
        obs_keys: Vec::new(),
        submitted: false,
        record_id: None,
        submission_points: probe_sub.points,
        fixed,
        track_mode,
        stadium_fallback,
        point_order,
    })
}

#[cfg(test)]
mod tests {
    include!("flow_tests_1.rs");
    include!("flow_tests_2.rs");
}

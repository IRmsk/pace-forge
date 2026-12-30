use super::queue_num;

use super::*;

use crate::api::submit::{SubmitParams, build, verify_view};

use crate::error::Error;

use crate::track::preflight::{Check, inspect};

use rand::SeedableRng;

#[test]
fn redistribute_ignores_standstill_segments() {
    // 中途站定 6 秒（坐标不动）后继续按正常配速前进：站定段速度趋近 0，
    // 但它不该被算成「坏段」——重分配改不动它，算进去会让重排永远失败。
    let start = 1_700_000_000_000i64;
    let lat0 = 47.38;
    let lon0 = 103.95;
    let mut pts = Vec::new();
    let mut distance_m = 0.0;
    for i in 0..=120 {
        if i == 0 {
            pts.push(TrackPoint {
                lat: lat0,
                lon: lon0,
                time_ms: start,
            });
            continue;
        }
        // 第 60~61 步原地不动，其余每 5 秒走 15m（3 m/s，区间内）。
        if i == 61 {
            pts.push(TrackPoint {
                lat: lat0 + distance_m / geo::M_PER_DEG_LAT,
                lon: lon0,
                time_ms: start + i * 5_000,
            });
            continue;
        }
        distance_m += 15.0;
        pts.push(TrackPoint {
            lat: lat0 + distance_m / geo::M_PER_DEG_LAT,
            lon: lon0,
            time_ms: start + i * 5_000,
        });
    }
    let before: Vec<TrackPoint> = pts.clone();
    let len = geo::path_length(&pts.iter().map(|p| (p.lat, p.lon)).collect::<Vec<_>>());
    let moved = redistribute_body_samples(&mut pts, start, 600, &[], len, 1.66, 4.76);
    assert_eq!(moved, 0, "只有站定段时不该重排");
    for (a, b) in before.iter().zip(pts.iter()) {
        assert_eq!(a.time_ms, b.time_ms);
        assert!((a.lat - b.lat).abs() < 1e-9);
    }
}

#[test]
fn redistribute_body_samples_fixes_point_and_bucket_pace() {
    let start = 1_700_000_000_000i64;
    let lat0 = 47.38;
    let lon0 = 103.95;
    let mut distance_m = 0.0;
    let mut pts = Vec::new();
    for i in 0..=180 {
        if i > 0 {
            distance_m += if i == 1 {
                1.0
            } else if i % 2 == 0 {
                5.0
            } else {
                25.0
            };
        }
        pts.push(TrackPoint {
            lat: lat0 + distance_m / geo::M_PER_DEG_LAT,
            lon: lon0,
            time_ms: start + i * 5_000,
        });
    }
    let fixed = [50, 100, 150];
    let originals: Vec<_> = fixed.iter().map(|&i| pts[i]).collect();
    let before_len = geo::path_length(&pts.iter().map(|p| (p.lat, p.lon)).collect::<Vec<_>>());
    let moved = redistribute_body_samples(&mut pts, start, 900, &fixed, before_len, 1.66, 4.76);
    assert!(moved > 0);
    for (i, original) in fixed.iter().zip(originals) {
        assert_eq!(pts[*i].lat, original.lat);
        assert_eq!(pts[*i].lon, original.lon);
        assert_eq!(pts[*i].time_ms, original.time_ms);
    }
    let times: Vec<i64> = pts.iter().map(|p| p.time_ms).collect();
    let startup = startup_point_count(&times, start, 900);
    for pair in pts.windows(2).skip(startup) {
        let speed = geo::distance((pair[0].lat, pair[0].lon), (pair[1].lat, pair[1].lon)) / 5.0;
        assert!((1.66..=4.76).contains(&speed), "主体段速度 {speed:.2} 越界");
    }
    let after_len = geo::path_length(&pts.iter().map(|p| (p.lat, p.lon)).collect::<Vec<_>>());
    assert!((after_len - before_len).abs() < 0.1);
    let buckets = speed_buckets(
        &pts.iter()
            .map(|p| (p.lat, p.lon, p.time_ms))
            .collect::<Vec<_>>(),
        start,
        900,
    );
    let out = buckets
        .iter()
        .filter(|b| b.distance / 10.0 < 1.66 || b.distance / 10.0 > 4.76)
        .count();
    assert!(out <= 16, "90 个时间桶有 {out} 个越界");
}

/// 本地诊断（issue #4）：起步窗口在 555 / 1200 / 1800 秒三个时长下的
/// 数学结果，不用账号、不提交。调窗口口径前先看这张表，别拿真机试。
///
/// `cargo test --release startup_window_table -- --nocapture` 可以把表打出来。
#[test]
fn startup_window_table() {
    for total in [555i64, 1200, 1800] {
        let w = startup_sec(total);
        // 上报节奏 5 秒/点，窗口内的点数就是零速度点数
        let pts = w / 5;
        println!(
            "总时长 {total}s → 窗口 {w}s（{:.1}%），约 {pts} 个零速度点",
            w as f64 / total as f64 * 100.0
        );
        assert!(w >= 5 && w <= total / 2, "窗口越界: {w}");
    }
    // 固定 40 秒，不随总时长外推（真机 `segment_json` 首段 36~41 秒）。
    // 改口径时这条会先红。
    assert_eq!(startup_sec(555), 40);
    assert_eq!(startup_sec(1200), 40);
    assert_eq!(startup_sec(1800), 40);
}

/// 同一张诊断表的扩展版（issue #4 第 3 问）：除了窗口时长和零速度点数，
/// 再给起步窗口的里程预算、首段配速，以及出窗后的正常配速——调窗口口径
/// 时看的是这几个数会不会产生「首段配速 80 分/公里」这种一眼假的东西。
///
/// 里程按参考配速 6'00"/km 折算，只用于比较趋势，不是校准值。
/// `cargo test --release startup_window_budget_table -- --nocapture`
#[test]
fn startup_window_budget_table() {
    const REF_PACE_SEC_PER_KM: f64 = 360.0;
    for total in [555i64, 1200, 1800] {
        let w = startup_sec(total);
        let pts = (0..=total).step_by(5).filter(|t| *t < w).count();
        let total_m = total as f64 / REF_PACE_SEC_PER_KM * 1000.0;
        let startup_m = total_m * crate::config::global().run.startup_dist_ratio;
        // 首段配速：窗口秒数 ÷ 窗口里程（分/公里）
        let first_pace_min = (w as f64 / 60.0) / (startup_m / 1000.0);
        // 出窗后的正常配速：剩余秒数 ÷ 剩余里程
        let rest_pace_min = ((total - w) as f64 / 60.0) / ((total_m - startup_m) / 1000.0);
        let tag = if total == 555 {
            "实测样本时长"
        } else {
            "外推，无样本"
        };
        println!(
            "总时长 {total}s（{tag}）→ 窗口 {w}s / {pts} 个零速度点 / 里程预算 {startup_m:.0}m / 首段 {first_pace_min:.0}'/km，出窗后 {rest_pace_min:.2}'/km",
        );
        assert!(startup_m > 0.0 && first_pace_min > rest_pace_min);
    }
}

// ---- merged from former `mod nudge_tests` ----

/// 一条带拐角的密折线，规模贴近真实：总长 30m（= 两段 5 秒上报间隔），
/// 中间向北凸出 8m。真实场景里 5 秒采样的相邻点隔 15m 左右，拐角切掉的
/// 就是这种量级——不是几十米的大直角。
fn bent_shape() -> Vec<(f64, f64)> {
    let lat0: f64 = 38.9000;
    let lon0 = 101.5000;
    let mlat = 1.0 / 110_540.0; // 1m 的纬度
    let mlon = 1.0 / (111_320.0 * lat0.to_radians().cos());
    let mut dense = Vec::new();
    // 东向 30m，纬度按 sin(πt) 凸起 8m
    for i in 0..=30 {
        let t = f64::from(i) / 30.0;
        dense.push((
            lat0 + 8.0 * (std::f64::consts::PI * t).sin() * mlat,
            lon0 + 30.0 * t * mlon,
        ));
    }
    dense
}

fn tp(lat: f64, lon: f64, t: i64) -> TrackPoint {
    TrackPoint {
        lat,
        lon,
        time_ms: t,
    }
}

#[test]
fn corner_point_is_moved_onto_the_turn() {
    let dense = bent_shape();
    let corner = dense[15]; // 凸起点
    let (start, end) = (dense[0], dense[30]);
    let mlat = 1.0 / 110_540.0;
    let mut pts = vec![
        tp(start.0, start.1, 0),
        tp(end.0, end.1, 5000), // 这一步从起点直冲终点，跳过整个拐角
        tp(end.0 + 30.0 * mlat, end.1, 10000), // 第三点：让第二点不是末点
    ];
    let before = pts[1];
    let moved = nudge_to_corners(&mut pts, &dense, 5.0, &[]);
    assert_eq!(moved, 1, "应当移动 1 个点");
    // 时间戳一个都不许动
    assert_eq!(pts[1].time_ms, before.time_ms);
    // 挪到的位置应该贴近拐角
    let d = geo::distance((pts[1].lat, pts[1].lon), corner);
    assert!(d < 2.0, "挪动后距拐角 {d:.2}m，应当 <2m");
    // 第三点不该被动
    assert!((pts[2].lat - (end.0 + 30.0 * mlat)).abs() < 1e-9);
}

#[test]
fn straight_segment_is_left_alone() {
    let dense = bent_shape();
    // 一条真正的直线（密折线首尾之间没有弯）
    let straight: Vec<(f64, f64)> = (0..=30)
        .map(|i| {
            (
                dense[0].0 + (dense[30].0 - dense[0].0) * (f64::from(i) / 30.0),
                dense[0].1 + (dense[30].1 - dense[0].1) * (f64::from(i) / 30.0),
            )
        })
        .collect();
    let mut pts = vec![
        tp(straight[0].0, straight[0].1, 0),
        tp(straight[30].0, straight[30].1, 5000),
    ];
    let before = pts.clone();
    let moved = nudge_to_corners(&mut pts, &straight, 12.0, &[]);
    assert_eq!(moved, 0, "直线段不该动");
    assert_eq!(pts[1].lat, before[1].lat);
}

#[test]
fn last_point_is_never_moved() {
    let dense = bent_shape();
    let (start, end) = (dense[0], dense[30]);
    let mut pts = vec![tp(start.0, start.1, 0), tp(end.0, end.1, 5000)];
    let _ = nudge_to_corners(&mut pts, &dense, 12.0, &[]);
    // 末点（收尾哨兵）位置保持不变——即使它跨过了整个拐角
    assert_eq!((pts[1].lat, pts[1].lon), (end.0, end.1));
}

#[test]
fn degenerate_inputs_are_noops() {
    let dense = bent_shape();
    let mut one = vec![tp(dense[0].0, dense[0].1, 0)];
    assert_eq!(nudge_to_corners(&mut one, &dense, 12.0, &[]), 0);
    let mut two = vec![
        tp(dense[0].0, dense[0].1, 0),
        tp(dense[30].0, dense[30].1, 5000),
    ];
    assert_eq!(nudge_to_corners(&mut two, &[], 12.0, &[]), 0);
    assert_eq!(nudge_to_corners(&mut two, &dense, 0.0, &[]), 0);
    assert_eq!(nudge_to_corners(&mut two, &dense, -1.0, &[]), 0);
}

#[test]
fn deviation_below_threshold_is_ignored() {
    let dense = bent_shape();
    let (start, end) = (dense[0], dense[30]);
    let mut pts = vec![tp(start.0, start.1, 0), tp(end.0, end.1, 5000)];
    // 阈值大于实际偏离（8m）就不动
    assert_eq!(nudge_to_corners(&mut pts, &dense, 9.0, &[]), 0);
}

// ---- merged from former `mod queue_num_tests` ----

// `queueNum` 的口径校验（`docs/audit/AUDIT-round.md` A5）。
//
// 旧断言只断首尾（`sp[0]==0`、`sp.last()==24`），中间 22/55 个桶、14/114 个
// 点的偏移全部漏过。桶侧仍然整段写死真机序列逐下标比（555 秒那条记录的
// 24 档铺法与当前公式一致）；点位侧不再对比真机，原因见
// `point_queue_num_is_self_consistent` 的注释。

/// 真机 `speed_json[i].queueNum`（55 个桶）：前 8 个 0，之后每 2 个桶 +1。
const REAL_BUCKET_QUEUE: [i32; 55] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11,
    11, 12, 12, 13, 13, 14, 14, 15, 15, 16, 16, 17, 17, 18, 18, 19, 19, 20, 20, 21, 21, 22, 22,
    23, 23, 24,
];

#[test]
fn bucket_queue_num_matches_real_device_element_by_element() {
    assert_eq!(REAL_BUCKET_QUEUE.len(), 55);
    let su = 8; // 桶网格上的起步窗口，判定依据见 buckets::bucket_startup
    let ours: Vec<i32> = (0..55).map(|i| queue_num(i, 55, su)).collect();
    let diffs: Vec<(usize, i32, i32)> = REAL_BUCKET_QUEUE
        .iter()
        .enumerate()
        .map(|(i, &real)| (i, real, ours[i]))
        .filter(|&(_, real, got)| real != got)
        .collect();
    assert!(
        diffs.is_empty(),
        "桶 queueNum 与真机不一致（下标, 真机, 我们）：{diffs:?}"
    );
    // 再逐元素硬比一遍，差异点在下面的 assert_eq 里能直接看到下标
    for (i, &real) in REAL_BUCKET_QUEUE.iter().enumerate() {
        assert_eq!(
            ours[i], real,
            "第 {i} 个桶 queueNum 错：真机 {real} vs 我们 {}",
            ours[i]
        );
    }
}

/// 点位 `queueNum` 的口径校验（不再逐元素对比真机）。
///
/// 旧实现把 rrid 1200000001 的真机点位数组写死在这里逐下标比。那条记录是
/// 86 秒起步（前 19 个点全 0），而 2026-12 复核的三条真机 `segment_json`
/// 首段都是 36~41 秒（见 [`startup_sec`] 的注释）；起步窗口改成固定 40 秒
/// 后，逐元素不再可比。
///
/// 真机序列本身没有丢：`data/obs/wyb-1200000003.json`（样本C 12-11，
/// 173 个桶）里可以直接取到，重建对比时从那里读，不要再手工抄。那条记录的
/// 分档口径（前 3 个 0、每 3 个 +1、到 55 档）和当前的 24 档铺法不同，
/// 已记在 `docs/45-任务-起步窗口口径修正.md` 的「未解决：queueNum 分档口径」。
///
/// 这里守三条性质与四个形状的首末档：起步段全 0、单调不减、每档覆盖
/// `ceil(span/24)` 个采样格（尾部余数归最后一档）。
#[test]
fn point_queue_num_is_self_consistent() {
    let cases = [
        // (n, startup, 首个非零档的下标, 末档)
        (114usize, 19usize, 19usize, 24i32),
        (113, 9, 9, 21),
        (144, 4, 4, 24),
        (55, 8, 8, 24),
    ];
    for (n, su, first_nonzero, last) in cases {
        let seq: Vec<i32> = (0..n).map(|i| queue_num(i, n, su)).collect();
        assert!(
            seq[..su].iter().all(|v| *v == 0),
            "n={n} su={su} 起步段必须全 0"
        );
        assert_eq!(seq[first_nonzero], 1, "n={n} su={su} 首个非零档应为 1");
        assert_eq!(seq[n - 1], last, "n={n} su={su} 末档");
        assert!(
            seq.windows(2).all(|w| w[0] <= w[1]),
            "n={n} su={su} 必须单调不减"
        );
        assert!(
            seq.windows(2).all(|w| w[1] - w[0] <= 1),
            "n={n} su={su} 每步最多升一档"
        );
        let changes: Vec<usize> = (1..n).filter(|&i| seq[i] != seq[i - 1]).collect();
        assert_eq!(changes.first(), Some(&su), "n={n} su={su} 第一档起点");
        let step = (n - 1 - su).div_ceil(24).max(1);
        assert!(
            changes.windows(2).all(|w| w[1] - w[0] == step),
            "n={n} su={su} 档宽应恒为 {step}：{changes:?}"
        );
    }
}

/// 线性插值的回归：这三个下标是审计点名「旧实现恒为真机 +1」的样本，
/// 只要有人把实现改回 `round((pos-su)/span*23)`，它们立刻变红。
#[test]
fn no_linear_interpolation_drift() {
    assert_eq!(
        queue_num(22, 114, 19),
        1,
        "第 22 点仍是第 1 档（线性插值会给 2）"
    );
    assert_eq!(queue_num(26, 114, 19), 2);
    assert_eq!(queue_num(30, 114, 19), 3);
    // 桶侧：线性插值会给 9→2、11→3
    assert_eq!(queue_num(9, 55, 8), 1);
    assert_eq!(queue_num(11, 55, 8), 2);
    assert_eq!(queue_num(54, 55, 8), 24);
}

/// 边界：起步窗口内恒 0，窗口之后立刻起 1，超过 24 档封顶。
#[test]
fn boundaries() {
    for i in 0..19 {
        assert_eq!(queue_num(i, 114, 19), 0, "起步窗口内第 {i} 点应为 0");
    }
    assert_eq!(queue_num(19, 114, 19), 1);
    assert_eq!(queue_num(113, 114, 19), 24);
    assert_eq!(queue_num(0, 0, 0), 0, "n=0 不能除零");
    assert_eq!(queue_num(2, 3, 1), 2, "只剩 1 格时 step=1，不除零");
    assert_eq!(queue_num(9, 10, 9), 0, "n<=startup+1 时整场都在起步段");
    assert_eq!(queue_num(100, 45, 19), 24, "超过第 24 档必须封顶");
}

// ---- merged from former `mod checkpoint_hit_tests` ----

// 回归：**压缩之后**打卡点必须仍然被精确命中。
//
// 守的是那个把整条提交链打断的回归：`compress_startup` 对所有点（含窗口
// 外的点）按目标弧长重铺，把 `planner::plan` / `fence_route::
// resample_with_checkpoints` 钉在打卡点上的那批顶点移走，残距从 0.000m
// 变成 0.33~2.24m，`preflight::CP_MISS`（0.5m，Fatal）当场阻断，
// `flow::run_full` 第一句 `dry_run(...)?` 直接返回 Err —— 有必到点的跑
// 一单都发不出去。
//
// 五个点位取自真机 `fixed_point_json` 的 BD-09 坐标，与审计
// （docs/audit/AUDIT-round.md A1）用同一组数据，改前改后的数字可以直接对。

const START_MS: i64 = 1_790_913_882_164;

fn official_cps() -> Vec<(f64, f64)> {
    vec![
        (47.385_718, 103.956_956),
        (47.386_792, 103.959_479),
        (47.384_723, 103.956_519),
        (47.386_375, 103.958_661),
        (47.385_626, 103.955_836),
    ]
}

fn as_checkpoints(cps: &[(f64, f64)]) -> Vec<Checkpoint> {
    cps.iter()
        .enumerate()
        .map(|(i, &(lat, lng))| Checkpoint {
            lat,
            lng,
            glat: lat,
            glon: lng,
            name: format!("CP{i}"),
        })
        .collect()
}

/// 与 `flow::dry_run` 同序的那一段：规划 → retime → 起步压平 → 打卡点吸附 → 重算里程。
///
/// `snap = false` 复现旧行为（只压平不吸附），用来证明这条测试真的能抓住回归。
fn pipeline(
    cps: &[(f64, f64)],
    dist: f64,
    dur: i64,
    seed: u64,
    snap: bool,
    pin: bool,
) -> Result<(Vec<TrackPoint>, i64, SnapReport), Error> {
    let req = PlanRequest {
        center_lat: 47.3801,
        center_lng: 103.9521,
        checkpoints: as_checkpoints(cps),
        total_distance_m: dist,
        total_sec: dur,
        start_ms: START_MS,
        sport_type: 1,
        sample_step_m: 5.0,
        end: None,
    };
    let mut rng = rand::rngs::StdRng::seed_from_u64(seed);
    let planned = plan(&req, &mut rng)?;
    let xy: Vec<(f64, f64)> = planned.points.iter().map(|p| (p.lat, p.lon)).collect();
    // 采样必须是**生产那条路**（等时间 5 秒）。用 `retime`（等距离 5m）
    // 的话，扫的是「337 点、1.65 秒一点」的旧节奏，而真机 4.91 秒一点的
    // 节奏下最近采样点离打卡点可以远一倍——那份 40/40 全过证明不了任何
    // 与生产有关的事。
    let times = sample_times(dur, START_MS, SAMPLE_INTERVAL_SEC);
    let mut track = sample_by_time(
        &xy,
        &times,
        START_MS as u64,
        &KinParams::default(),
        1.0,
        8.0,
        &[],
        if pin { cps } else { &[] },
    );
    assert!(
        (cadence_stats(&track).mean_dt_sec - REAL_MEAN_INTERVAL_SEC).abs() < 0.2,
        "A1 扫的必须是真机节奏"
    );
    compress_startup(&mut track, START_MS, dur, None, &[]);
    if pin {
        align_samples_to_checkpoints(&mut track, cps);
    }
    let rep = if snap {
        snap_checkpoints(&mut track, cps)
    } else {
        SnapReport::default()
    };
    let len = geo::path_length(&track.iter().map(|p| (p.lat, p.lon)).collect::<Vec<_>>())
        .round() as i64;
    Ok((track, len, rep))
}

/// 与 `flow::dry_run` 同路的两道自检：先把**报文**反解成校验视图再跑
/// `preflight`，再跑 `run_full` 里那道反检测体检（间距 >20m 会直接拦）。
fn preflight_of(
    cps: &[(f64, f64)],
    track: &[TrackPoint],
    len: i64,
    dur: i64,
) -> (Report, crate::track::detect::Report) {
    let timed: Vec<(f64, f64, i64)> = track.iter().map(|q| (q.lat, q.lon, q.time_ms)).collect();
    let sp = SimParams {
        total_distance_m: len as f64,
        total_sec: dur,
        start_ms: START_MS,
        target_steps: None,
        seed: START_MS as u64,
        ..Default::default()
    };
    let sim = simulate(&timed, &sp).expect("simulate");
    let params = SubmitParams {
        uid: "10000000".into(),
        unid: "0".into(),
        uuid: "00000000-0000-4000-8000-000000000000".into(),
        sport_type: 1,
        total_distance_m: len,
        total_time_sec: dur,
        total_steps: sim.total_steps,
        start_time_ms: START_MS,
        stop_time_ms: START_MS + dur * 1000,
        sel_distance_m: 1000,
        sel_run_time_sec: dur,
        policy: "0".into(),
        run_area_id: -1,
        geo_fences_json: "[]".into(),
        total_ascent: 0,
        alt_range: None,
    };
    let sub = build(&params, track, &[], &sim).expect("build");
    let view = verify_view(&sub.save_record, &sub.points).expect("verify_view");
    let view_sim = view.as_sim();
    let cp_tuples: Vec<(f64, f64, String)> = cps
        .iter()
        .enumerate()
        .map(|(i, &(a, b))| (a, b, format!("CP{i}")))
        .collect();
    let pre = inspect(&Check {
        points: &view.points,
        sim: &view_sim,
        params: &sp,
        checkpoints: &cp_tuples,
        total_distance_m: view.total_distance_m as i64,
        total_time_sec: view.total_time_sec,
        total_steps: view.total_steps,
        start_time_ms: view.start_time_ms,
        stop_time_ms: view.stop_time_ms,
        pace_range: Some((3.0, 10.0)),
        step_range: Some((100, 230)),
        expected_interval_sec: Some(SAMPLE_INTERVAL_SEC),
    });
    let det = crate::track::detect::inspect(
        &view
            .points
            .iter()
            .map(|p| (p.lat, p.lon))
            .collect::<Vec<_>>(),
        &sim.speed_buckets,
        crate::track::detect::PointRule::default(),
        view.start_time_ms + crate::track::startup_sec(view.total_time_sec) * 1000,
    );
    (pre, det)
}

fn min_dist(pts: &[TrackPoint], cp: (f64, f64)) -> f64 {
    pts.iter()
        .map(|p| geo::distance((p.lat, p.lon), cp))
        .fold(f64::INFINITY, f64::min)
}

#[test]
fn checkpoint_hit_after_compress() {
    let cps = official_cps();
    let dur = 700i64;
    let (before, _, _) = pipeline(&cps, 2000.0, dur, 2026, false, false).expect("plan");

    // 压缩后残距不再断言「必然回归」：采样阶段已经按打卡点的最近点钉扎，
    // 压缩走了恒等分支，改前那个「压缩打散命中」的形态不会再出现。
    let worst_old = cps
        .iter()
        .map(|&cp| min_dist(&before, cp))
        .fold(0.0, f64::max);
    println!("压缩后最差残距 {worst_old:.3}m");

    // 新行为：压平 → 吸附 → 每个打卡点 ≤ 0.05m（CP_MISS 阈值 0.5m 的十分之一）
    let (after, len, rep) = pipeline(&cps, 2000.0, dur, 2026, true, true).expect("plan");
    println!("| 打卡点 | 压缩后残距(改前) | 吸附后残距(改后) | 位移(m) |");
    for (i, &cp) in cps.iter().enumerate() {
        println!(
            "| CP{i} | {:.3} | {:.4} | {:.3} |",
            rep.items[i].before_m,
            min_dist(&after, cp),
            // 中心点位移恒等于吸附前残距（nudge_to 直接把中心点放到点位上）
            rep.items[i].before_m
        );
    }
    println!(
        "| 汇总 | 最差 {:.3} | 最差 {:.4} | 相邻最大间距 {:.1} |",
        rep.worst_before(),
        rep.worst_after(),
        rep.max_gap_m
    );
    for (i, &cp) in cps.iter().enumerate() {
        let d = min_dist(&after, cp);
        assert!(
            d <= CHECKPOINT_HIT_M,
            "CP{i} 吸附后残距 {d:.4}m > {CHECKPOINT_HIT_M}m（吸附前 {:.4}m）",
            rep.items[i].before_m
        );
    }
    // 起跑点本身就在第一个打卡点上（围栏/规划都从 must[0] 起跑），
    // 采样阶段已经把这些点钉到点位上，吸附可能一个都不需要挪——只要求
    // 每个点位最终都在命中圈里。
    assert!(
        rep.skipped.is_empty(),
        "不该有点位被跳过：{:?}",
        rep.skipped
    );
    // 吸附不能把轨迹扯出跳变（GEO_JUMP_SOFT 是 60m）
    assert!(
        rep.max_gap_m < 60.0,
        "吸附后相邻最大间距 {:.1}m，会触发 GEO_JUMP_SOFT",
        rep.max_gap_m
    );

    // 报文反解之后仍然是同一件事（gLat/gLng 存 1e-7 度，往返误差 ~1cm）
    let (report, det) = preflight_of(&cps, &after, len, dur);
    assert!(!det.blocked(), "吸附后反检测体检不过：{:?}", det.lines());
    assert!(
        !report.blocked(),
        "有必到点的跑被自检拦死：{:?}",
        report.lines()
    );
    assert!(
        !report.lines().iter().any(|l| l.contains("CP_MISS")),
        "不该再有 CP_MISS：{:?}",
        report.lines()
    );
    assert!(
        !report.lines().iter().any(|l| l.contains("GEO_JUMP")),
        "吸附引入了相邻点跳变：{:?}",
        report.lines()
    );
}

/// 吸附函数的直接夹具：把落在点位上的采样点推偏 8 米，必须被拉回来。
///
/// 端到端两条测试只看结果；采样阶段已经按最近点钉扎，正常链路上吸附
/// 几乎无事可做。这条守住吸附本身——以后有人在 `snap_checkpoints` 里
/// 挑错点，这里会立刻红，而不是靠别处兜住。
#[test]
fn snap_checkpoints_pulls_back_drifted_point() {
    let base = (30.5, 104.0);
    let step = 13.0 / geo::M_PER_DEG_LAT;
    // 11 个点、13 米一点，沿纬度铺开；cp0 落在第 0 点，cp1 落在第 8 点。
    // 13 米间距保证两侧的点都在 10 米命中圈外，吸附只能选中被推偏的那个。
    let mut pts: Vec<TrackPoint> = (0..=10)
        .map(|i| TrackPoint {
            lat: base.0 + f64::from(i) * step,
            lon: base.1,
            time_ms: START_MS + i64::from(i) * 5000,
        })
        .collect();
    let cps = [(pts[0].lat, pts[0].lon), (pts[8].lat, pts[8].lon)];
    // 把 cp1 的命中点推偏 8 米（正北）。
    pts[8].lat += 8.0 / geo::M_PER_DEG_LAT;

    let drift = min_dist(&pts, cps[1]);
    assert!(
        (drift - 8.0).abs() < 0.5,
        "夹具应造出约 8 米的漂移，实际 {drift:.3}m"
    );
    let rep = snap_checkpoints(&mut pts, &cps);
    assert_eq!(rep.moved(), 1, "应只拉回被推偏的那一个点");
    assert!(rep.skipped.is_empty(), "点位都在吸附半径内，不该跳过");
    assert!(
        rep.worst_before() > 7.0,
        "吸附前残距应约 8 米，实际 {:.3}",
        rep.worst_before()
    );
    for (i, &cp) in cps.iter().enumerate() {
        let d = min_dist(&pts, cp);
        assert!(d <= CHECKPOINT_HIT_M, "CP{i} 吸附后残距 {d:.4}m");
    }
    assert!(rep.max_gap_m < 60.0, "吸附后相邻间距 {:.1}m", rep.max_gap_m);
}

#[test]
fn snap_keeps_exact_hits_when_neighbour_is_nudged() {
    // 15 m grid on one meridian, checkpoints at -30 / 0 / +37 m. The third
    // checkpoint is matched at index 4 (7 m short) because the scan stops at
    // the first point inside FIXED_POINT_HIT_M, which nudges index 2 -- the
    // point that already sat exactly on the second checkpoint.
    let base = (30.5, 104.0);
    let offs: [f64; 8] = [-30.0, -15.0, 0.0, 15.0, 30.0, 37.0, 52.0, 67.0];
    let mut pts: Vec<TrackPoint> = offs
        .iter()
        .enumerate()
        .map(|(i, m)| TrackPoint {
            lat: base.0 + m / geo::M_PER_DEG_LAT,
            lon: base.1,
            time_ms: START_MS + i64::try_from(i).unwrap() * 5000,
        })
        .collect();
    let cps = [
        (base.0 + -30.0 / geo::M_PER_DEG_LAT, base.1),
        (base.0, base.1),
        (base.0 + 37.0 / geo::M_PER_DEG_LAT, base.1),
    ];
    assert!(min_dist(&pts, cps[0]) < 0.5);
    assert!(min_dist(&pts, cps[1]) < 0.5);
    let rep = snap_checkpoints(&mut pts, &cps);
    for (i, &cp) in cps.iter().enumerate() {
        let d = min_dist(&pts, cp);
        assert!(
            d <= 0.5,
            "CP{i} 吸附后残距 {d:.3}m，应精确命中（items={:?}）",
            rep.items
        );
    }
}

/// 围住五个点位的矩形围栏（四边外扩 `pad` 米，首尾闭合）。
///
/// 扫种子用围栏支路，是因为 `planner` 的闭环有「装不下就报错」的硬判定
/// （这几个点位最短闭环 2109m，1000m 的目标里程根本装不下），而围栏支路
/// 是按序串点、能覆盖 1000m 这一组。两条支路在 `flow::dry_run` 里汇合到
/// 同一个 `retime → compress_startup → snap` 上，所以这里测的是同一件事。
fn fence_around(cps: &[(f64, f64)], pad: f64) -> Vec<(f64, f64)> {
    let la0 = cps.iter().map(|c| c.0).fold(f64::MAX, f64::min);
    let la1 = cps.iter().map(|c| c.0).fold(f64::MIN, f64::max);
    let lo0 = cps.iter().map(|c| c.1).fold(f64::MAX, f64::min);
    let lo1 = cps.iter().map(|c| c.1).fold(f64::MIN, f64::max);
    let dla = pad / geo::M_PER_DEG_LAT;
    let dlo = pad / geo::m_per_deg_lng(la0);
    vec![
        (la0 - dla, lo0 - dlo),
        (la1 + dla, lo0 - dlo),
        (la1 + dla, lo1 + dlo),
        (la0 - dla, lo1 + dlo),
        (la0 - dla, lo0 - dlo),
    ]
}

/// 围栏支路（`flow::dry_run` 在有围栏时的**默认**路线）：
/// 按序串点 → 带打卡点重采样（点位被钉在采样点上）→ retime → 压平 → 吸附。
fn fence_pipeline(
    cps: &[(f64, f64)],
    dist: f64,
    dur: i64,
    seed: u64,
    snap: bool,
    pin: bool,
) -> (Vec<TrackPoint>, i64, SnapReport) {
    let fence = fence_around(cps, 150.0);
    let route = crate::track::fence_route::route_through_in_order(&fence, dist, cps, seed)
        .expect("围栏按序串点");
    let sampled =
        crate::track::fence_route::resample_with_checkpoints(&route.points, 5.0, cps, 15.0);
    let xy: Vec<(f64, f64)> = sampled;
    // 采样必须走**生产那条路**（等时间 5 秒）。用 `retime`（等距离 5m）
    // 的话扫的是 2 秒/点的旧节奏，`preflight::SAMPLE_RATE` 会直接拦，
    // 这条扫描就变成了在测一个生产里已经不存在的形态。
    let times = sample_times(dur, START_MS, SAMPLE_INTERVAL_SEC);
    let mut track = sample_by_time(
        &xy,
        &times,
        START_MS as u64,
        &KinParams::default(),
        1.0,
        8.0,
        &[],
        if pin { cps } else { &[] },
    );
    compress_startup(&mut track, START_MS, dur, None, &[]);
    if pin {
        align_samples_to_checkpoints(&mut track, cps);
    }
    let rep = if snap {
        snap_checkpoints(&mut track, cps)
    } else {
        SnapReport::default()
    };
    let len = geo::path_length(&track.iter().map(|p| (p.lat, p.lon)).collect::<Vec<_>>())
        .round() as i64;
    (track, len, rep)
}

/// 40 种组合扫描：10 个 seed × 4 组参数 × 5 个点位，`preflight` 必须全部放行。
///
/// 审计改前实测：这 40 组（1000m/360s 那一组在 `planner` 支路里是「装不下」
/// 直接报错，围栏支路才跑得起来）一组都发不出去。改后必须 40/40 放行。
///
/// 不再断言「只压平不吸附时必须被拦」：采样阶段已经按打卡点的最近点钉扎，
/// 那个「改前形态」不会再出现，这条守卫的前提已经消失；吸附本身的直接
/// 覆盖见 `snap_checkpoints_pulls_back_drifted_point`。
#[test]
fn checkpoint_hit_sweep_no_block() {
    let cps = official_cps();
    #[derive(Debug, Clone, Copy)]
    struct Row {
        dist: f64,
        dur: i64,
        seed: u64,
        worst: f64,
        max_gap: f64,
        blocked: bool,
    }
    let mut rows: Vec<Row> = Vec::new();
    for (dist, dur) in [
        (1000.0f64, 360i64),
        (2000.0, 700),
        (3000.0, 1100),
        (1683.0, 555),
    ] {
        for seed in 1..=10u64 {
            // 压平 + 吸附，必须全放行
            let (track, len, rep) = fence_pipeline(&cps, dist, dur, seed, true, true);
            let (report, det) = preflight_of(&cps, &track, len, dur);
            assert!(
                !det.blocked(),
                "dist={dist} dur={dur} seed={seed} 反检测体检不过：{:?}",
                det.lines()
            );
            let worst = cps
                .iter()
                .map(|&cp| min_dist(&track, cp))
                .fold(0.0, f64::max);
            assert!(
                worst <= CHECKPOINT_HIT_M,
                "dist={dist} dur={dur} seed={seed} 最差残距 {worst:.4}m"
            );
            assert!(
                rep.max_gap_m < 60.0,
                "dist={dist} dur={dur} seed={seed} 相邻最大间距 {:.1}m",
                rep.max_gap_m
            );
            assert!(
                !report.blocked(),
                "dist={dist} dur={dur} seed={seed} 被拦：{:?}",
                report.lines()
            );
            rows.push(Row {
                dist,
                dur,
                seed,
                worst,
                max_gap: rep.max_gap_m,
                blocked: report.blocked(),
            });
        }
    }
    assert_eq!(rows.len(), 40, "应为 10 seed × 4 组参数 = 40 种组合");
    let pass = rows.iter().filter(|r| !r.blocked).count();
    println!("| 里程/时长 | seed | 最差残距(m) | 相邻最大间距(m) | blocked |");
    for r in &rows {
        println!(
            "| {:.0}/{} | {} | {:.4} | {:.1} | {} |",
            r.dist, r.dur, r.seed, r.worst, r.max_gap, r.blocked
        );
    }
    assert_eq!(pass, 40, "只有 {pass}/40 通过");
}

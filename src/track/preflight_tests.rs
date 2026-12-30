use super::*;
use crate::track::{Checkpoint, PlanRequest, plan, simulate};

fn sample() -> (Vec<TrackPoint>, SimResult, SimParams) {
    let req = PlanRequest {
        center_lat: 30.5,
        center_lng: 104.0,
        checkpoints: vec![
            Checkpoint {
                lat: 30.5008,
                lng: 104.0008,
                glat: 30.5008,
                glon: 104.0008,
                name: "A".into(),
            },
            Checkpoint {
                lat: 30.5008,
                lng: 104.0024,
                glat: 30.5008,
                glon: 104.0024,
                name: "B".into(),
            },
        ],
        total_distance_m: 2000.0,
        total_sec: 720,
        start_ms: 1_730_000_000_000,
        sport_type: 1,
        sample_step_m: 5.0,
        end: None,
    };
    let mut rng = rand::rngs::StdRng::seed_from_u64(1);
    use rand::SeedableRng;
    let t = plan(&req, &mut rng).unwrap();
    let pts: Vec<(f64, f64, i64)> = t.points.iter().map(|p| (p.lat, p.lon, p.time_ms)).collect();
    let sp = SimParams {
        total_distance_m: t.actual_length_m,
        total_sec: 720,
        start_ms: 1_730_000_000_000,
        target_steps: Some(2300),
        seed: 1,
        ..Default::default()
    };
    let sim = simulate(&pts, &sp).unwrap();
    (t.points, sim, sp)
}

/// 策略里没给步频区间时，fallback 必须跟服务端实发口径一致（60~250）。
///
/// 原来 fallback 是 `(100, 230)`，比服务端窄——`step_range` 字段的注释
/// 自己就写着「服务端实发 60~250，拿更窄的假尺子量自己会误拦合法步频」，
/// 结果 `None` 时还在用窄尺子。策略缺字段时，合法步频 70 会被本地自检
/// 拦死，等于自己把好单挡在门外。
#[test]
fn missing_step_range_falls_back_to_server_bounds() {
    let (base, sim, sp) = sample();
    let start = base[0].time_ms;
    // 步频 70：在服务端 60~250 内，在旧的 (100,230) 外
    let sim70 = SimResult {
        avg_cadence: 70.0,
        ..sim.clone()
    };
    let c = Check {
        points: &base,
        sim: &sim70,
        params: &sp,
        checkpoints: &[],
        total_distance_m: 2000,
        total_time_sec: 720,
        total_steps: 2300,
        start_time_ms: start,
        stop_time_ms: start + 720_000,
        pace_range: None,
        step_range: None,
        expected_interval_sec: None,
    };
    let txt = inspect_at(&c, None).lines().join("\n");
    assert!(
        !txt.contains("CADENCE"),
        "步频 70 在服务端口径内，不该被拦：{txt}"
    );
}

/// 逐点 / 桶级配速越界要各出一条提示（服务端可能按点或桶判，不按平均）。
///
/// 把配速区间收到一个和生成轨迹明显不交的窄带，两种口径都应该报警；
/// 同时确认正常数据不会被误报（宁可漏报也不能让自检天天喊狼）。
#[test]
fn point_and_bucket_pace_ranges_are_checked() {
    let (base, sim, sp) = sample();
    let start = base[0].time_ms;
    let mk = |pace: Option<(f64, f64)>, step: Option<(i64, i64)>| Check {
        points: &base,
        sim: &sim,
        params: &sp,
        checkpoints: &[],
        total_distance_m: 2000,
        total_time_sec: 720,
        total_steps: 2300,
        start_time_ms: start,
        stop_time_ms: start + 720_000,
        pace_range: pace,
        step_range: step,
        expected_interval_sec: None,
    };
    // 正常：2km/12min ⇒ 6'00"/km，放在 [4'00", 9'00"] 内不该报
    let ok = inspect_at(&mk(Some((4.0, 9.0)), Some((60, 250))), None)
        .lines()
        .join("\n");
    assert!(
        !ok.contains("PACE_OUT_BODY"),
        "正常区间不该报逐点越界：{ok}"
    );
    assert!(
        !ok.contains("BUCKET_PACE_OUT"),
        "正常区间不该报桶级越界：{ok}"
    );

    // 窄带：整个主体段都在区间外，两种口径都要报
    let bad = inspect_at(&mk(Some((2.0, 3.0)), Some((60, 250))), None)
        .lines()
        .join("\n");
    assert!(bad.contains("PACE_OUT_BODY"), "逐点越界没报：{bad}");
    assert!(bad.contains("BUCKET_PACE_OUT"), "桶级越界没报：{bad}");
}

/// 「记录结束时间不得在服务器未来」必须由 `inspect_at` 真的拦下来。
///
/// 早先自检只比 stop/start、跨度/totalTime，全是同一条时间轴内部的相对
/// 关系，「现在跑」把整条时间窗放到未来也全绿。这条钉住新增的 TIME_FUTURE。
#[test]
fn stop_time_in_server_future_is_fatal() {
    let (base, sim, sp) = sample();
    let start = base[0].time_ms;
    let c = Check {
        points: &base,
        sim: &sim,
        params: &sp,
        checkpoints: &[],
        total_distance_m: sim.actual_length_m.round() as i64,
        total_time_sec: 720,
        total_steps: 2300,
        start_time_ms: start,
        stop_time_ms: start + 720_000,
        pace_range: None,
        step_range: None,
        expected_interval_sec: Some(crate::track::SAMPLE_INTERVAL_SEC),
    };
    // 服务器时间停在「开始时刻」上 → 结束时间晚了整整 720 秒
    let r = inspect_at(&c, Some(start));
    assert!(
        r.issues
            .iter()
            .any(|i| i.code == "TIME_FUTURE" && i.level == Level::Fatal),
        "结束时间在未来必须报 TIME_FUTURE，实际 {:?}",
        r.lines()
    );
    // 不知道服务器当前时间时跳过这一项，其余检查不受影响
    let r2 = inspect(&c);
    assert!(!r2.issues.iter().any(|i| i.code == "TIME_FUTURE"));
    // 结束时刻在过去（服务器现在 = stop + 10s）→ 不报
    let r3 = inspect_at(&c, Some(start + 720_000 + 10_000));
    assert!(!r3.issues.iter().any(|i| i.code == "TIME_FUTURE"));
}

/// 自交只提示、闭环不误报。
///
/// 自由模式两点之间直线穿场会画成「8」字，服务端把这种形状记成
/// `type=0「运动数据有问题」`（见 `docs/notes/SERVER-REVIEW-BASELINE.md`）。
/// 本地先提示一次，比提交后 4~7 天等批判定便宜得多。
#[test]
fn self_crossing_warns_but_closed_lap_does_not() {
    let (base, sim, sp) = sample();
    let start = base[0].time_ms;
    let c = Check {
        points: &base,
        sim: &sim,
        params: &sp,
        checkpoints: &[],
        total_distance_m: sim.actual_length_m.round() as i64,
        total_time_sec: 720,
        total_steps: 2300,
        start_time_ms: start,
        stop_time_ms: start + 720_000,
        pace_range: None,
        step_range: None,
        expected_interval_sec: Some(crate::track::SAMPLE_INTERVAL_SEC),
    };
    // ① 正常闭合跑道：不报
    let r = inspect(&c);
    assert!(
        !r.issues.iter().any(|i| i.code == "TRACK_SELF_CROSSING"),
        "闭合跑道被误报：{:?}",
        r.lines()
    );

    // ② 「8 字」：A→B 斜穿、回来时 C 又斜穿，两条线段内部相交
    let lat0 = 30.5;
    let lon0 = 104.0;
    let to_pt = |i: i64, lat: f64, lon: f64| TrackPoint {
        lat: lat0 + lat,
        lon: lon0 + lon,
        time_ms: start + i * 5_000,
    };
    let figure8 = vec![
        to_pt(0, 0.0, 0.0),
        to_pt(1, 0.001, 0.001),
        to_pt(2, 0.001, 0.0),
        to_pt(3, 0.0, 0.001),
        to_pt(4, 0.0, 0.0),
    ];
    let c = Check {
        points: &figure8,
        ..c
    };
    let r = inspect(&c);
    assert!(
        r.issues
            .iter()
            .any(|i| i.code == "TRACK_SELF_CROSSING" && i.level == Level::Warn),
        "8 字轨迹没报自交：{:?}",
        r.lines()
    );

    // ③ 多圈平行跑道浅角漂移（~6°，即使存在 27m 长段）：真机多圈正常形态，不报自交
    let mlat = crate::track::geo::m_per_deg_lat(lat0);
    let mlng = crate::track::geo::m_per_deg_lng(lat0);
    let xy = |i: i64, x_m: f64, y_m: f64| TrackPoint {
        lat: lat0 + y_m / mlat,
        lon: lon0 + x_m / mlng,
        time_ms: start + i * 5_000,
    };
    let parallel_laps = vec![
        xy(0, 0.0, 0.0),
        xy(1, 27.0, 0.0),
        xy(2, 54.0, 1.5),
        xy(3, 54.0, 30.0),
        xy(4, 0.0, 30.0),
        xy(5, 0.0, 1.5),
        xy(6, 27.0, -1.5),
        xy(7, 54.0, 0.0),
    ];
    let c_par = Check {
        points: &parallel_laps,
        ..c
    };
    let r_par = inspect(&c_par);
    assert!(
        !r_par.issues.iter().any(|i| i.code == "TRACK_SELF_CROSSING"),
        "多圈平行浅角漂移不应报自交：{:?}",
        r_par.lines()
    );

    // ④ 15m 线段垂直穿场（~90°）：捕获自由模式真 8 字穿场
    let short_cross = vec![
        xy(0, 0.0, 0.0),
        xy(1, 16.0, 16.0),
        xy(2, 32.0, 16.0),
        xy(3, 16.0, 0.0),
        xy(4, 0.0, 16.0),
    ];
    let c_short = Check {
        points: &short_cross,
        ..c
    };
    let r_short = inspect(&c_short);
    assert!(
        r_short
            .issues
            .iter()
            .any(|i| i.code == "TRACK_SELF_CROSSING" && i.level == Level::Warn),
        "15m 线段 90° 穿场应报自交：{:?}",
        r_short.lines()
    );

    // ⑤ 多圈弯道错半步采样与 GPS 漂移（单段交角 ~46°，局部 3 段方向 ~30°）：不报自交
    let bend_overlap = vec![
        xy(0, -12.4, 1.6),
        xy(1, 0.0, 0.0),
        xy(2, 12.9, 0.0),
        xy(3, 22.6, 7.1),
        xy(4, 28.0, 20.0),
        xy(5, 10.0, 35.0),
        xy(6, -25.0, 18.0),
        xy(7, -20.0, -6.0),
        xy(8, -5.5, -7.3),
        xy(9, 6.6, -2.8),
        xy(10, 15.8, 6.7),
        xy(11, 24.3, 17.0),
    ];
    let c_bend = Check {
        points: &bend_overlap,
        ..c
    };
    let r_bend = inspect(&c_bend);
    assert!(
        !r_bend
            .issues
            .iter()
            .any(|i| i.code == "TRACK_SELF_CROSSING"),
        "多圈弯道错半步采样不应报自交：{:?}",
        r_bend.lines()
    );

    // ⑥ 路径中段 0.4m 驻停抖动与弯道顶点 0.7m 擦边：不报自交
    let pause_and_apex = vec![
        xy(0, -12.4, 2.2),
        xy(1, 0.0, 0.0),
        xy(2, 15.6, 6.0),
        xy(3, 23.8, 23.7),
        xy(4, 23.4, 23.7),
        xy(5, 10.0, 38.0),
        xy(6, -15.0, 30.0),
        xy(7, -20.9, 25.9),
        xy(8, -15.2, 8.2),
        xy(9, 2.7, 0.4),
        xy(10, 14.5, 3.8),
    ];
    let c_apex = Check {
        points: &pause_and_apex,
        ..c
    };
    let r_apex = inspect(&c_apex);
    assert!(
        !r_apex
            .issues
            .iter()
            .any(|i| i.code == "TRACK_SELF_CROSSING"),
        "驻停抖动或弯道顶点 0.7m 擦边不应报自交：{:?}",
        r_apex.lines()
    );

    // ⑦ 多圈窄弯道叠加掉点弦（第 2 圈在弯顶前掉点拉出 25m 弦切过第 1 圈）：
    // 两圈仍贴合在同一条弯道上，局部折线间距 < 5m，不应报自交
    let dropped_corner_laps = vec![
        xy(0, 12.0, 48.0),
        xy(1, 5.0, 62.0),
        xy(2, -4.8, 79.4),
        xy(3, -20.3, 81.9),
        xy(4, -33.0, 74.0),
        xy(5, -35.0, 40.0),
        xy(6, 10.0, 40.0),
        xy(7, 13.0, 50.0),
        xy(8, 6.7, 61.5),
        xy(9, -8.3, 82.2),
        xy(10, -33.3, 78.0),
        xy(11, -36.0, 58.0),
    ];
    let c_drop = Check {
        points: &dropped_corner_laps,
        ..c
    };
    let r_drop = inspect(&c_drop);
    assert!(
        !r_drop
            .issues
            .iter()
            .any(|i| i.code == "TRACK_SELF_CROSSING"),
        "多圈窄弯道掉点弦不应报自交：{:?}",
        r_drop.lines()
    );
}

/// `SAMPLE_RATE` 必须是**真的在拦**。
///
/// 这条规则的注释从第一版就写着「硬判定在 preflight 的 SAMPLE_RATE」，
/// 而代码里一直没有它——于是采样轴跑偏（真机 5 秒/点，跑成 2 秒/点）
/// 本地全绿。这组测试把三种情形钉死。
#[test]
fn sample_rate_is_actually_enforced() {
    let (base, sim, sp) = sample();
    let start = base[0].time_ms;
    let retime = |gap_ms: i64| -> Vec<TrackPoint> {
        base.iter()
            .enumerate()
            .map(|(i, p)| TrackPoint {
                lat: p.lat,
                lon: p.lon,
                time_ms: start + i as i64 * gap_ms,
            })
            .collect()
    };

    // ① 采样轴整体跑偏（压成 2 秒/点）：Fatal
    let pts = retime(2000);
    let c = Check {
        points: &pts,
        sim: &sim,
        params: &sp,
        checkpoints: &[],
        total_distance_m: sim.actual_length_m.round() as i64,
        total_time_sec: 720,
        total_steps: 2300,
        start_time_ms: start,
        stop_time_ms: start + 720_000,
        pace_range: None,
        step_range: None,
        expected_interval_sec: Some(crate::track::SAMPLE_INTERVAL_SEC),
    };
    let r = inspect(&c);
    assert!(
        r.issues
            .iter()
            .any(|i| i.code == "SAMPLE_RATE" && i.level == Level::Fatal),
        "2 秒/点的采样轴必须报 SAMPLE_RATE，实际 {:?}",
        r.lines()
    );

    // ② 主体 5 秒、中途夹一个 1 秒间隔（拐角补点切碎了网格）：
    //    真机一次都没出现过 <3 秒的间隔，必须 Fatal
    let mut pts = retime(5000);
    for p in pts.iter_mut().skip(41) {
        p.time_ms -= 4000;
    }
    let c = Check { points: &pts, ..c };
    let r = inspect(&c);
    assert!(
        r.issues
            .iter()
            .any(|i| i.code == "SAMPLE_RATE_SHORT" && i.level == Level::Fatal),
        "1 秒间隔必须报 SAMPLE_RATE_SHORT，实际 {:?}",
        r.lines()
    );

    // ③ 配置本身偏离真机（15 秒/点）：只警告，不拦
    let pts = retime(15_000);
    let c = Check {
        points: &pts,
        expected_interval_sec: Some(15.0),
        ..c
    };
    let r = inspect(&c);
    assert!(
        r.issues
            .iter()
            .any(|i| i.code == "SAMPLE_RATE_DEVICE" && i.level == Level::Warn),
        "15 秒/点应只报警告，实际 {:?}",
        r.lines()
    );
    assert!(
        !r.issues
            .iter()
            .any(|i| i.code.starts_with("SAMPLE_RATE") && i.level == Level::Fatal),
        "配置偏离不该阻断，实际 {:?}",
        r.lines()
    );
}

fn check<'a>(
    pts: &'a [TrackPoint],
    sim: &'a SimResult,
    sp: &'a SimParams,
    cps: &'a [(f64, f64, String)],
) -> Check<'a> {
    Check {
        points: pts,
        sim,
        params: sp,
        checkpoints: cps,
        // 必须和合成轨迹一致：SIM_DIST 检查的是「报文里程 vs 轨迹实测」，
        // 两者本来就该相等（flow 里报文直接用 real_len）。
        total_distance_m: sim.actual_length_m.round() as i64,
        total_time_sec: 720,
        total_steps: 2300,
        start_time_ms: 1_730_000_000_000,
        stop_time_ms: 1_730_000_720_000,
        pace_range: None,
        step_range: None,
        expected_interval_sec: None,
    }
}

#[test]
fn healthy_track_passes() {
    let (pts, sim, sp) = sample();
    let cps = vec![
        (30.5008, 104.0008, "A".to_string()),
        (30.5008, 104.0024, "B".to_string()),
    ];
    let r = inspect(&check(&pts, &sim, &sp, &cps));
    assert!(!r.blocked(), "正常轨迹不该被阻断: {:?}", r.lines());
}

#[test]
fn detects_dist_mismatch() {
    let (pts, sim, sp) = sample();
    let mut c = check(&pts, &sim, &sp, &[]);
    c.total_distance_m = 3000; // 谎报里程
    let r = inspect(&c);
    assert!(r.blocked());
    assert!(r.issues.iter().any(|i| i.code == "DIST_MISMATCH"));
}

#[test]
fn detects_time_misalignment() {
    let (pts, sim, sp) = sample();
    let mut c = check(&pts, &sim, &sp, &[]);
    c.start_time_ms += 5000; // 首点对不上
    let r = inspect(&c);
    assert!(r.blocked());
    assert!(r.issues.iter().any(|i| i.code == "TRACK_START"));
}

#[test]
fn detects_missed_checkpoint() {
    let (pts, sim, sp) = sample();
    let cps = vec![(31.0, 105.0, "远在天边".to_string())];
    let r = inspect(&check(&pts, &sim, &sp, &cps));
    assert!(r.blocked());
    assert!(r.issues.iter().any(|i| i.code == "CP_MISS"));
}

#[test]
fn detects_pace_out_of_range() {
    let (pts, sim, sp) = sample();
    let mut c = check(&pts, &sim, &sp, &[]);
    c.pace_range = Some((9.0, 12.0)); // 只允许极慢
    let r = inspect(&c);
    assert!(r.blocked());
    assert!(r.issues.iter().any(|i| i.code == "PACE_OUT"));
}

#[test]
fn detects_step_sum_mismatch() {
    let (pts, sim, sp) = sample();
    let mut c = check(&pts, &sim, &sp, &[]);
    c.total_steps = 9999;
    let r = inspect(&c);
    assert!(r.blocked());
    assert!(r.issues.iter().any(|i| i.code == "BUCKET_STEPS"));
}

/// 起步窗口改成固定 40 秒后不再存在「按比例外推」，这条提示已删除。
/// 这里守住新口径本身：任何时长都是同一个窗口，不存在超出样本的秒数。
#[test]
fn startup_window_is_constant_across_durations() {
    for total in [555i64, 1440, 1800] {
        assert_eq!(
            super::super::startup_sec(total),
            40,
            "{total} 秒的起步窗口应恒为 40 秒"
        );
    }
}

#[test]
fn report_summary_readable() {
    let (pts, sim, sp) = sample();
    let mut c = check(&pts, &sim, &sp, &[]);
    c.total_distance_m = 9999;
    let r = inspect(&c);
    assert!(!r.summary().is_empty());
    assert!(!r.lines().is_empty());
    assert!(r.lines()[0].contains("致命"));
}

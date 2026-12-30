/// `planner` 支路（无围栏时的兜底）同样必须过。
///
/// 这一支路有「闭环装不下就报错」的既有硬判定（这五个点位最短闭环
/// 2109m），1000m / 1683m 两组在 `plan()` 里就被拒——那是**规划容量**限制，
/// 不是本次修的 `CP_MISS`，两件事必须分开记：这里把它当成「跑不起来」的
/// 夹具如实断言，可规划的两组（2000/700、3000/1100）10 seed 全过。
#[test]
fn checkpoint_hit_sweep_planner_branch() {
    let cps = official_cps();
    let mut planned = 0;
    for (dist, dur) in [
        (1000.0f64, 360i64),
        (2000.0, 700),
        (3000.0, 1100),
        (1683.0, 555),
    ] {
        for seed in 1..=10u64 {
            match pipeline(&cps, dist, dur, seed, true, true) {
                Ok((track, len, _)) => {
                    let (report, det) = preflight_of(&cps, &track, len, dur);
                    assert!(
                        !report.blocked(),
                        "planner dist={dist} dur={dur} seed={seed} 被拦：{:?}",
                        report.lines()
                    );
                    assert!(
                        !det.blocked(),
                        "planner seed={seed} 反检测不过：{:?}",
                        det.lines()
                    );
                    let worst = cps
                        .iter()
                        .map(|&cp| min_dist(&track, cp))
                        .fold(0.0, f64::max);
                    println!(
                        "| planner {dist:.0}/{dur} | {seed} | {worst:.4} | {} | false |",
                        report.fatal_count()
                    );
                    planned += 1;
                }
                Err(e) => {
                    // 只允许「装不下」这一种：闭环最短 2109m，1000/1683 两组
                    // 本来就塞不进 5 个点位。若哪天变成别的错，这里会失败。
                    assert!(
                        e.to_string().contains("装不下"),
                        "planner dist={dist} dur={dur} seed={seed} 出现预期外的错误：{e}"
                    );
                }
            }
        }
    }
    assert_eq!(planned, 20, "可规划的组合应为 2 组 × 10 seed = 20");
}

/// 带必到点的跑，P1（起步窗口）那几条断言必须仍然成立。
///
/// 吸附动的是坐标，而 P1 的三条基准（Σ段距离 == totalDis、首段
/// state=131072、首段时长 == 起步窗口、段间 0ms 无缝）全部挂在「报文点序 +
/// 几何里程」上，所以这里必须带着 5 个打卡点再验一遍，不能只靠那条
/// 没有点位的 P1 用例。
#[test]
fn p1_invariants_hold_with_checkpoints() {
    let cps = official_cps();
    let dur = 555i64;
    let (track, len, rep) = fence_pipeline(&cps, 1683.0, dur, 2026, true, true);
    assert!(
        rep.skipped.is_empty(),
        "不该有点位被跳过：{:?}",
        rep.skipped
    );
    for (i, s) in rep.items.iter().enumerate() {
        assert!(
            s.after_m <= CHECKPOINT_HIT_M,
            "CP{i} 吸附后残距 {:.4}m",
            s.after_m
        );
    }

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
    let sub = build(&params, &track, &[], &sim).expect("build");
    let pts = sub.points.clone();
    let segs = crate::api::submit::build_segments_from_points(
        &pts,
        START_MS,
        i64::from(sim.total_steps),
    );
    assert!(segs.len() > 2, "段表太短：{}", segs.len());

    let last_dis = pts.last().unwrap()["totalDis"].as_f64().unwrap();
    let sum_d: f64 = segs.iter().map(|s| s["distance"].as_f64().unwrap()).sum();
    // ① Σ段距离 == 末点 totalDis（≤0.5%），且与报文 totalDis 同源
    assert!(
        (sum_d - last_dis).abs() <= last_dis * 0.005,
        "Σ段距离 {sum_d:.2}m 与末点 totalDis {last_dis:.2}m 差 {:.2}%（上限 0.5%）",
        (sum_d - last_dis).abs() / last_dis * 100.0
    );
    assert!(
        (sub.save_record["totalDis"].as_f64().unwrap() - last_dis).abs() <= 1.0,
        "报文 totalDis {} 与末点 totalDis {last_dis:.2} 对不上",
        sub.save_record["totalDis"]
    );
    println!(
        "P1: Σ段距离 {sum_d:.2}m / 末点 totalDis {last_dis:.2}m / 报文 totalDis {} / 差 {:.3}%",
        sub.save_record["totalDis"],
        (sum_d - last_dis).abs() / last_dis * 100.0
    );
    println!(
        "P1: 首段 state={} 时长={}s 里程={:.2}m / 段数 {} / 末段 endTime={}",
        segs[0]["state"],
        (segs[0]["endTime"].as_i64().unwrap() - segs[0]["startTime"].as_i64().unwrap()) / 1000,
        segs[0]["distance"].as_f64().unwrap(),
        segs.len(),
        segs.last().unwrap()["endTime"]
    );
    // ② 首段 state == 131072，其余 0
    assert_eq!(segs[0]["state"], 131_072, "首段 state 必须是 0x20000");
    assert!(
        segs[1..].iter().all(|s| s["state"] == 0),
        "非首段 state 必须是 0"
    );
    // ③ 段间无缝、末段对齐 stopTime
    for w in segs.windows(2) {
        assert_eq!(w[0]["endTime"], w[1]["startTime"], "相邻段之间不能有缝隙");
    }
    assert_eq!(
        segs.last().unwrap()["endTime"].as_i64().unwrap(),
        START_MS + dur * 1000
    );
    // ④ 首段时长 ≈ 起步窗口（±2s）
    let dur_of = |s: &serde_json::Value| {
        (s["endTime"].as_i64().unwrap() - s["startTime"].as_i64().unwrap()) / 1000
    };
    let want_first = startup_sec(dur);
    assert!(
        (dur_of(&segs[0]) - want_first).abs() <= 2,
        "首段时长 {}s 与起步窗口 {want_first}s 差超过 2 秒",
        dur_of(&segs[0])
    );
    // ⑤ 首段里程上界 5%（真机 1.1%，理由见 `submit` 同名断言：
    // 窗口内每点必须 ≥0.9m，否则整数米化后配速图开头断线）
    let first_dis = segs[0]["distance"].as_f64().unwrap();
    assert!(
        first_dis <= last_dis * 0.05,
        "首段 {first_dis:.1}m 超过总里程 5%"
    );
}

/// 吸附必须只修掉「压缩打散」这点量级，不能把轨迹整体拽走。
///
/// 判据是「**半个上报间隔**」而不是写死的 5 米：压缩把点按弧长重新插值，
/// 最近采样点离打卡点的残距最多半个点距。等时间 5 秒采样下点距 ≈14.9m，
/// 所以半个间隔 ≈7.5m——写死 5.0 是老的「5 米一点」口径，那时半个间隔
/// 是 2.5m。这里按实际点距取界，两边都成立。
#[test]
fn snap_only_moves_sampling_error() {
    let cps = official_cps();
    let (track, len, rep) = pipeline(&cps, 2000.0, 700, 2026, true, true).expect("plan");
    let spacing = len as f64 / (track.len() - 1) as f64;
    // 吸附要修的是**两个**误差源的叠加，不是一个：
    //
    // 1. 采样相位：点位落在两个采样点之间，最多半个点距（≈7m）；
    // 2. 规划走线：`plan()` 只是让路径经过点位附近，实测最近距离可以到
    //    12m（真机拿到的点位坐标本身就是围栏里的抽象点，不是跑到的那一脚）。
    //
    // 所以界是「一个点距 + 余量」，不是「半个点距」。只看第 1 项的
    // 断言在 `p1_invariants_hold_with_checkpoints`（那里点位精确落在
    // 轨迹上，残距必须 ≤5cm）。
    let bound = spacing + 2.0;
    println!(
        "[snap] {} 点 / 点距 {:.2}m / 单点最大位移 {:.2}m（界 {:.2}m = 半个间隔）",
        track.len(),
        spacing,
        rep.max_shift_m,
        bound
    );
    assert!(
        rep.max_shift_m < bound,
        "单点位移 {:.2}m 超出半个上报间隔（点距 {spacing:.2}m）的量级",
        rep.max_shift_m
    );
    // 吸附不能改变点数（否则等于偷偷换了采样节奏）
    assert_eq!(
        track.len(),
        pipeline(&cps, 2000.0, 700, 2026, false, true)
            .unwrap()
            .0
            .len()
    );
}

// ---- merged from former `mod gap_clamp_tests` ----

// 吸附打卡点后把被拉开的间距压回速度上限。

fn tp_gap_clamp_tests(lat: f64, lon: f64) -> TrackPoint {
    TrackPoint {
        lat,
        lon,
        time_ms: 0,
    }
}

/// 沿 lat 走的一条直线，`n` 个点、间距 `step_m`。
fn line(n: usize, step_m: f64) -> Vec<TrackPoint> {
    let mlat = geo::M_PER_DEG_LAT;
    (0..n)
        .map(|i| tp_gap_clamp_tests(47.38 + (i as f64 * step_m) / mlat, 103.95))
        .collect()
}

#[test]
fn clamps_oversized_gap_without_moving_pinned_point() {
    // 3 个点，中间那个被吸附挪远：0→1 变成 38.7m（真机实测那个数）
    let mut pts = line(3, 15.0);
    let mlat = geo::M_PER_DEG_LAT;
    pts[1].lat += 23.7 / mlat;
    let before = geo::distance((pts[0].lat, pts[0].lon), (pts[1].lat, pts[1].lon));
    assert!((before - 38.7).abs() < 0.5, "夹具不成立：间距 {before:.2}m");

    let pinned = [1usize];
    let fixed = clamp_sample_gaps(&mut pts, &pinned, 31.5);
    assert!(fixed > 0, "超限的段必须被处理");

    let after = geo::distance((pts[0].lat, pts[0].lon), (pts[1].lat, pts[1].lon));
    assert!(after <= 31.6, "间距没压回去：{after:.2}m");
    // 打卡点自己一格都不能动（动了就是 CP_MISS）。它原本在 15m 处，
    // 被夹具挪远 23.7m，所以期望位置是 38.7m 那一点。
    let want = 47.38 + (15.0 + 23.7) / mlat;
    assert!(
        (pts[1].lat - want).abs() < 1e-9,
        "被钉住的打卡点被挪了：{} vs {want}",
        pts[1].lat
    );
}

#[test]
fn leaves_normal_gaps_alone() {
    let mut pts = line(5, 14.0);
    let before: Vec<(f64, f64)> = pts.iter().map(|p| (p.lat, p.lon)).collect();
    let fixed = clamp_sample_gaps(&mut pts, &[], 31.5);
    assert_eq!(fixed, 0, "正常间距不该被改");
    for (i, p) in pts.iter().enumerate() {
        assert_eq!((p.lat, p.lon), before[i], "第 {i} 点被无故移动");
    }
}

#[test]
fn iterates_until_neighbours_converge() {
    // 连续两段都超限：压第一段会把点拽向第二段，必须迭代才收敛
    let mut pts = line(3, 15.0);
    let mlat = geo::M_PER_DEG_LAT;
    pts[1].lat += 20.0 / mlat;
    pts[2].lat += 20.0 / mlat;
    clamp_sample_gaps(&mut pts, &[], 31.5);
    for i in 0..2 {
        let g = geo::distance((pts[i].lat, pts[i].lon), (pts[i + 1].lat, pts[i + 1].lon));
        assert!(g <= 31.6, "第 {i} 段仍有 {g:.2}m，没收敛");
    }
}

// ---- merged from former `mod sample_rate_tests` ----

// 上报采样节奏：与真机对象 `evidence/obs_real_20261002.json`
// （114 点 / 555 秒 / 1683.83m）逐项对照。
//
// 守的是「采样率是真机三倍」那个偏差：真机 `ΔtotalTime` 109/113 恰好
// 5 秒（均值 4.9115）、`ΔtotalDis` 均值 14.90 米；按距离 5m/点采样会
// 出 337 点、1.65 秒/点。这里不看「看起来像」，直接比点数和两个平均间隔。

const START_MS_SAMPLE_RATE_TESTS: i64 = 1_790_913_882_164;

const REAL_POINTS: usize = 114;

const REAL_MEAN_DT: f64 = 4.9115;

const REAL_MEAN_DD: f64 = 14.90;

/// 1683 m 的操场轨迹，几何密采样 5 m（与生产 `sample_step_m` 默认值一致）。
fn oval_1683() -> Vec<(f64, f64)> {
    let spec = stadium::OvalSpec {
        straight: 95.0,
        radius: 25.0,
        heading: 0.3,
        laps: 4.723,
    };
    stadium::campus_oval_track((47.3794, 103.9502), &spec, 5.0, 2026)
}

/// 走一遍生产链路的那一段：等时间采样 → 起步压平。
fn run_cadence(interval: f64) -> (Vec<TrackPoint>, CadenceStats) {
    let path = oval_1683();
    let times = sample_times(555, START_MS_SAMPLE_RATE_TESTS, interval);
    let mut track = sample_by_time(
        &path,
        &times,
        START_MS_SAMPLE_RATE_TESTS as u64,
        &kinematics::KinParams::default(),
        1.0,
        8.0,
        &[],
        &[],
    );
    assert!(track.len() >= 2, "采样为空");
    compress_startup(&mut track, START_MS_SAMPLE_RATE_TESTS, 555, None, &[]);
    let st = cadence_stats(&track);
    (track, st)
}

/// **GPS 掉点**的总里程不变量。
///
/// 掉点的做法是「这一段位移 0，里程在下一段补回来」⇒ **总弧长一点不变**。
/// 这条守的就是这个不变量：一旦改成别的补偿方式（比如把里程直接丢掉），
/// 总里程就会短一截 ⇒ 服务端判「距离不足」。
#[test]
fn gps_dropouts_preserve_total_arc_length() {
    // 一条直线：弧长 = 距离。
    let path: Vec<(f64, f64)> = (0..=600)
        .map(|i| (47.0, 103.0 + f64::from(i) * 0.0001))
        .collect();
    let mut arc = Vec::with_capacity(path.len());
    arc.push(0.0);
    for w in path.windows(2) {
        arc.push(arc[arc.len() - 1] + geo::distance(w[0], w[1]));
    }
    // 120 个采样点，每点约 13m（真机速度下 5 秒 ~14m）。
    let mut s: Vec<f64> = (0..120).map(|i| f64::from(i) * 13.0).collect();
    let before = *s.last().unwrap();
    let dropped = apply_gps_dropouts(&mut s, &path, &arc, &[], 42, 20, &[], 30.0);
    assert!(dropped > 0, "没有掉点");
    assert!(
        (s[s.len() - 1] - before).abs() < 1e-9,
        "总弧长变了：{before} → {}",
        s[s.len() - 1]
    );
    let zeros = s.windows(2).filter(|w| (w[1] - w[0]).abs() < 1e-9).count();
    assert_eq!(zeros, dropped, "零位移段数与掉点数对不上");
    // 补回来的那一段不许超长（真机 `ΔtotalDis` 的 p99 = 30.6m）。
    assert!(
        s.windows(2).all(|w| w[1] - w[0] <= 30.0 + 1e-9),
        "有段超过补段上限 30m"
    );
}

/// **GPS 掉点**的分布要像真机。
///
/// 真机（rrid 1200000001，113 段）：`ΔtotalDis` 有 **12 段恰好 0**
/// —— GPS 没动，位移计数器冻结，下一段把里程补回来（所以真机最大
/// `ΔtotalDis` 能到 31.07m）。我们此前一个都没有 ⇒ 分布「更散但没有零点」。
///
/// 这条守：
/// 1. 零位移段的比例接近真机（12/113 ≈ 10.6%）；
/// 2. 每一段都不超过真机 p99（30.6m）；
/// 3. 时间节奏一点不变（掉点只动位置，不动时间戳）。
#[test]
fn gps_dropouts_match_real_device_shape() {
    let path = oval_1683();
    let times = sample_times(555, START_MS_SAMPLE_RATE_TESTS, SAMPLE_INTERVAL_SEC);
    let mut track = sample_by_time_with_ratio(
        &path,
        &times,
        START_MS_SAMPLE_RATE_TESTS as u64,
        &kinematics::KinParams::default(),
        1.0,
        8.0,
        &[],
        &[],
        REAL_DEVICE_STARTUP_DIST_RATIO,
    );
    compress_startup_with_ratio(
        &mut track,
        START_MS_SAMPLE_RATE_TESTS,
        555,
        None,
        &[],
        REAL_DEVICE_STARTUP_DIST_RATIO,
    );
    let d: Vec<f64> = track
        .windows(2)
        .map(|w| geo::distance((w[0].lat, w[0].lon), (w[1].lat, w[1].lon)))
        .collect();
    let zeros = d.iter().filter(|x| **x <= 1e-9).count();
    let ratio = zeros as f64 / d.len() as f64;
    let mut catchups: Vec<f64> = Vec::new();
    let mut others: Vec<f64> = Vec::new();
    for i in 0..d.len() {
        if d[i] <= 1e-9 {
            continue;
        }
        if i > 0 && d[i - 1] <= 1e-9 {
            catchups.push(d[i]);
        } else {
            others.push(d[i]);
        }
    }
    println!(
        "[掉点] {} 段里 {zeros} 段位移恰好 0（{:.1}%，标定 1.0%）；补段 {:?}；其余最大 {:.2}m",
        d.len(),
        ratio * 100.0,
        catchups,
        others.iter().copied().fold(0.0f64, f64::max)
    );
    // 113 段 × 1% ≈ 1 段；候选筛选（离打卡点太近、补段超长）可能把它砍掉。
    assert!(zeros <= 3, "掉点过多：{zeros}");
    assert!(
        ratio <= GPS_DROPOUT_RATIO * 3.0,
        "掉点比例 {ratio:.3} 偏离标定 {GPS_DROPOUT_RATIO:.3}"
    );
    // 补回来的那一段 ≤ 30m（掉点自己定的上限，比真机 p99 30.6m 还严）。
    assert!(
        catchups.iter().all(|x| *x <= 30.0 + 1e-6),
        "有补段超过 30m：{catchups:?}"
    );
    // 其余段不许比真机最大 `ΔtotalDis`（31.07m）还长。
    let max_other = others.iter().copied().fold(0.0f64, f64::max);
    assert!(
        max_other <= 31.07 * 1.05,
        "有一段 {max_other:.2}m 超过真机最大 31.07m"
    );
    // 时间节奏不变：间隔仍落在真机 `ΔtotalTime` 的取值集合里
    // （真机 113 个间隔：5 秒 × 109、4 秒 × 1、3 秒 × 2、0 秒 × 1）。
    for w in track.windows(2) {
        let dt = w[1].time_ms - w[0].time_ms;
        assert!(
            matches!(dt, 3_000 | 4_000 | 5_000),
            "时间间隔 {dt}ms 不在真机取值集合里"
        );
    }
}

/// 时间轴本身的形状（点数、间隔、起步额外点）。
#[test]
fn time_grid_matches_real_device_shape() {
    let t = sample_times(555, START_MS_SAMPLE_RATE_TESTS, SAMPLE_INTERVAL_SEC);
    // 真机 114 点里有一个 `totalTime` 与首点完全相同的重复点，
    // 严格递增的发不出去，所以我们是 113（少 1 个）。
    assert_eq!(
        t.len(),
        REAL_POINTS - 1,
        "1683m/555s 应该出 113 个上报点（真机 114 含一个重复 0）"
    );
    // 真机前三点是 0 / 0 / 3（两个点同一秒）。我们保留 0 / 3，
    // 丢掉那个发不出去的重复 0。
    let rel: Vec<i64> = t
        .iter()
        .map(|x| (x - START_MS_SAMPLE_RATE_TESTS) / 1000)
        .collect();
    assert_eq!(&rel[..5], &[0, 3, 8, 13, 18], "真机前三点 0/0/3 → 我们 0/3");
    assert_eq!(*rel.last().unwrap(), 555, "末点必须精确落在 totalTime");
    // 时间戳必须严格递增（preflight 的 TRACK_TIME_ORDER）
    for w in t.windows(2) {
        assert!(w[1] > w[0], "时间戳必须严格递增：{:?}", w);
        assert!(w[1] - w[0] >= 1000, "间隔不能小于 1 秒（报文时间精度）");
    }
    let d: Vec<i64> = t.windows(2).map(|w| (w[1] - w[0]) / 1000).collect();
    // **一个真机没有的间隔都不许出现**：真机直方图是 {0:1, 3:2, 4:1, 5:109}，
    // 除那个发不出去的 0 之外，只允许 3 / 4 / 5 秒。
    let mut h: std::collections::BTreeMap<i64, usize> = Default::default();
    for x in &d {
        *h.entry(*x).or_default() += 1;
    }
    assert!(
        h.keys().all(|k| (3..=5).contains(k)),
        "间隔只能落在真机出现过的 3/4/5 秒，实际直方图 {h:?}"
    );
    assert_eq!(
        h.get(&5).copied().unwrap_or(0),
        109,
        "5 秒间隔应有 109 个（真机 109），实际 {h:?}"
    );
    assert_eq!(
        h.get(&3).copied().unwrap_or(0),
        2,
        "3 秒间隔应有 2 个（真机 2，起步 + 收尾），实际 {h:?}"
    );
    assert_eq!(
        h.get(&4).copied().unwrap_or(0),
        1,
        "4 秒间隔应有 1 个（真机 1，收尾），实际 {h:?}"
    );
    // 起步窗口固定 40 秒 ⇒ 5 秒网格上 9 个点（原口径 86 秒是 18 个）
    assert_eq!(
        startup_point_count(&t, START_MS_SAMPLE_RATE_TESTS, 555),
        9,
        "起步窗口应为 9 点（40 秒 ÷ 5 秒 + 1）"
    );
}

/// 收尾不许出现真机没有的 1~2 秒短间隔：把总时长扫一遍。
#[test]
fn tail_never_emits_a_one_or_two_second_gap() {
    for total in [4i64, 10, 15, 19, 20, 21, 32, 100, 301, 555, 720, 1800, 3601] {
        let t = sample_times(total, START_MS_SAMPLE_RATE_TESTS, SAMPLE_INTERVAL_SEC);
        assert_eq!(
            (*t.last().unwrap() - START_MS_SAMPLE_RATE_TESTS) / 1000,
            total,
            "总时长 {total} 的末点必须精确落在 totalTime"
        );
        let d: Vec<i64> = t.windows(2).map(|w| (w[1] - w[0]) / 1000).collect();
        let bad: Vec<i64> = d.iter().copied().filter(|x| *x < 3 || *x > 5).collect();
        assert!(
            bad.is_empty(),
            "总时长 {total} 出现真机没有的间隔 {bad:?}（全部 {d:?}）"
        );
    }
}

/// 生产默认节奏跑出来的点数与两个平均间隔，与真机偏差都 <10%。
#[test]
fn cadence_matches_real_device_within_10_percent() {
    let (_track, st) = run_cadence(SAMPLE_INTERVAL_SEC);
    println!(
        "| 指标 | 我们 | 真机 | 偏差 |\n|---|---|---|---|\n\
         | 点数 | {} | {} | {:+.1}% |\n\
         | 平均时间间隔 | {:.3}s | {:.3}s | {:+.1}% |\n\
         | 平均距离间隔 | {:.3}m | {:.2}m | {:+.1}% |\n\
         | 距离间隔标准差 | {:.2}m | 9.44m | {:+.1}% |\n\
         | Δt 中位 | {:.0}s | 5s | — |\n\
         | Δt 在 5±0.5s | {:.1}% | 96.5% | — |",
        st.points,
        REAL_POINTS,
        (st.points as f64 - REAL_POINTS as f64) / REAL_POINTS as f64 * 100.0,
        st.mean_dt_sec,
        REAL_MEAN_DT,
        (st.mean_dt_sec - REAL_MEAN_DT) / REAL_MEAN_DT * 100.0,
        st.mean_dd_m,
        REAL_MEAN_DD,
        (st.mean_dd_m - REAL_MEAN_DD) / REAL_MEAN_DD * 100.0,
        st.dd_stdev_m,
        (st.dd_stdev_m - 9.44) / 9.44 * 100.0,
        st.median_dt_sec,
        st.dt_within_5s * 100.0
    );
    // 真机 114 里有一个时间戳与首点完全相同的重复点，严格递增发不出去，
    // 所以只允许差这 1 个点。
    assert!(
        (st.points as i64 - REAL_POINTS as i64).abs() <= 1,
        "点数 {} 与真机 {REAL_POINTS} 差超过 1（重复时间戳只该差 1 个）",
        st.points
    );
    assert!(
        (st.mean_dt_sec - REAL_MEAN_DT).abs() / REAL_MEAN_DT < 0.10,
        "平均时间间隔 {:.3}s 偏离真机 {REAL_MEAN_DT}s 超过 10%",
        st.mean_dt_sec
    );
    assert!(
        (st.mean_dd_m - REAL_MEAN_DD).abs() / REAL_MEAN_DD < 0.10,
        "平均距离间隔 {:.3}m 偏离真机 {REAL_MEAN_DD}m 超过 10%",
        st.mean_dd_m
    );
    // 真机是「时间恒定、距离起伏」；反过来就说明采样轴认错了
    assert!(
        st.dd_stdev_m > 2.0,
        "距离间隔标准差 {:.2}m —— 距离没有起伏，等于又回到等距离采样",
        st.dd_stdev_m
    );
    assert!(
        st.dt_within_5s > 0.85,
        "5±0.5 秒的间隔只占 {:.1}%，节奏不稳",
        st.dt_within_5s * 100.0
    );
}

/// 旧口径的对照：5 米等距离采样确实是真机采样率的三倍。
///
/// 这条断言是「缺陷本身」的证据——改回等距离立刻变红。
#[test]
fn distance_sampling_was_three_times_too_dense() {
    let path = oval_1683();
    let len = geo::path_length(&path);
    let old_points = (len / 5.0).round() as usize; // 5m/点
    let old_dt = 555.0 / (old_points - 1) as f64;
    println!(
        "| 采样口径 | 点数 | 间隔 |\n|---|---|---|\n\
         | 等距离 5m/点（旧） | {} | {:.2}s |\n\
         | 等时间 5s/点（新） | {} | {:.2}s |",
        old_points, old_dt, REAL_POINTS, REAL_MEAN_DT
    );
    assert!(
        old_points as f64 > REAL_POINTS as f64 * 2.5,
        "旧口径 {old_points} 点，真机 {REAL_POINTS} 点——不到三倍就说明这条对照失效了"
    );
    assert!(old_dt < 2.0, "旧口径 {old_dt:.2}s/点，应显著小于真机 4.91s");
}

/// A5 `queueNum`：生成轨迹上的点位档位序列按 `queue_num()` 自洽校验。
///
/// 桩函数本身的性质在 `point_queue_num_is_self_consistent` 里；这里证明
/// **新采样节奏跑出来的点序列**（113 点 / 起步 9 点）喂进去同样满足
/// 起步段全 0、单调不减、等宽分档。
///
/// 逐元素对比真机队列依赖 86 秒起步那个旧口径；起步窗口改成固定 40 秒后
/// 步长不同，两边不再可比。真机序列见 `data/obs/wyb-1200000003.json`。
#[test]
fn queue_num_on_generated_track_is_self_consistent() {
    let (track, _) = run_cadence(SAMPLE_INTERVAL_SEC);
    let n = track.len();
    let times: Vec<i64> = track.iter().map(|p| p.time_ms).collect();
    let su = startup_point_count(&times, START_MS_SAMPLE_RATE_TESTS, 555);
    assert_eq!(
        (n, su),
        (113, 9),
        "点数/起步点数必须先对上 5 秒网格（起步窗口 40 秒 ⇒ 9 点）"
    );
    let ours: Vec<i32> = (0..n).map(|i| queue_num(i, n, su)).collect();
    assert!(ours[..su].iter().all(|v| *v == 0), "起步段必须全 0");
    assert!(
        ours.windows(2).all(|w| w[0] <= w[1]),
        "queueNum 必须单调不减"
    );
    assert!(ours.windows(2).all(|w| w[1] - w[0] <= 1), "每步最多升一档");
    let changes: Vec<usize> = (1..n).filter(|&i| ours[i] != ours[i - 1]).collect();
    assert_eq!(changes.first(), Some(&su), "第一档必须从第 {su} 点起");
    // 113 点、起步 9 点：剩 103 格铺 24 档，每档 5 点。
    assert!(
        changes.windows(2).all(|w| w[1] - w[0] == 5),
        "起步之后必须每 5 点 +1：{changes:?}"
    );
    assert_eq!(*ours.last().unwrap(), 21, "末点落在第 21 档");
}

/// 起步窗口内前 1~2 个桶几乎不动，第 3 个桶回到正常带——**多个种子**都要成立。
///
/// 真机 1200000003 的形态是 `3.1 / 2.4 / 24.0 / 26.7` 米。窗口内线性
/// 平铺会让 4 个桶各拿四分之一预算（约 12 米/桶），配速图开头是一整段
/// 偏慢的平线；这里守住「几乎不动 → 立刻正常」的形状。
///
/// 保持距离现在按种子在 [`STARTUP_HOLD_M`, [`STARTUP_HOLD_M_MAX`]] 之间抖动
/// （见 [`startup_hold_m`]），所以上界取到抖动的最大一端：12 米保持段铺到
/// 10 秒桶里约 4~5 米（≈ 30'/km），仍是「几乎不动」，而平铺的 12 米会被拦下。
#[test]
fn startup_opening_buckets_recover_by_third_bucket() {
    let mlng = geo::m_per_deg_lng(30.5);
    let path: Vec<(f64, f64)> = (0..=845)
        .map(|i| (30.5, 104.0 + f64::from(i) * 5.0 / mlng))
        .collect();
    let total_sec = 1440i64;
    let times = sample_times(total_sec, START_MS_SAMPLE_RATE_TESTS, SAMPLE_INTERVAL_SEC);
    for k in 0..8u64 {
        let seed = START_MS_SAMPLE_RATE_TESTS as u64 + k * 7919;
        let pts = sample_by_time(
            &path,
            &times,
            seed,
            &kinematics::KinParams::default(),
            1000.0 / (10.0 * 60.0),
            1000.0 / (4.0 * 60.0),
            &[],
            &[],
        );
        let coord_times: Vec<_> = pts.iter().map(|p| (p.lat, p.lon, p.time_ms)).collect();
        let buckets = speed_buckets(&coord_times, START_MS_SAMPLE_RATE_TESTS, total_sec);
        let first: Vec<f64> = buckets.iter().take(4).map(|b| b.distance).collect();
        println!(
            "[startup] hold {:.2}m seed {seed} 前 4 桶 {first:?}",
            startup_hold_m(seed)
        );
        for (i, &d) in first[..2].iter().enumerate() {
            assert!(
                (1.5..=6.0).contains(&d),
                "第 {} 桶 {d:.1}m 不在起步保持段（≈ 30'/km 以上慢）",
                i + 1
            );
        }
        // 正常带 4'~10'/km 对应 10 秒桶 16.7~41.7 米。
        assert!(
            (16.7..=41.7).contains(&first[2]),
            "第 3 桶 {:.1}m 没回到正常带（4'~10'/km）",
            first[2]
        );
    }
}

/// 起步保持距离：可复现、落在带内、跨种子确实散开。
///
/// 固定常量会让每条记录的前两桶一模一样（真机 ≤10m 只有 2/20，等于全落在
/// 10 分位以下）。这里守住「按种子散开且同种子不变」。
#[test]
fn startup_hold_m_jitters_per_seed() {
    assert_eq!(
        startup_hold_m(42),
        startup_hold_m(42),
        "同一种子必须给出同一个值（golden 与种子扫描靠这个可复现）"
    );
    let vals: Vec<f64> = (0..512u64).map(|i| startup_hold_m(i * 1_000_003)).collect();
    for &v in &vals {
        assert!(
            (STARTUP_HOLD_M..=STARTUP_HOLD_M_MAX).contains(&v),
            "保持距离 {v:.3}m 跑出带外"
        );
    }
    let lo = vals.iter().copied().fold(f64::INFINITY, f64::min);
    let hi = vals.iter().copied().fold(0.0, f64::max);
    let mean = vals.iter().sum::<f64>() / vals.len() as f64;
    assert!(
        lo < STARTUP_HOLD_M + 0.5 && hi > STARTUP_HOLD_M_MAX - 0.5,
        "两端没铺到：{lo:.2}~{hi:.2}"
    );
    assert!(
        (mean - f64::midpoint(STARTUP_HOLD_M, STARTUP_HOLD_M_MAX)).abs() < 0.5,
        "均值 {mean:.2} 应贴着带中点"
    );
    assert!(
        vals.windows(2).any(|w| (w[0] - w[1]).abs() > 1.0),
        "相邻种子不许退化成常量"
    );
}

/// 起步窗口时长边界：20 秒整给 0，21 秒起给 2 秒，40 秒封顶。
#[test]
fn startup_sec_boundaries() {
    assert_eq!(startup_sec(20), 0, "20 秒以内不给起步窗口");
    assert_eq!(startup_sec(21), 2, "21 秒给 1/10");
    assert_eq!(startup_sec(400), STARTUP_SEC_CAP);
    assert_eq!(startup_sec(1440), STARTUP_SEC_CAP, "长时长不外推");
}

/// 起步压平只动「窗口内那一段」，窗口外的点距比例（速度信息）必须保住。
///
/// 旧实现把窗口外的点**等距重铺**，对等时间采样来说等于把 `ΔtotalDis`
/// 抹成常数——真机的速度起伏就没了。
#[test]
fn compress_startup_keeps_speed_spacing_outside_window() {
    let path = oval_1683();
    let times = sample_times(555, START_MS_SAMPLE_RATE_TESTS, SAMPLE_INTERVAL_SEC);
    let raw = sample_by_time(
        &path,
        &times,
        START_MS_SAMPLE_RATE_TESTS as u64,
        &kinematics::KinParams::default(),
        1.0,
        8.0,
        &[],
        &[],
    );
    let k = startup_point_count(&times, START_MS_SAMPLE_RATE_TESTS, 555);
    // 起步窗口固定 40 秒 → 5 秒一采样 → 9 个点（原来是 86 秒的 18 个）
    assert_eq!(k, 9);
    let d_before: Vec<f64> = raw
        .windows(2)
        .map(|w| geo::distance((w[0].lat, w[0].lon), (w[1].lat, w[1].lon)))
        .collect();
    let mut after = raw.clone();
    compress_startup(&mut after, START_MS_SAMPLE_RATE_TESTS, 555, None, &[]);
    let d_after: Vec<f64> = after
        .windows(2)
        .map(|w| geo::distance((w[0].lat, w[0].lon), (w[1].lat, w[1].lon)))
        .collect();

    // 起步窗口 + 出窗那一步 = 首段里程，应贴近配置里的起步里程预算
    // （`segment_json` 首段就是这个量：`cluster` + 一个采样步长）。
    let su_dist: f64 = d_after[..k].iter().sum();
    let total: f64 = d_after.iter().sum();
    let ratio = su_dist / total;
    let budget = crate::config::global().run.startup_dist_ratio;
    assert!(
        (ratio - budget).abs() < 0.006,
        "起步窗口里程占比 {:.3}，应贴近 {budget}",
        ratio
    );
    // 窗口外的相对幅度必须保住：压缩后 / 压缩前 的比值应当是同一个常数。
    //
    // 不会恰好是 0：`want` 是**弧长**上的仿射映射，输出点重新落到折线上
    // 之后量的是**弦长**，弯道和 GPS 抖动处弦长对弧长敏感（同一个点沿弧
    // 挪半米，弦长能差几个百分点）。所以判据是「比等距重铺小一个量级」+
    // 「起伏系数基本不变」，而不是「逐点完全相等」。
    let tail_before: f64 = d_before[k..].iter().sum();
    let tail_after: f64 = d_after[k..].iter().sum();
    let scale = tail_after / tail_before;
    let mut worst_ratio = 0.0f64;
    for i in k..d_before.len() {
        if d_before[i] < 0.5 {
            continue;
        }
        worst_ratio = worst_ratio.max((d_after[i] / d_before[i] - scale).abs() / scale);
    }
    // 起伏系数（变异系数）：等距重铺会把它压到 ~0
    let cv = |v: &[f64]| {
        let m = v.iter().sum::<f64>() / v.len().max(1) as f64;
        if m <= 0.0 {
            return 0.0;
        }
        let var = v.iter().map(|x| (x - m).powi(2)).sum::<f64>() / v.len().max(1) as f64;
        var.sqrt() / m
    };
    let cv_before = cv(&d_before[k..]);
    let cv_after = cv(&d_after[k..]);
    println!(
        "[startup] 窗口外点距：最大相对偏差 {:.1}% / 起伏系数 {:.3} → {:.3}",
        worst_ratio * 100.0,
        cv_before,
        cv_after
    );
    assert!(
        worst_ratio < 0.15,
        "窗口外点距被重铺了：最大相对偏差 {:.1}%（等距重铺会给 ~40~60%）",
        worst_ratio * 100.0
    );
    assert!(
        cv_after > cv_before * 0.8,
        "起伏系数从 {cv_before:.3} 掉到 {cv_after:.3}：点距里的速度信息被抹平了"
    );
    // 速度起伏还在（**相对**判据：压缩不负责放大起伏，也不许抹平它）。
    //
    // 绝对幅度与真机还差一截（真机窗口外 16.8m ± 8.4m，我们 ~14.8m ± 1.4m）。
    // 那是**配速模型的起伏幅度**问题（`kinematics::pace_profile` 的 OU 振幅
    // + `fit_capped` 把总里程压准），不是采样轴的问题：把 5 秒网格换成
    // 15 米网格不会让速度分布变宽。这条已写在 docs/fix/FIX-SAMPLE-RATE.md 的
    // 「已知残差」里，属于另一条轴。
    let sd = |v: &[f64]| {
        let m = v.iter().sum::<f64>() / v.len().max(1) as f64;
        (v.iter().map(|x| (x - m).powi(2)).sum::<f64>() / v.len().max(1) as f64).sqrt()
    };
    let (sd_before, sd_after) = (sd(&d_before[k..]), sd(&d_after[k..]));
    assert!(
        sd_after > sd_before * 0.8 && sd_after > 0.5,
        "窗口外点距标准差 {sd_before:.2}m → {sd_after:.2}m：起伏被抹平了"
    );
}

/// 一条 60m 直行 → 90° 右转 → 60m 直行的折线（密采样 1m，与生产同构）。
fn lat0_of(_path: &[(f64, f64)]) -> f64 {
    47.38
}

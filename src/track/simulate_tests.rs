use super::*;
/// 慢速跑的步频跟随瞬时速度（2026-12 设备口径：步频柱 106~160 随速度
/// 摆动），均值落在 gait(巡航) 一带，步幅由等式吸收剩余起伏。
#[test]
fn slow_run_cadence_follows_speed_and_stride_absorbs() {
    // 12:00/km：118 个 4.91s 网格点（≈575s），每段 6.84m（≈800m），
    // 时间轴与里程、巡航速度互相自洽
    let n = 118;
    let pts: Vec<(f64, f64, i64)> = (0..n)
        .map(|i| {
            (
                47.3801 + f64::from(i) * 6.84 / 111_320.0,
                103.9502,
                1_790_000_000_000 + (f64::from(i) * 4.91 * 1000.0) as i64,
            )
        })
        .collect();
    let sp = SimParams {
        total_distance_m: 800.0,
        total_sec: 575, // 巡航 ≈1.39 m/s（12:00/km）
        start_ms: 1_790_000_000_000,
        target_steps: None,
        seed: 7,
        ..Default::default()
    };
    let sim = simulate(&pts, &sp).expect("simulate");
    let mean_cad = sim.cadences.iter().sum::<f64>() / sim.cadences.len() as f64;
    assert!(
        (108.0..=126.0).contains(&mean_cad),
        "慢速跑平均步频 {mean_cad:.1} 应在 gait(1.39)=117 一带（2026-12 标定）"
    );
    let stride_mean = sim.strides.iter().sum::<f64>() / sim.strides.len() as f64;
    assert!(
        (0.62..=0.80).contains(&stride_mean),
        "慢速跑平均步幅 {stride_mean:.3} 应在 0.71 一带（2026-12 标定），不是 0.47"
    );
    // 步频序列的离散度：OU 惯性保留（θ=0.07），不退化成白噪声
    let sd = {
        let m = mean_cad;
        (sim.cadences.iter().map(|c| (c - m) * (c - m)).sum::<f64>() / sim.cadences.len() as f64)
            .sqrt()
    };
    assert!(sd < 25.0, "步频 sd {sd:.1} 过大：OU 惯性丢失，退化成白噪声");
}

/// 端到端形态体检：真机模板回放的整体输出要落在真机图表统计量内。
///
/// 用操场轨迹跑 2.49km / 24'35"（真机 2026-12-14 记录的参数），走
/// `sample_by_time` → `simulate` 全链路，对照真机截图的数字：
/// 配速均值 ±10%、踱步窗口（红刺来源）、步频 ≥95、桶级隐含步幅
/// 不出厘米级穿帮。
#[test]
fn replay_end_to_end_matches_real_device_charts() {
    use super::super::buckets::speed_buckets;
    use super::super::geo::path_length;

    let total_m = 2490.0;
    let total_sec = 1475i64;
    let start_ms = 1_765_000_000_000i64;
    let spec = super::super::StadiumSpec::new(30.5, 104.0).with_lane(1);
    let lap = super::super::lap_length(1);
    let xy = super::super::stadium_track(&spec, total_m / lap, 5.0);
    let times = super::super::sample_times(total_sec, start_ms, super::super::SAMPLE_INTERVAL_SEC);
    let tps = super::super::sample_by_time(
        &xy,
        &times,
        start_ms as u64,
        &super::super::KinParams::default(),
        1.0,
        8.0,
        &[],
        &[],
    );
    assert!(tps.len() > 250, "采样点过少：{}", tps.len());
    let real_len = path_length(&tps.iter().map(|q| (q.lat, q.lon)).collect::<Vec<_>>());

    // 5s 采样点几何速度（speed 字段的来源）
    let step_v: Vec<f64> = tps
        .windows(2)
        .map(|w| {
            let dt = (w[1].time_ms - w[0].time_ms) as f64 / 1000.0;
            super::super::geo::distance((w[0].lat, w[0].lon), (w[1].lat, w[1].lon)) / dt
        })
        .collect();
    // 红刺：瞬时配速 > 15 min/km（v < 1.11 m/s）的采样点
    let spikes = step_v.iter().filter(|&&v| v < 1.11).count();
    assert!(
        spikes >= 10,
        "红刺过少（{spikes} 点 < 1.11 m/s）：停步/踱步窗口丢失"
    );
    assert!(spikes <= 120, "红刺过多（{spikes}）：配速主体被吞掉");

    let pts3: Vec<(f64, f64, i64)> = tps.iter().map(|q| (q.lat, q.lon, q.time_ms)).collect();
    let sp = SimParams {
        total_distance_m: real_len,
        total_sec,
        start_ms,
        seed: start_ms as u64,
        ..Default::default()
    };
    let r = simulate(&pts3, &sp).unwrap();
    let errs = validate(&r, &sp);
    assert!(errs.is_empty(), "自洽性检查失败: {errs:?}");

    // 步频：真机 103~218，均值 129
    let cmin = r.cadences.iter().copied().fold(f64::MAX, f64::min);
    let cmean = r.cadences.iter().sum::<f64>() / r.cadences.len() as f64;
    assert!(cmin >= 90.0, "逐点步频最低 {cmin:.1}，真机最低 102.7");
    assert!(
        (110.0..=150.0).contains(&cmean),
        "平均步频 {cmean:.1} 偏离真机 129 太远"
    );

    // 桶级隐含步幅（App 步幅图 = 桶位移 ÷ 桶步数）：真机 0.50~1.14m，
    // 起步压缩段除外
    let sb = speed_buckets(&pts3, start_ms, total_sec);
    let mut min_stride = f64::INFINITY;
    for (b, s) in r.step_buckets.iter().zip(sb.iter()).skip(40) {
        if b.steps_num > 3 {
            let stride = s.distance / f64::from(b.steps_num);
            min_stride = min_stride.min(stride);
        }
    }
    assert!(
        min_stride >= 0.28,
        "桶级隐含步幅 {min_stride:.3}m 掉进厘米级穿帮（真机最低 0.50）"
    );

    // 平均配速贴目标（±10%）
    let v_mean = r.speeds.iter().sum::<f64>() / r.speeds.len() as f64;
    let v0 = real_len / total_sec as f64;
    assert!(
        (v_mean - v0).abs() / v0 < 0.10,
        "平均速度 {v_mean:.3} vs 目标 {v0:.3} 偏差超 10%——k 标定失准"
    );
}

fn straight_track(n: usize, sec: i64) -> Vec<(f64, f64, i64)> {
    let step_t = sec * 1000 / (n as i64 - 1);
    (0..n)
        .map(|i| {
            let t = if i == n - 1 {
                sec * 1000
            } else {
                i as i64 * step_t
            };
            (30.5 + i as f64 * 4.5e-5, 104.0, 1_730_000_000_000 + t)
        })
        .collect()
}

fn params() -> SimParams {
    SimParams {
        total_distance_m: 2000.0,
        total_sec: 720,
        start_ms: 1_730_000_000_000,
        target_steps: None,
        ..Default::default()
    }
}

#[test]
fn produces_self_consistent_stream() {
    let pts = straight_track(400, 720);
    let r = simulate(&pts, &params()).unwrap();
    assert_eq!(r.speeds.len(), pts.len() - 1);
    let errs = validate(&r, &params());
    assert!(errs.is_empty(), "自洽性检查失败: {errs:?}");
}

#[test]
fn total_steps_is_physically_derived() {
    let pts = straight_track(400, 720);
    let r = simulate(&pts, &params()).unwrap();
    // 720s / 60 = 12 分钟，平均步频应落在 140~210
    assert!(
        (140.0..=215.0).contains(&r.avg_cadence),
        "平均步频 {:.1} 不合理",
        r.avg_cadence
    );
    // 12 分钟 × 170 步/分 ≈ 2040 步
    assert!(
        (1700..=2600).contains(&r.total_steps),
        "总步数 {} 不合理",
        r.total_steps
    );
}

#[test]
fn target_steps_is_respected() {
    let pts = straight_track(400, 720);
    let mut p = params();
    p.target_steps = Some(2300);
    let r = simulate(&pts, &p).unwrap();
    assert_eq!(r.total_steps, 2300);
    let sum: i32 = r.step_buckets.iter().map(|b| b.steps_num).sum();
    assert_eq!(sum, 2300, "分桶和必须等于总数");
}

#[test]
fn buckets_are_not_white_noise() {
    let pts = straight_track(400, 720);
    let r = simulate(&pts, &params()).unwrap();
    let counts: Vec<f64> = r
        .step_buckets
        .iter()
        .map(|b| f64::from(b.steps_num))
        .collect();

    // 用 lag-1 自相关判断时间相关性——这是唯一能区分「有惯性」和「白噪声」的量。
    // 相邻差值小并不代表有相关性：白噪声的相邻差也小（因为都围着均值转）。
    let r1 = crate::track::kinematics::lag1_autocorr(&counts);
    let bound = crate::track::kinematics::noise_upper_bound(counts.len());
    assert!(
        r1 > bound,
        "分桶步数 lag-1 自相关 {r1:.3} 未超过白噪声上界 {bound:.3}"
    );
}

/// 步数分桶之间不该完全独立，但也不该锁死（那会导致总步数对不上）。
#[test]
fn bucket_steps_sum_to_total() {
    let pts = straight_track(400, 720);
    let r = simulate(&pts, &params()).unwrap();
    let sum: i64 = r.step_buckets.iter().map(|b| i64::from(b.steps_num)).sum();
    assert_eq!(sum, i64::from(r.total_steps), "分桶步数之和必须等于总步数");
}

#[test]
fn rejects_degenerate_input() {
    assert!(simulate(&[], &params()).is_err());
    let mut p = params();
    p.total_sec = 0;
    assert!(simulate(&straight_track(10, 100), &p).is_err());
}

/// 步幅口径护栏：步频桶的隐含步幅（桶位移 ÷ 桶步数）不得掉到厘米级。
/// 步行深谷桶的隐含步幅 ~0.19m（真机慢走同款），起步压缩段厘米级
/// 是真机同款形态不拦；只有病态桶（位移趋零、步数照常）会被封顶。
#[test]
fn step_bucket_implied_stride_has_floor() {
    let pts = straight_track(900, 2170); // 36 分钟 / ~4.5km
    let sp = SimParams {
        total_distance_m: 4490.0,
        total_sec: 2170,
        start_ms: 1_730_000_000_000,
        target_steps: None,
        seed: 11,
        kin: KinParams {
            walk_gain: 1.0,
            ..Default::default()
        },
        v_floor: 0.5,
        v_ceil: 6.0,
    };
    let r = simulate(&pts, &sp).unwrap();
    let mut min_stride = f64::INFINITY;
    for (b, sb) in r.step_buckets.iter().zip(r.speed_buckets.iter()).skip(34) {
        if b.steps_num > 3 {
            let s = sb.distance / f64::from(b.steps_num);
            min_stride = min_stride.min(s);
        }
    }
    assert!(
        min_stride >= 0.15,
        "起步窗口外最小隐含步幅 {min_stride:.3}m 低于 0.15，步幅图会出现异常尖刺"
    );
}

// ---- merged from former `mod time_precision_tests` ----

/// 相邻采样点必须至少相隔 1 秒。
///
/// 报文 totalTime 单位是秒，不足 1 秒的间隔反解后会把两个点压成同一
/// 时刻——自检报 TRACK_TIME_ORDER，服务端看到 0 时长段。
#[test]
fn segments_are_at_least_one_second() {
    let n = 273;
    let pts: Vec<(f64, f64)> = (0..n)
        .map(|i| (31.2304 + i as f64 * 7.0 / 111_320.0, 101.4737))
        .collect();
    let (times, _, _) = retime(
        &pts,
        720,
        1_790_000_000_000,
        42,
        &KinParams::default(),
        1.39,
        8.33,
    );
    assert_eq!(times.len(), n);
    for w in times.windows(2) {
        let dt = w[1] - w[0];
        assert!(dt >= 1000, "间隔 {dt}ms < 1 秒，报文里会重复");
    }
    // 末点不能被推过总时长
    let span = (times[n - 1] - times[0]) / 1000;
    assert!((span - 720).abs() <= 2, "总时长 {span}s 偏离目标 720s");
}

/// 慢速段也要满足 1 秒下限（这条最容易破）。
#[test]
fn slow_segments_still_have_one_second() {
    let n = 400;
    let pts: Vec<(f64, f64)> = (0..n)
        .map(|i| (31.2304 + f64::from(i) * 5.0 / 111_320.0, 101.4737))
        .collect();
    // 2 公里跑 40 分钟 = 0.83 m/s，接近下限
    let (times, _, _) = retime(
        &pts,
        2400,
        1_790_000_000_000,
        7,
        &KinParams::default(),
        0.5,
        2.0,
    );
    for w in times.windows(2) {
        assert!(w[1] - w[0] >= 1000, "慢速段间隔不足 1 秒");
    }
}
/// 逐点自洽：`v = 步频/60 × 步幅` 每一点都成立（不是均值口径），
/// 步频/步幅都在物理界内；跨多把 seed 打印真机对照统计。
#[test]
fn replay_pointwise_gait_identity_holds_across_seeds() {
    let total_m = 2490.0;
    let total_sec = 1475i64;
    let spec = super::super::StadiumSpec::new(30.5, 104.0).with_lane(1);
    let lap = super::super::lap_length(1);
    let xy = super::super::stadium_track(&spec, total_m / lap, 5.0);
    for off in 0..6i64 {
        let start_ms = 1_765_000_000_000 + off * 86_400_000;
        let seed = start_ms as u64;
        let times =
            super::super::sample_times(total_sec, start_ms, super::super::SAMPLE_INTERVAL_SEC);
        let tps = super::super::sample_by_time(
            &xy,
            &times,
            seed,
            &super::super::KinParams::default(),
            1.0,
            8.0,
            &[],
            &[],
        );
        let pts3: Vec<(f64, f64, i64)> = tps.iter().map(|q| (q.lat, q.lon, q.time_ms)).collect();
        let real_len =
            super::super::geo::path_length(&pts3.iter().map(|q| (q.0, q.1)).collect::<Vec<_>>());
        let sp = SimParams {
            total_distance_m: real_len,
            total_sec,
            start_ms,
            seed,
            ..Default::default()
        };
        let r = simulate(&pts3, &sp).unwrap();
        let errs = validate(&r, &sp);
        assert!(errs.is_empty(), "自洽性检查失败: {errs:?}");
        let mut max_eq = 0.0f64;
        for i in 0..r.speeds.len() {
            let c = r.cadences[i];
            let st = r.strides[i];
            assert!(
                (95.0 - 1e-6..=225.0 + 1e-6).contains(&c),
                "seed+{off} 第 {i} 点步频 {c:.2} 越界"
            );
            assert!(
                (STRIDE_MIN_M - 1e-6..=STRIDE_MAX_M + 1e-6).contains(&st),
                "seed+{off} 第 {i} 点步幅 {st:.3} 越界"
            );
            let recon = c / 60.0 * st;
            max_eq = max_eq.max((recon - r.speeds[i]).abs());
        }
        assert!(
            max_eq < 1e-6,
            "seed+{off} 逐点等式最大偏差 {max_eq:.3e} m/s（步频×步幅 ≠ 速度）"
        );
        let cmean = r.cadences.iter().sum::<f64>() / r.cadences.len() as f64;
        let cmin = r.cadences.iter().copied().fold(f64::MAX, f64::min);
        let cmax = r.cadences.iter().copied().fold(0.0, f64::max);
        let smin = r.strides.iter().copied().fold(f64::MAX, f64::min);
        let smax = r.strides.iter().copied().fold(0.0, f64::max);
        let red = r.speeds.iter().filter(|&&v| v < 1.11).count();
        let fast = r.speeds.iter().filter(|&&v| v > 3.2).count();
        println!(
            "[seed+{off}] 步频 均值{cmean:.1} [{cmin:.1},{cmax:.1}] 步幅 [{smin:.3},{smax:.3}] 红刺{red}/{} 快速段{fast} 总步数{}",
            r.speeds.len(),
            r.total_steps
        );
    }
}

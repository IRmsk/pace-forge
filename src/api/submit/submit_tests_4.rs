/// 起步窗口与段里程自洽：整条链条（规划 → 压平 → 报点 → 分段）走一遍。
///
/// 这条守的是上一轮那个真实缺陷：字段清零了，但**几何没动**——起步 86 秒
/// 里匀速跑掉了 15% 的里程，首段 `distance` 虚高到 250m 量级（真机 18.4m），
/// 而且段表加起来和 `totalDis` 对不上（实测 1559.8m vs 1833.5m）。
///
/// 六条断言对应六条实测基准，数字全部来自真机 rrid 1200000001
/// （555 秒 / 1683.83m / 114 点 / 25 段）。
#[test]
fn startup_window_and_segment_distance_sum() {
    use crate::track::{
        KinParams, PlanRequest, SimParams, compress_startup, path_length, plan, retime,
        simulate,
    };
    use rand::SeedableRng;

    let dur = 555i64;
    let want_m = 1683.83f64;
    let start = REAL_FLAG;

    // ① 规划：无打卡点 → 合成环点（和 flow 的规划支路同一套）
    let req = PlanRequest {
        center_lat: 47.3801,
        center_lng: 103.9521,
        checkpoints: Vec::new(),
        total_distance_m: want_m,
        total_sec: dur,
        start_ms: start,
        sport_type: 1,
        sample_step_m: 5.0,
        end: None,
    };
    let mut rng = rand::rngs::StdRng::seed_from_u64(2026);
    let planned = plan(&req, &mut rng).expect("规划");
    let xy: Vec<(f64, f64)> = planned.points.iter().map(|p| (p.lat, p.lon)).collect();

    // ② 时间轴：按压平前的几何分配（压平只动坐标，不动时间戳）
    let (times, _, _) = retime(
        &xy,
        dur,
        start,
        start as u64,
        &KinParams::default(),
        1.0,
        8.0,
    );
    let mut track: Vec<TrackPoint> = xy
        .iter()
        .zip(&times)
        .map(|((a, b), t)| TrackPoint {
            lat: *a,
            lon: *b,
            time_ms: *t,
        })
        .collect();

    // ③ 起步窗口压平
    compress_startup(&mut track, start, dur, None, &[]);
    let real_len =
        path_length(&track.iter().map(|q| (q.lat, q.lon)).collect::<Vec<_>>()).round() as i64;

    // ④ 步态合成 + 报文
    let timed: Vec<(f64, f64, i64)> = track.iter().map(|q| (q.lat, q.lon, q.time_ms)).collect();
    let sim = simulate(
        &timed,
        &SimParams {
            total_distance_m: real_len as f64,
            total_sec: dur,
            start_ms: start,
            seed: start as u64,
            ..Default::default()
        },
    )
    .expect("合成");
    let mut p = params_parity_regression_tests();
    p.total_distance_m = real_len;
    p.total_steps = sim.total_steps;
    let sub = build(&p, &track, &[], &sim).expect("build");
    let pts = sub.points.clone();
    let segs = build_segments_from_points(&pts, start, i64::from(sim.total_steps));

    let dur_of =
        |s: &Value| (s["endTime"].as_i64().unwrap() - s["startTime"].as_i64().unwrap()) / 1000;
    let last_dis = pts.last().unwrap()["totalDis"].as_f64().unwrap();
    let sum_d: f64 = segs.iter().map(|s| s["distance"].as_f64().unwrap()).sum();

    // ① Σ段距离 == 末点 totalDis（≤0.5%），且报文 totalDis 同源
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

    // ② 首段 state==131072，其余 0
    assert_eq!(segs[0]["state"], 131_072, "首段 state 必须是 0x20000");
    assert!(
        segs[1..].iter().all(|s| s["state"] == 0),
        "非首段 state 必须是 0"
    );

    // ③ 段间无缝、末段对齐终点
    for w in segs.windows(2) {
        assert_eq!(w[0]["endTime"], w[1]["startTime"], "相邻段之间不能有缝隙");
    }
    assert_eq!(
        segs.last().unwrap()["endTime"].as_i64().unwrap(),
        start + dur * 1000,
        "末段 endTime 必须等于 stopTime"
    );

    // ④ 首段时长 ≈ 起步窗口（±2s）；其后严格 20s，末段是余数
    let first_dur = dur_of(&segs[0]);
    let want_first = crate::track::startup_sec(dur);
    assert!(
        (first_dur - want_first).abs() <= 2,
        "首段时长 {first_dur}s 与起步窗口 {want_first}s 差超过 2 秒"
    );
    for (i, s) in segs.iter().enumerate().skip(1).take(segs.len() - 2) {
        assert_eq!(dur_of(s), 20, "第 {i} 段必须严格 20 秒");
    }
    let tail_dur = dur_of(segs.last().unwrap());
    assert!(
        (1..=20).contains(&tail_dur),
        "末段应是 ≤20 秒的余数，实际 {tail_dur}s"
    );

    // ⑤ 首段距离的**上界**——真机 18.4/1683.83 = 1.1%，这里放到 5%。
    //
    // 1.1% 这个比例不能当硬指标：它要求窗口内每点只挪 0.36m，`totalDis`
    // 是整数米，差值为 0 的点配速就成 0，App 配速图开头整段没有线。
    // 真机窗口内是 0.76m/点（18 点 13.6m），首段照样落在 1.1%，因为它的
    // 窗口比我短。两个目标在 2km 路线上不能同时满足，取用户看得见的那
    // 个：每点 ≥0.9m（≈89 分/km，真机 91'），首段里程放宽到 5%。
    let first_dis = segs[0]["distance"].as_f64().unwrap();
    let want_dis = last_dis * 0.011;
    assert!(
        first_dis <= last_dis * 0.05,
        "首段距离 {first_dis:.2}m 超过总里程 5%（真机比例 {want_dis:.2}m）"
    );

    // ⑥ 起步窗口内的点：speed / bdS / avgSpeed / stepDistance 全 0
    let times_ms: Vec<i64> = track.iter().map(|q| q.time_ms).collect();
    let su = crate::track::startup_point_count(&times_ms, start, dur);
    assert!(su >= 2, "起步窗口至少 2 个点，实际 {su}");
    assert!(
        (su as f64 / pts.len() as f64) < 0.25,
        "起步窗口占了 {:.1}% 的点，太多",
        su as f64 / pts.len() as f64 * 100.0
    );
    // 起步窗口内四项全 0（evidence rrid 1200000001 前 18 点的口径）。
    //
    // 中间一度改成「按几何小速度算」让配速图开头有线，实测窗口内
    // 0.15 m/s 折成 110 分/km 级配速，把 App 配速图纵轴顶到 156'~160'
    // /km、整张图压成一条底线（#3/#4 反馈截图）——比「开头 ~90 秒没线」
    // （真机记录同样没线，GPS 未锁定）更显眼，已回退。
    for (i, q) in pts.iter().take(su).enumerate() {
        for k in ["speed", "bdS", "avgSpeed", "stepDistance"] {
            assert_eq!(q[k].as_f64().unwrap(), 0.0, "第 {i} 点 {k} 应为 0");
        }
    }
    assert!(
        pts[su]["speed"].as_f64().unwrap() > 0.0,
        "出起步窗口后速度必须起来"
    );
    // 窗口内的位移必须很小（旧样本 86 秒 18.4m；当前窗口 40 秒、预算 1.1%），
    // 不能还是匀速
    let in_window_dis = pts[su - 1]["totalDis"].as_f64().unwrap();
    assert!(
        in_window_dis < last_dis * 0.03,
        "起步窗口内走了 {in_window_dis:.1}m，超过总里程的 3%：几何没压平"
    );
}

/// 点位：flag 全同、lat/lng 恒 -1.0、无 steps、取值落在真机区间。
#[test]
fn points_match_real_device_fields() {
    let (p, _t, pts, _segs, _laps) = build_all();

    // ① flag 全点唯一值只有 1 个
    let flags: std::collections::HashSet<i64> =
        pts.iter().map(|q| q["flag"].as_i64().unwrap()).collect();
    assert_eq!(flags.len(), 1, "所有点的 flag 必须同值，实际 {flags:?}");
    assert!(flags.contains(&p.start_time_ms), "flag 应是整场起始戳");

    for (i, q) in pts.iter().enumerate() {
        // ② lat/lng 恒 -1.0
        assert_eq!(q["lat"].as_f64().unwrap(), -1.0, "第 {i} 点 lat != -1.0");
        assert_eq!(q["lng"].as_f64().unwrap(), -1.0, "第 {i} 点 lng != -1.0");
        // ③ 没有 steps 字段
        assert!(q.get("steps").is_none(), "第 {i} 点多了 steps 字段");
        // ④ 真机区间
        let c = q["count"].as_i64().unwrap();
        assert!((40..=53).contains(&c), "第 {i} 点 count={c}");
        let r = q["radius"].as_f64().unwrap();
        assert!((1.4..=2.3).contains(&r), "第 {i} 点 radius={r}");
        let a = q["bdA"].as_f64().unwrap();
        assert!((142.0..=158.5).contains(&a), "第 {i} 点 bdA={a}");
        let b = q["bdD"].as_f64().unwrap();
        assert!((0.0..360.0).contains(&b), "第 {i} 点 bdD={b}");
        let qn = q["queueNum"].as_i64().unwrap();
        assert!((0..=24).contains(&qn), "第 {i} 点 queueNum={qn}");
        let st = q["state"].as_i64().unwrap();
        assert!(
            [1, 2, 3].contains(&st),
            "第 {i} 点 state={st} 不在真机三态里"
        );
        let ty = q["type"].as_i64().unwrap();
        assert!(
            [0, 3, 5, 6].contains(&ty),
            "第 {i} 点 type={ty} 不在真机取值集合里"
        );
    }

    // ⑤ radius / count 都必须有抖动，不能是常量
    let rad: std::collections::HashSet<i64> = pts
        .iter()
        .map(|q| (q["radius"].as_f64().unwrap() * 100.0) as i64)
        .collect();
    assert!(rad.len() >= 4, "radius 只有 {} 种取值，等于常量", rad.len());
    let cnt: std::collections::HashSet<i64> =
        pts.iter().map(|q| q["count"].as_i64().unwrap()).collect();
    assert!(cnt.len() >= 6, "count 只有 {} 种取值，等于常量", cnt.len());

    // ⑥ id 从一个大整数起、连续递增（真机 3516~3629）
    let ids: Vec<i64> = pts.iter().map(|q| q["id"].as_i64().unwrap()).collect();
    assert!(ids[0] >= 3000, "点 id 起点要在大整数区间，实际 {}", ids[0]);
    assert!(
        ids.windows(2).all(|w| w[1] == w[0] + 1),
        "点 id 必须连续递增"
    );

    // ⑦ 首点 speed / bdS 都是 0.0（真机首点如此）；
    //    **不是** bdS == speed/3.6 —— 那是把配速当 km/h 的错口径
    //    （AUDIT-round A2）。真机的不变量是 speed × avgSpeed = 1000/60。
    assert_eq!(pts[0]["speed"].as_f64().unwrap(), 0.0, "首点 speed 应为 0");
    assert_eq!(pts[0]["bdS"].as_f64().unwrap(), 0.0, "首点 bdS 应为 0");
    for (i, q) in pts.iter().enumerate() {
        let sp = q["speed"].as_f64().unwrap();
        let av = q["avgSpeed"].as_f64().unwrap();
        let bs = q["bdS"].as_f64().unwrap();
        if av <= 0.0 {
            assert_eq!(sp, 0.0, "第 {i} 点 avgSpeed=0 但 speed={sp}");
            assert_eq!(bs, 0.0, "第 {i} 点 avgSpeed=0 但 bdS={bs}");
            continue;
        }
        let want = 1_000.0 / (60.0 * av);
        assert!(
            (sp - want).abs() <= want * 0.01 + 0.01,
            "第 {i} 点 speed={sp} 应为配速 {want:.4}（avgSpeed={av} m/s）"
        );
        let gap = (bs - av).abs();
        assert!(
            gap <= 3.2,
            "第 {i} 点 bdS={bs} 与 avgSpeed={av} 差 {gap:.2}，量纲不是一个东西"
        );
    }

    // ⑧ 起步窗口的 speed / bdS / avgSpeed / stepDistance 全是 0
    //    （真机前 18 点如此：GPS 刚锁定，还没进测速窗口）
    //
    // 窗口按**时间戳**数（与生产链路同一口径），不再用点数比例估算：
    // 估算口径在采样间隔抖动时会切偏一两个点，测试和生产就对不上。
    let su = {
        let times: Vec<i64> = _t.iter().map(|q| q.time_ms).collect();
        crate::track::startup_point_count(&times, p.start_time_ms, p.total_time_sec)
    };
    assert!(su >= 2, "起步窗口至少 2 个点");
    // 窗口内四项全 0（evidence rrid 1200000001 前 18 点的口径）。
    // 曾经改成「按几何小速度算」让配速图开头有线，实测把 App 纵轴顶到
    // 156'~160'/km、整图压扁，比开头断线（真机记录同样断）更糟，已回退。
    for (i, q) in pts.iter().take(su).enumerate() {
        for k in ["speed", "bdS", "avgSpeed", "stepDistance"] {
            assert_eq!(q[k].as_f64().unwrap(), 0.0, "第 {i} 点 {k} 应为 0");
        }
        // 新版真机起步段没有 -1 灰点，窗口内除首点(5)外一律 0
        if i > 0 {
            assert_eq!(
                q["type"].as_i64(),
                Some(0),
                "第 {i} 点：新版真机起步段是 0，不该再有 -1，实际 {:?}",
                q["type"]
            );
        }
    }
    assert!(
        pts[su]["speed"].as_f64().unwrap() > 0.0,
        "出起步窗口后速度要起来"
    );

    // ⑨ 类型分布要有 -1 灰点、状态要有收尾段
    let mut types = std::collections::HashMap::new();
    let mut states = std::collections::HashMap::new();
    for q in &pts {
        *types.entry(q["type"].as_i64().unwrap()).or_insert(0) += 1;
        *states.entry(q["state"].as_i64().unwrap()).or_insert(0) += 1;
    }
    // 新版真机（104 点）{0: 101, 3: 1, 5: 1, 6: 1}：没有 -1 灰点
    assert_eq!(
        types.get(&-1).copied().unwrap_or(0),
        0,
        "新版真机不发 -1 灰点: {types:?}"
    );
    assert_eq!(
        types.get(&2).copied().unwrap_or(0),
        0,
        "新版真机不发 type=2: {types:?}"
    );
    assert_eq!(
        types.get(&7).copied().unwrap_or(0),
        0,
        "新版真机不发 type=7: {types:?}"
    );
    assert!(
        states.get(&3).copied().unwrap_or(0) >= pts.len() / 5,
        "收尾段太少: {states:?}"
    );
    assert!(
        states.get(&1).copied().unwrap_or(0) > states.get(&3).copied().unwrap_or(0),
        "运动段应占多数: {states:?}"
    );
}

/// 圈数据的海拔基准跟着点位走（真机 endAltAbs 146.6，不是两千多）。
#[test]
fn laps_altitude_follows_real_elevation() {
    let (p, _t, pts, _segs, laps) = build_all();
    assert!(!laps.is_empty(), "1683m 至少要切 1 圈");

    // 全程累计爬升必须与真机同量级。2026-12-14 真机记录（60.3m 量程、
    // 2.49km）正增量 ≈104m/km；默认区间 142~158（16m）把模板压到 0.27 倍，
    // 再取前 555 秒段（起步陡升 + 平缓起伏）实测 20.4m/km。旧的 37.4 m/km
    // 来自 2025-10 的 555 秒样本（第四代值噪声合成），不再作参照。
    let asc: f64 = pts
        .windows(2)
        .map(|w| (w[1]["bdA"].as_f64().unwrap() - w[0]["bdA"].as_f64().unwrap()).max(0.0))
        .sum();
    let last_dis = pts.last().unwrap()["totalDis"].as_f64().unwrap();
    let per_km = asc / (last_dis / 1000.0);
    assert!(
        (15.0..=60.0).contains(&per_km),
        "每公里累计爬升 {per_km:.1}m，偏离真机模板在 16m 量程下的量级（≈20m/km）"
    );
    for l in &laps {
        let abs = l["endAltAbs"].as_f64().unwrap();
        assert!(
            (140.0..=160.0).contains(&abs),
            "endAltAbs={abs} 不在真机海拔区间（东北某平原校区 ~145m）"
        );
        let gain = l["elevationGain"].as_f64().unwrap();
        assert!(
            (5.0..=80.0).contains(&gain),
            "elevationGain={gain} 量级不对（真机单圈 25.9 / 37.1）"
        );
        assert_eq!(l["flag"], p.start_time_ms, "圈 flag 也是整场起始戳");
    }
    // 圈步数和必须等于总步数
    let sum: i64 = laps.iter().map(|l| l["step"].as_i64().unwrap()).sum();
    assert_eq!(sum, i64::from(p.total_steps), "圈步数和 != totalSteps");
}

// ---- merged from former `mod mark_match_tests` ----

/// 沿经度方向等间距造一条直线轨迹（纬度 0，1 度经度 ≈ 111320m）。
fn line_track(n: usize, step_m: f64) -> Vec<TrackPoint> {
    (0..n)
        .map(|i| TrackPoint {
            lat: 0.0,
            lon: i as f64 * step_m / 111_320.0,
            time_ms: i as i64 * 5_000,
        })
        .collect()
}

/// 线下点偏离轨迹的纬度偏移（米 → 度）。
fn off_line(m: f64) -> f64 {
    m / 111_320.0
}

#[test]
fn reserved_start_point_falls_to_next_sample() {
    // 起点压在第一个打卡点上：0 号采样被起点占住，只能往后挪一个点。
    let track = line_track(10, 5.5);
    let reserved: HashSet<usize> = [0].into_iter().collect();
    let m = match_checkpoints(&track, &[(0.0, 0.0)], &reserved, false);
    assert_eq!(m.len(), 1);
    match m[0] {
        MarkMatch::Hit { index, dist_m } => {
            assert_eq!(index, 1, "0 号被占，应命中 1 号");
            assert!(dist_m < FIXED_POINT_HIT_M, "命中距离 {dist_m} 应在 10m 内");
        }
        other => panic!("应为 Hit，实际 {other:?}"),
    }
}

#[test]
fn two_checkpoints_can_share_one_sample() {
    // 间距 15m，两个点位都只够得着 3 号采样：这是「App 少画一个点」的
    // 已知情形，匹配结果必须如实报同一下标，而不是悄悄错开。
    let track = line_track(10, 15.0);
    let a = (0.0, 3.0 * 15.0 / 111_320.0);
    let b = (3.0 / 111_320.0, 3.0 * 15.0 / 111_320.0); // 偏 3m
    let m = match_checkpoints(&track, &[a, b], &HashSet::new(), false);
    let idx: Vec<usize> = m.iter().filter_map(|x| x.index()).collect();
    assert_eq!(idx, vec![3, 3], "两个点位应命中同一个采样下标");
}

#[test]
fn far_point_relaxes_by_default_and_reports_missing_when_strict() {
    // 点位离线 60m：默认放开半径兜底（Relaxed，距离如实报），
    // 严格模式必须报缺失，绝不悄悄偏标。
    let track = line_track(20, 5.5);
    let pt = (off_line(60.0), 10.0 * 5.5 / 111_320.0);
    let relaxed = match_checkpoints(&track, &[pt], &HashSet::new(), false);
    match relaxed[0] {
        MarkMatch::Relaxed { dist_m, .. } => {
            assert!(
                (dist_m - 60.0).abs() < 1.5,
                "偏出距离应约 60m，实际 {dist_m}"
            );
        }
        other => panic!("默认应 Relaxed，实际 {other:?}"),
    }
    let strict = match_checkpoints(&track, &[pt], &HashSet::new(), true);
    assert_eq!(strict[0], MarkMatch::Missing(MissReason::StrictRadius));
}

#[test]
fn partial_missing_keeps_point_alignment() {
    // 三个点里第二个离线 80m：结果必须仍是 3 项，且 fixed[1] 对的是
    // 那个没命中的点——旧的 Vec<usize> 在这里会整体错位。
    let track = line_track(20, 5.5);
    let on = |i: usize| (0.0, i as f64 * 5.5 / 111_320.0);
    let coords = [on(2), (off_line(80.0), on(5).1), on(8)];
    let m = match_checkpoints(&track, &coords, &HashSet::new(), true);
    assert_eq!(m.len(), 3, "没命中的点也要占一位");
    assert!(matches!(m[0], MarkMatch::Hit { index: 2, .. }));
    assert_eq!(m[1], MarkMatch::Missing(MissReason::StrictRadius));
    assert!(matches!(m[2], MarkMatch::Hit { index: 8, .. }));
}

#[test]
fn empty_inputs_are_explicit() {
    let track = line_track(5, 5.5);
    assert!(match_checkpoints(&track, &[], &HashSet::new(), false).is_empty());
    let m = match_checkpoints(&[], &[(0.0, 0.0)], &HashSet::new(), false);
    assert_eq!(m[0], MarkMatch::Missing(MissReason::EmptyTrack));
}

// ---- merged from former `mod issue37_tests` ----

/// auto：服务端标了必经点 → 保留 ≥1 个 1、≥2 个 0。
#[test]
fn auto_keeps_one_fixed_and_two_normal() {
    let out = auto_fixed_marks(&[0, 0, 0, 1, 0]);
    assert_eq!(out, vec![0, 0, 0, 1, 0]);
    assert!(out.iter().filter(|&&v| v == 1).count() >= 1);
    assert!(out.iter().filter(|&&v| v == 0).count() >= 2);
}

/// auto：服务端没标必经点 → 全 0。
#[test]
fn auto_all_normal_when_server_none_fixed() {
    assert_eq!(auto_fixed_marks(&[0, 0, 0, 0, 0]), vec![0; 5]);
}

/// auto：服务端全标 1 → 降级出 ≥2 普通点但保留 ≥1 必经点。
#[test]
fn auto_demotes_when_all_fixed() {
    let out = auto_fixed_marks(&[1, 1, 1, 1, 1]);
    assert!(out.iter().filter(|&&v| v == 1).count() >= 1, "保留必经点");
    assert!(out.iter().filter(|&&v| v == 0).count() >= 2, "保证普通点");
}

/// 默认模式为 auto（issue #37），不再默认全 0。
#[test]
fn default_mode_is_auto() {
    assert_eq!(fixed_point_mode(), FixedPointMode::Auto);
    assert!(!force_normal_point());
}

/// 配置映射等价性：run.fixed_point 三态 → FixedPointMode / force_normal_point，
/// 旧 env 解析词汇的映射语义逐一对齐（词汇表本身在 pace-forge-config 测）。
#[test]
fn fixed_point_maps_from_config() {
    let set = |fp: crate::config::FixedPoint| {
        crate::config::Guard::replace(crate::config::Config {
            run: crate::config::Run {
                fixed_point: fp,
                ..Default::default()
            },
            ..Default::default()
        })
    };
    let g = set(crate::config::FixedPoint::AllNormal);
    assert_eq!(fixed_point_mode(), FixedPointMode::AllNormal);
    assert!(force_normal_point(), "all0 等价于旧 FORCE_NORMAL_POINT=1");
    drop(g);

    let g = set(crate::config::FixedPoint::FollowServer);
    assert_eq!(fixed_point_mode(), FixedPointMode::FollowServer);
    assert!(
        !force_normal_point(),
        "server 等价于旧 FORCE_NORMAL_POINT=0"
    );
    drop(g);

    assert_eq!(
        fixed_point_mode(),
        FixedPointMode::Auto,
        "Guard 撤销后回落默认"
    );
}

/// 配置映射等价性：run.pt_scheme 显式 old/new 覆盖 auto 的分流。
#[test]
fn point_type_scheme_maps_from_config() {
    let set = |ps: crate::config::PtScheme| {
        crate::config::Guard::replace(crate::config::Config {
            run: crate::config::Run {
                pt_scheme: ps,
                ..Default::default()
            },
            ..Default::default()
        })
    };
    let g = set(crate::config::PtScheme::Old);
    assert_eq!(
        point_type_scheme(false),
        PointTypeScheme::WithCheckpointMarks
    );
    drop(g);

    let g = set(crate::config::PtScheme::New);
    assert_eq!(point_type_scheme(true), PointTypeScheme::NewDeviceShape);
    drop(g);

    // auto：按有无必到点分流（与旧 env 未设行为一致）
    assert_eq!(
        point_type_scheme(true),
        PointTypeScheme::WithCheckpointMarks
    );
    assert_eq!(point_type_scheme(false), PointTypeScheme::NewDeviceShape);
}

/// 配置映射等价性：run.run_area_id=Some(-1) → 报文发 -1（旧行为对照），
/// 默认发真实围栏 id。
#[test]
fn payload_run_area_id_maps_from_config() {
    assert_eq!(payload_run_area_id(1668), 1668, "默认发真实围栏 id");
    let _g = crate::config::Guard::replace(crate::config::Config {
        run: crate::config::Run {
            run_area_id: Some(-1),
            ..Default::default()
        },
        ..Default::default()
    });
    assert_eq!(payload_run_area_id(1668), -1);
}

/// 配置映射等价性：run.fixed_strict 严格半径开关。
#[test]
fn fixed_strict_maps_from_config() {
    assert!(!fixed_strict(), "默认不严格");
    let _g = crate::config::Guard::replace(crate::config::Config {
        run: crate::config::Run {
            fixed_strict: true,
            ..Default::default()
        },
        ..Default::default()
    });
    assert!(fixed_strict());
}

// ---- merged from former `mod speed_units_tests` ----

/// **GPS 掉点**的 `speed` 不许是 0（窗口外）。
///
/// 真机在「几乎不动」的采样点上 `speed` 也不是 0：逐点样本（rrid 1200000001）
/// 全表最慢 **260.42 min/km**，App 汇总页那条（19:20 / 6'08"）最慢
/// **364'00"**。我们此前把 v clamp 到 `[0, 6.3]` ⇒ 位移恰好 0 的掉点算出
/// `speed = 0` —— **真机从来没出现过的值**（真机的 0 只出现在起步灰段，
/// 那是「还没进测速窗口」）⇒ 窗口外发 0 就是一条机器指纹。
///
/// 这条守：
/// 1. 掉点的 `speed` 不为 0，且落在真机实测的「几乎静止」档
///    （260~364 min/km）；
/// 2. 起步窗口内仍然是硬 0（这条保护不许把窗口也带上去）。
#[test]
fn gps_dropout_speed_never_zero_outside_startup() {
    // 40 个点、每点 14m；第 30 点与第 29 点同坐标（GPS 冻结 = 位移恰好 0）。
    let n = 40;
    let mut track: Vec<TrackPoint> = (0..n)
        .map(|i| TrackPoint {
            lat: 47.3794,
            lon: 103.9502 + i as f64 * 14.0 / 111_320.0,
            time_ms: 1_790_913_882_164 + i as i64 * 5_000,
        })
        .collect();
    track[30].lon = track[29].lon;
    let start_ms = track[0].time_ms;
    let pts = build_points(&track, &[], start_ms, None).expect("建点");
    // 起步窗口（固定 40 秒）内是硬 0；195 秒的记录按 `startup_sec` 切出 9 个点。
    let total_sec = (track[n - 1].time_ms - start_ms) / 1000;
    let su = crate::track::startup_point_count(
        &track.iter().map(|p| p.time_ms).collect::<Vec<_>>(),
        start_ms,
        total_sec,
    );
    for (i, q) in pts.iter().enumerate().take(su) {
        assert_eq!(
            q["speed"].as_f64().unwrap(),
            0.0,
            "第 {i} 点在起步窗口内，speed 应为 0"
        );
    }
    // 掉点：speed 不为 0，且落在真机实测的「几乎静止」档里。
    let sp = pts[30]["speed"].as_f64().unwrap();
    let av = pts[30]["avgSpeed"].as_f64().unwrap();
    assert!(sp > 0.0, "掉点的 speed 是 0（真机在窗口外从不为 0）");
    assert!(
        (260.0..=364.0).contains(&sp),
        "掉点配速 {sp} 不在真机实测的 260~364 min/km 档"
    );
    assert!(av > 0.0, "掉点的 avgSpeed 是 0");
    // 真机的不变量：speed ≈ 1000/(60·avgSpeed)。
    let want = 1_000.0 / (60.0 * av);
    assert!(
        (sp - want).abs() <= want * 0.01 + 0.01,
        "掉点 speed={sp} 与配速 {want:.4} 不符"
    );
}

/// #37：极小非零位移（算出的速度低于真机最慢档）必须走「几乎静止」兜底，
/// 而不是按 `位移 ÷ 时间` 算出超过真机上限的配速。
///
/// 背景：`step_m <= 0.0` 只覆盖位移精确为零的情况。采样点经吸附/重分配后
/// 会出现 0.017m、0.198m 这类「几乎不动但不为零」的位移，以前会算出
/// 4000+ 分/公里，把 App 配速图纵轴拉高到不可读（真机实测最慢 364）。
///
/// 这里直接构造 `smooth_point_speed` 的输入（纯数据，不经坐标换算），
/// 前 19 段各 14 米、最后一段只有 0.2 米。
#[test]
fn tiny_nonzero_step_uses_still_fallback() {
    let mut items: Vec<Value> = (0..20)
        .map(|i: i32| {
            let dis = if i < 19 {
                f64::from(i) * 14.0
            } else {
                18.0 * 14.0 + 0.2
            };
            json!({"totalDis": dis, "totalTime": i64::from(i) * 5})
        })
        .collect();
    smooth_point_speed(&mut items);
    let sp = items[19]["speed"].as_f64().unwrap();
    assert!(
        (260.0..=364.0).contains(&sp),
        "0.2m/5s 的极小非零位移应走兜底档（260~364），实际配速 {sp}"
    );
}

/// #38：配速与 m/s 互为反算，v=0 时两边都是 0（真机口径，不是 ∞）。
#[test]
fn pace_and_mps_round_trip() {
    let v = MetersPerSec(3.28);
    let p = v.pace();
    assert!((p.0 - 5.0813).abs() < 1e-3, "pace={}", p.0);
    assert!((p.to_mps().0 - 3.28).abs() < 1e-9);
    assert_eq!(MetersPerSec(0.0).pace().0, 0.0);
    assert_eq!(PaceMinPerKm(0.0).to_mps().0, 0.0);
}

/// #38：bdS 是两拍低通，比 avgSpeed 慢一拍；首拍没有上一拍直接取本拍。
#[test]
fn bd_s_is_two_tap_low_pass() {
    let a = SpeedFields::from_mps(MetersPerSec(2.0), MetersPerSec(0.0));
    assert_eq!(a.bd_s, MetersPerSec(2.0), "首拍无上一拍，取本拍");
    let b = SpeedFields::from_mps(MetersPerSec(4.0), MetersPerSec(2.0));
    assert_eq!(b.bd_s, MetersPerSec(3.0), "两拍均值");
    assert_eq!(b.avg_speed, MetersPerSec(4.0));
}

/// #38：序列化位数与真机一致（speed/avgSpeed 4 位、bdS 2 位）。
#[test]
fn json_rounding_matches_device() {
    let sp = SpeedFields::from_mps(MetersPerSec(3.33333), MetersPerSec(3.0));
    assert_eq!(sp.avg_speed_json(), 3.3333);
    assert_eq!(sp.bd_s_json(), 3.17);
    assert_eq!(sp.speed_json(), 5.0);
}

// ---- merged from former `mod fixed_point_serde_tests` ----

fn item() -> FixedPointItem<'static> {
    FixedPointItem {
        lon: 116.396_651,
        lat: 40.020_208,
        is_fixed: 1,
        point_name: "秋实城餐厅",
        glon: 116.390_123_456_789_01,
        glat: 40.018_765_432_109_87,
        position: 189,
        flag: 1_790_913_882_164,
        id: 85,
        is_pass: true,
        state: 0,
    }
}

/// #38 serde 试点：struct 声明顺序 == 报文键序（lon 开头，照 11-11 那版）。
#[test]
fn struct_field_order_is_wire_key_order() {
    let s = serde_json::to_string(&item()).unwrap();
    let v: Value = serde_json::from_str(&s).unwrap();
    let keys: Vec<&str> = v.as_object().unwrap().keys().map(String::as_str).collect();
    assert_eq!(
        keys,
        vec![
            "lon",
            "lat",
            "isFixed",
            "pointName",
            "glon",
            "glat",
            "position",
            "flag",
            "id",
            "isPass",
            "state"
        ]
    );
}

/// #38 serde 试点：与原手拼 `json!` **逐字节一致**（含 f64 的 ryu 表示、
/// camelCase rename、bool 字面量）。这条测试就是「迁移没动报文」的证明。
#[test]
fn struct_bytes_equal_legacy_json_macro() {
    let it = item();
    let legacy = json!({
        "lon": it.lon, "lat": it.lat, "isFixed": it.is_fixed,
        "pointName": it.point_name, "glon": it.glon, "glat": it.glat,
        "position": it.position, "flag": it.flag, "id": it.id,
        "isPass": it.is_pass, "state": it.state,
    });
    assert_eq!(
        serde_json::to_string(&it).unwrap(),
        serde_json::to_string(&legacy).unwrap(),
        "struct 与手拼 json! 的字节必须完全一致"
    );
}

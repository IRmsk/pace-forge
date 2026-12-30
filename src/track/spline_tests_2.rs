/// **诊断**：上报链**每一步**之后，各打卡点的首次经过下标。
///
/// 用 dist=2500 / seed=2 —— 那是 1.1% 起步预算下唯一乱序的组合
/// （上报层首次经过 = [78, 49, 58, 65, 73]，#0 掉到最后）。
#[test]
#[ignore = "诊断用的量具，不是门禁"]
fn diagnose_first_pass_step_by_step() {
    let cps = scrambled();
    let total_sec = 1080i64;
    let dist_m: f64 = std::env::var("DIAG_DIST")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(2500.0);
    let k: u64 = std::env::var("DIAG_SEED")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(2);
    let start_ms = 1_700_000_000_000i64 + (k as i64) * 997;
    let seed = start_ms as u64;

    let show = |tag: &str, p: &[(f64, f64)]| {
        let fp = first_pass(p, &cps, 10.0);
        let ok = fp.windows(2).all(|w| w[0] < w[1]);
        println!("  {tag:22} fp={fp:?} {}", if ok { "✓" } else { "✗乱序" });
    };

    let geom = lap_track_through_with(
        &cps,
        dist_m,
        5.0,
        seed,
        LOOP_ALPHA_DEG,
        LOOP_H_SCALE,
        LOOP_H_REV,
        REVERSAL_EPS,
    );
    println!("=== dist={dist_m} seed={k} 1.1% 预算");
    show("几何环", &geom);
    println!("  几何点数={} 环长≈{:.0}m", geom.len(), {
        let mut s = 0.0;
        for i in 1..geom.len() {
            s += distance(geom[i - 1], geom[i]);
        }
        s
    });
    for (i, cp) in cps.iter().enumerate() {
        let near: Vec<usize> = (0..geom.len())
            .filter(|&j| distance(geom[j], *cp) < 10.0)
            .collect();
        let mut cl: Vec<(usize, usize)> = Vec::new();
        for &j in &near {
            match cl.last_mut() {
                Some(l) if l.1 + 1 == j => l.1 = j,
                _ => cl.push((j, j)),
            }
        }
        println!("    cp#{i} 几何簇={cl:?}");
    }

    let times = super::super::sample_times(total_sec, start_ms, 5.0);
    let mut pts = super::super::sample_by_time_with_ratio(
        &geom,
        &times,
        seed,
        &super::super::kinematics::KinParams::default(),
        1.67,
        7.68,
        &[],
        &cps,
        0.011,
    );
    show("+sample_by_time", &xy_of(&pts));
    println!("    采样点数={}", pts.len());

    super::super::compress_startup_with_ratio(
        &mut pts,
        start_ms,
        total_sec,
        Some(7.68),
        &cps,
        0.011,
    );
    show("+compress_startup", &xy_of(&pts));

    super::super::align_samples_to_checkpoints(&mut pts, &cps);
    show("+align_cp", &xy_of(&pts));

    let snap = super::super::snap_checkpoints(&mut pts, &cps);
    show("+snap_cp", &xy_of(&pts));
    let pinned: Vec<usize> = snap
        .items
        .iter()
        .filter(|s| s.before_m <= super::super::CHECKPOINT_SNAP_MAX_M)
        .map(|s| s.index)
        .collect();
    println!("    snap 明细={:?}", snap.items.len());
    println!("    pinned={pinned:?}");

    let max_gap = crate::api::submit::MAX_POINT_SPEED_MPS * super::super::SAMPLE_INTERVAL_SEC;
    super::super::clamp_sample_gaps(&mut pts, &pinned, max_gap);
    show("+clamp_gaps", &xy_of(&pts));

    super::super::nudge_to_corners(&mut pts, &geom, 12.0, &pinned);
    show("+nudge_corners", &xy_of(&pts));

    super::super::clamp_sample_gaps(&mut pts, &pinned, max_gap);
    show("+clamp_gaps2", &xy_of(&pts));
}

/// **诊断**：`compress_startup` 把打卡点从「窗口内」挪进了「挤在一起」的簇。
///
/// 打印压缩前后的弧长分布、各打卡点在折线上的首次弧长、以及窗口内点
/// 与打卡点的相对位置。
#[test]
#[ignore = "诊断用的量具，不是门禁"]
fn diagnose_compress_startup_arcs() {
    let cps = scrambled();
    let total_sec = 1080i64;
    let dist_m: f64 = std::env::var("DIAG_DIST")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(2500.0);
    let k: u64 = std::env::var("DIAG_SEED")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(2);
    let start_ms = 1_700_000_000_000i64 + (k as i64) * 997;
    let seed = start_ms as u64;

    let geom = lap_track_through_with(
        &cps,
        dist_m,
        5.0,
        seed,
        LOOP_ALPHA_DEG,
        LOOP_H_SCALE,
        LOOP_H_REV,
        REVERSAL_EPS,
    );
    let times = super::super::sample_times(total_sec, start_ms, 5.0);
    let mut pts = super::super::sample_by_time_with_ratio(
        &geom,
        &times,
        seed,
        &super::super::kinematics::KinParams::default(),
        1.67,
        7.68,
        &[],
        &cps,
        0.011,
    );

    // 压缩前的累计弧长
    let mut arc: Vec<f64> = vec![0.0];
    for i in 1..pts.len() {
        arc.push(
            arc[i - 1]
                + super::super::geo::distance(
                    (pts[i - 1].lat, pts[i - 1].lon),
                    (pts[i].lat, pts[i].lon),
                ),
        );
    }
    let total_len = *arc.last().unwrap();
    let su = super::super::startup_point_count(
        &pts.iter().map(|p| p.time_ms).collect::<Vec<_>>(),
        start_ms,
        total_sec,
    );
    println!("=== dist={dist_m} seed={k}");
    println!(
        "  总弧长={total_len:.1}m  采样点={}  起步窗口={su} 点",
        pts.len()
    );
    println!(
        "  压缩前窗口内弧长 arc[{}]={:.1}m（占 {:.2}%）",
        su - 1,
        arc[su - 1],
        arc[su - 1] / total_len * 100.0
    );
    println!("  压缩前窗口内每点弧长前 12 个: {:?}", {
        let v: Vec<f64> = (1..=12)
            .map(|i| (arc[i] - arc[i - 1]) * 1000.0)
            .map(|v| (v / 1000.0 * 1000.0).round() / 1000.0)
            .collect();
        v
    });
    // 压缩后窗口外每点弧长
    println!("  压缩前窗口外每点弧长 (su..su+8): {:?}", {
        let v: Vec<f64> = (su..(su + 8).min(pts.len() - 1))
            .map(|i| ((arc[i + 1] - arc[i]) * 1000.0).round() / 1000.0)
            .collect();
        v
    });

    // 各打卡点在折线上的首次弧长与首次下标
    let xy: Vec<(f64, f64)> = pts.iter().map(|p| (p.lat, p.lon)).collect();
    for (i, cp) in cps.iter().enumerate() {
        let (a, d) = super::super::first_arc_on(&xy, &arc, *cp, 10.0).unwrap_or((-1.0, -1.0));
        let idx = xy.iter().position(|q| distance(*q, *cp) < 10.0);
        println!("  cp#{i} 首次弧长={a:.1}m 下标={:?} 距折线={d:.2}m", idx);
    }

    // 压缩后的窗口内弧长
    super::super::compress_startup_with_ratio(
        &mut pts,
        start_ms,
        total_sec,
        Some(7.68),
        &cps,
        0.011,
    );
    let mut arc2: Vec<f64> = vec![0.0];
    for i in 1..pts.len() {
        arc2.push(
            arc2[i - 1]
                + super::super::geo::distance(
                    (pts[i - 1].lat, pts[i - 1].lon),
                    (pts[i].lat, pts[i].lon),
                ),
        );
    }
    println!(
        "  压缩后窗口内弧长 arc2[{}]={:.1}m（占 {:.2}%）",
        su - 1,
        arc2[su - 1],
        arc2[su - 1] / total_len * 100.0
    );
    let xy2: Vec<(f64, f64)> = pts.iter().map(|p| (p.lat, p.lon)).collect();
    for (i, cp) in cps.iter().enumerate() {
        let idx = xy2.iter().position(|q| distance(*q, *cp) < 10.0);
        println!("  压缩后 cp#{i} 首次下标={:?}", idx);
    }
}

/// 退化输入不能 panic。
#[test]
fn degenerate_inputs_are_safe() {
    assert_eq!(loop_through(&[], 5.0).len(), 0);
    let two = vec![(23.0, 113.0), (23.001, 113.0)];
    assert_eq!(loop_through(&two, 5.0).len(), 2);
    let same = vec![(23.0, 113.0); 3];
    // 三个重合点：环退化成几段同点的折线，不 panic 即可。
    assert!(loop_through(&same, 5.0).len() >= 3);
}

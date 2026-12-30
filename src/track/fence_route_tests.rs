use super::*;

/// 一个 400m × 300m 的矩形围栏（约 12 公顷）。
fn rect_fence() -> Vec<(f64, f64)> {
    let lat0 = 31.2300;
    let lng0 = 101.4700;
    let dlat = 400.0 / m_per_deg_lat(lat0);
    let dlng = 300.0 / m_per_deg_lng(lat0);
    vec![
        (lat0, lng0),
        (lat0, lng0 + dlng),
        (lat0 + dlat, lng0 + dlng),
        (lat0 + dlat, lng0),
    ]
}

/// 三套坐标系混在一个平面上，避让等于白做。
///
/// 河源那组实测：GCJ-02 圈出来的禁区，如果不转 BD-09 直接拿去和轨迹
/// （BD-09）比，位置会偏 950 米——避让一直在跑，绕的是几百米外另一块地，
/// 用户看到的就是「禁区完全没用，挪走也不变」。
#[test]
fn blockers_must_be_normalized_to_bd09() {
    use crate::api::coord::gcj02_to_bd09;
    let gcj = (23.754_392f64, 114.739_237f64);
    let bd = gcj02_to_bd09(gcj.0, gcj.1);
    let shift = crate::track::geo::distance(gcj, bd);
    assert!(
        shift > 500.0,
        "华南一带 GCJ-02 → BD-09 应该有几百米偏移，实测 {shift:.0}m"
    );
    // 用 GCJ 坐标当禁区、BD 坐标当轨迹点时，点根本不在多边形里；
    // 转过来之后才落进去。这条就是「不转换 = 绕错了地方」的最小复现。
    let d = 20.0 / m_per_deg_lat(gcj.0);
    let poly_gcj = vec![
        (gcj.0 - d, gcj.1 - d),
        (gcj.0 - d, gcj.1 + d),
        (gcj.0 + d, gcj.1 + d),
        (gcj.0 + d, gcj.1 - d),
    ];
    let poly_bd: Vec<(f64, f64)> = poly_gcj.iter().map(|&(a, b)| gcj02_to_bd09(a, b)).collect();
    assert!(
        !contains(&poly_gcj, bd.0, bd.1),
        "BD 点不该落在未转换的 GCJ 多边形里"
    );
    assert!(contains(&poly_bd, bd.0, bd.1), "转换之后才落进去");
}

/// `nudge_outside` 只推点、不增删，点数必须保持不变。
///
/// 它跑在等时间采样之后，后面还有一段「按索引把时间戳贴回点位」的映射；
/// 一旦点数变了，时间轴就对不上了。
#[test]
fn nudge_outside_keeps_point_count() {
    let lat0 = 31.2300f64;
    let lng0 = 101.4700f64;
    let d = 12.0 / m_per_deg_lat(lat0);
    let clamp_lng = 20.0 / m_per_deg_lng(lat0);
    let poly = vec![
        (lat0 - d, lng0 - clamp_lng),
        (lat0 - d, lng0 + clamp_lng),
        (lat0 + d, lng0 + clamp_lng),
        (lat0 + d, lng0 - clamp_lng),
    ];
    let mut pts: Vec<(f64, f64)> = (0..=10)
        .map(|i| (lat0, lng0 - clamp_lng + f64::from(i) * clamp_lng / 5.0))
        .collect();
    let before_len = pts.len();
    let moved = super::nudge_outside(&mut pts, std::slice::from_ref(&poly), 2.0);
    assert_eq!(pts.len(), before_len, "点数必须不变，否则时间戳映射会错位");
    assert!(moved > 0, "穿过去的点应该被推动");
    let still_in = pts.iter().filter(|p| contains(&poly, p.0, p.1)).count();
    assert_eq!(still_in, 0, "推完之后不该还有点在禁区里");
}

/// 打卡点回钉会撤销避让——这条钉住顺序问题，防止以后有人以为
/// 「先避让再重采样」就够了。
///
/// 实测：`avoid_blockers` 之后 0 个点在楼里，`resample_with_checkpoints`
/// 打完打卡点变回 6 个。`pin_checkpoints` 是无条件 `insert`，不看禁区。
/// 所以 `flow` 那边在重采样前先把「禁区盖住打卡点」这件事喊出来。
#[test]
fn ordered_pin_keeps_array_order() {
    // 一条正东向的直线路（0→400m）。数组次序是 #0 在 300m 处、#1 在
    // 100m 处偏北 8m（路线只是「擦过」它，并没有真的经过）。服务端下发
    // 的点位经常是这种锯齿序，实测 5 点就是 1→4→3→2。
    let lat0 = 31.2300f64;
    let lng0 = 101.4700f64;
    let mlat = m_per_deg_lat(lat0);
    let mlng = m_per_deg_lng(lat0);
    let path: Vec<(f64, f64)> = (0..=80)
        .map(|i| (lat0, lng0 + (f64::from(i) * 5.0) / mlng))
        .collect();
    let on_line = |east_m: f64| (lat0, lng0 + east_m / mlng);
    let must = vec![on_line(300.0), (lat0 + 8.0 / mlat, lng0 + 100.0 / mlng)];

    // 首过 = 路径点里第一次真正等于该点的下标（回钉插的是精确坐标）
    let first_pass = |track: &[(f64, f64)], p: (f64, f64)| -> i64 {
        track
            .iter()
            .position(|q| distance(*q, p) < 1e-9)
            .map(|x| x as i64)
            .unwrap_or(-1)
    };

    // 无序：各自找全程最近段，#1 被钉在 #0 前面
    let naive = pin_checkpoints(&path, &must);
    let unordered: Vec<i64> = must.iter().map(|p| first_pass(&naive, *p)).collect();
    assert!(
        unordered[1] < unordered[0],
        "前提：无序回钉会把数组次序钉反，实测 {unordered:?}"
    );

    // 有序：后面的点只可能钉得更晚
    let (ordered_path, dists) = pin_checkpoints_in_order(&path, &must, None);
    let ordered: Vec<i64> = must.iter().map(|p| first_pass(&ordered_path, *p)).collect();
    assert!(
        ordered.windows(2).all(|w| w[0] < w[1]),
        "有序回钉后首过次序必须等于数组次序，实测 {ordered:?}"
    );
    assert_eq!(dists.len(), 2);
    assert!(dists[0] < 1.0, "#0 本来就在路上");
    assert!(
        dists[1] > 30.0,
        "这条路线按数组次序走不到 #1，必须如实报距离（调用方据此报警），实测 {:.1}m",
        dists[1]
    );
}

#[test]
fn pin_checkpoints_overrides_blocker_avoidance() {
    let lat0 = 31.2300f64;
    let lng0 = 101.4700f64;
    let mlat = m_per_deg_lat(lat0);
    let mlng = m_per_deg_lng(lat0);

    let path: Vec<(f64, f64)> = (0..=40)
        .map(|i| (lat0, lng0 + (f64::from(i) * 5.0) / mlng))
        .collect();

    let (b0, b1) = (lng0 + 100.0 / mlng, lng0 + 140.0 / mlng);
    let d = 12.0 / mlat;
    let blocker = vec![
        (lat0 - d, b0),
        (lat0 - d, b1),
        (lat0 + d, b1),
        (lat0 + d, b0),
    ];
    // 打卡点正好被禁区盖住
    let must = vec![(lat0, lng0 + 120.0 / mlng)];

    let in_block = |p: &&(f64, f64)| p.0 > lat0 - d && p.0 < lat0 + d && p.1 > b0 && p.1 < b1;

    let avoided = avoid_blockers(&path, &[blocker], 3.0);
    assert_eq!(avoided.iter().filter(in_block).count(), 0, "避让本身有效");

    let sampled = resample_with_checkpoints(&avoided, 5.0, &must, 15.0);
    let back = sampled.iter().filter(in_block).count();
    assert!(
        back > 0,
        "打卡点回钉必然把轨迹拖回禁区；哪天这里变成 0，说明 pin_checkpoints \\
         开始考虑禁区了，flow 里那条警告可以改回「已绕行」"
    );
    // 而且被拖回去的必须包含打卡点本身
    assert!(
        sampled
            .iter()
            .any(|p| (p.0 - must[0].0).abs() < 1e-9 && (p.1 - must[0].1).abs() < 1e-9),
        "打卡点必须真的在结果里，否则打卡会失败"
    );
}

#[test]
fn shrink_pulls_inward() {
    let f = rect_fence();
    let inner = shrink(&f, 20.0);
    assert_eq!(inner.len(), 4);
    // 内缩后面积一定更小
    assert!(polygon_area(&inner) < polygon_area(&f));
    // 中心点仍在内部
    let cy = inner.iter().map(|p| p.0).sum::<f64>() / 4.0;
    let cx = inner.iter().map(|p| p.1).sum::<f64>() / 4.0;
    assert!(contains(&inner, cy, cx));
}

#[test]
fn contains_works() {
    let f = rect_fence();
    let cy = f.iter().map(|p| p.0).sum::<f64>() / 4.0;
    let cx = f.iter().map(|p| p.1).sum::<f64>() / 4.0;
    assert!(contains(&f, cy, cx), "中心在内部");
    assert!(!contains(&f, cy + 1.0, cx), "远处在外面");
}

#[test]
fn scan_gives_paired_intersections() {
    let f = rect_fence();
    let lat = f.iter().map(|p| p.0).sum::<f64>() / 4.0;
    let xs = scan_intersections(&f, lat);
    assert_eq!(xs.len() % 2, 0, "交点必须成对");
    assert!(!xs.is_empty());
}

#[test]
fn route_stays_inside_fence() {
    let f = rect_fence();
    let r = route_in_fence(&f, 2000.0).unwrap();
    // 折线只存转弯顶点，重采样后才是密集轨迹
    assert!(r.points.len() >= 2, "至少要有起终点");

    let dense = resample_with_checkpoints(&r.points, 5.0, &[], 15.0);
    assert!(
        dense.len() > 300,
        "2000m / 5m 应有 400 点左右，实际 {}",
        dense.len()
    );

    // 每个采样点都必须在围栏内
    for p in &dense {
        assert!(contains(&f, p.0, p.1), "轨迹点 {:?} 跑到围栏外了", p);
    }
}

#[test]
fn route_length_close_to_target() {
    let f = rect_fence();
    for want in [800.0, 1500.0, 2000.0, 3000.0] {
        let r = route_in_fence(&f, want).unwrap();
        let err = (r.length_m - want).abs() / want;
        // 闭合回起点的距离要靠迭代收敛，实测能稳定在 2% 以内
        assert!(
            err < 0.06,
            "目标 {want}m 实际 {:.1}m，偏差 {:.1}%",
            r.length_m,
            err * 100.0
        );
    }
}

/// 蛇形换行必须垂直连接，不能斜穿。
///
/// 之前的连接点判断只比较经度（换行时经度本来就相同），导致上一行末端
/// 直接连到本行起点，斜穿整个围栏，总长也全乱。这个 bug 让 1500m 的目标
/// 只能跑出 1329m。
#[test]
fn scan_lines_connect_vertically() {
    let f = rect_fence();
    let inner = shrink(&f, 20.0);
    let (dense, lines) = boustrophedon(&inner, 20.0);
    assert!(lines >= 5, "至少要有几条扫描线");

    // 相邻点要么在同一纬度（同一行内），要么同经度（换行连接）
    for w in dense.windows(2) {
        let dlat = (w[0].0 - w[1].0).abs();
        let dlng = (w[0].1 - w[1].1).abs();
        let same_row = dlat < 1e-9;
        let same_col = dlng < 1e-9 || dlng < 20.0 / m_per_deg_lng(w[0].0) * 2.0;
        assert!(
            same_row || same_col,
            "相邻点既不在同一行也不在同一列，说明斜穿了: {:?} → {:?}",
            w[0],
            w[1]
        );
    }
}

/// 摆动必须在米制下算，不能拿「度」当向量。
///
/// 纬度和经度的度长差 1.65 倍，混着算会把法向指歪——实测把采样点
/// 推到 108km 外，采样点数从 463 炸到 73 万。
#[test]
fn wander_stays_near_path() {
    let path: Vec<(f64, f64)> = (0..=60)
        .map(|i| (31.23, 121.47 + f64::from(i) * 10.0 / m_per_deg_lng(31.23)))
        .collect();
    let w = add_wander(&path, 20.0, 100.0, 7);
    assert_eq!(w.len(), path.len());
    for (a, b) in path.iter().zip(w.iter()) {
        let d = distance(*a, *b);
        assert!(d < 40.0, "摆动把点推了 {d:.0}m，超出振幅量级");
    }
}

/// 重采样不得产生重复点或漏采样。
#[test]
fn resample_has_no_duplicates() {
    let path: Vec<(f64, f64)> = (0..=50)
        .map(|i| (31.23, 121.47 + f64::from(i) * 7.0 / m_per_deg_lng(31.23)))
        .collect();
    let pts = resample_with_checkpoints(&path, 5.0, &[], 15.0);
    assert!(pts.len() > 50, "350m / 5m 至少 70 点，实际 {}", pts.len());
    for w in pts.windows(2) {
        let d = distance(w[0], w[1]);
        assert!(d > 2.0, "出现 {d:.2}m 的重复点");
        assert!(d < 8.0, "间距 {d:.2}m 偏离 5m 太多");
    }
}

/// 沿边界跑必须打卡全中，且里程不能超目标太多。
#[test]
fn lap_route_hits_all_checkpoints() {
    // 400m × 300m 的矩形围栏，周长约 1400m
    let mlat = m_per_deg_lat(31.23);
    let mlng = m_per_deg_lng(31.23);
    let (lat0, lon0) = (31.2304, 101.4737);
    let ring: Vec<(f64, f64)> = vec![
        (lat0, lon0),
        (lat0, lon0 + 400.0 / mlng),
        (lat0 + 300.0 / mlat, lon0 + 400.0 / mlng),
        (lat0 + 300.0 / mlat, lon0),
    ];
    let cps = vec![
        (lat0, lon0 + 200.0 / mlng),
        (lat0 + 300.0 / mlat, lon0 + 200.0 / mlng),
    ];
    let r = route_along_fence(&ring, 1000.0, 20.0, &cps).unwrap();
    assert!(
        r.length_m > 800.0 && r.length_m < 1500.0,
        "长度 {:.0}m 不合理",
        r.length_m
    );
    let dense = resample_with_checkpoints(&r.points, 5.0, &cps, 15.0);
    for c in &cps {
        let near = dense
            .iter()
            .map(|p| distance(*p, *c))
            .fold(f64::MAX, f64::min);
        assert!(near < 0.5, "打卡点离最近轨迹 {near:.2}m");
    }
}

/// 目标超出「3 圈上限」时，报出来的上限必须与实际能生成的长度对得上（#21）。
///
/// 400×300 的矩形内缩 25m 后一圈约 0.9km，3 圈 ≈ 2.7km；目标 15km
/// 无论怎么生成都到不了，日志里那个数就是用户该调到的目标。
#[test]
fn along_fence_capacity_matches_generated_length() {
    let ring = rect_fence();
    let (one_lap, cap) = along_fence_capacity(&ring, 25.0);
    assert!(one_lap > 800.0 && one_lap < 1000.0, "一圈 {one_lap:.0}m");
    assert!((cap - one_lap * MAX_FENCE_LAPS).abs() < 1e-6);
    let r = route_along_fence(&ring, 15_000.0, 25.0, &[]).unwrap();
    assert!(
        r.length_m <= cap * 1.02,
        "实际 {:.0}m 超过报出来的上限 {cap:.0}m",
        r.length_m
    );
    assert!(
        r.length_m > cap * 0.8,
        "实际 {:.0}m 远低于上限 {cap:.0}m，上限报大了",
        r.length_m
    );
}

/// 骨架必须按给定顺序穿过点位——服务端判「按顺序通过所有点位」。
#[test]
fn in_order_route_preserves_sequence() {
    let mlat = m_per_deg_lat(31.23);
    let mlng = m_per_deg_lng(31.23);
    let (lat0, lon0) = (31.2304, 101.4737);
    let fence: Vec<(f64, f64)> = vec![
        (lat0, lon0),
        (lat0, lon0 + 800.0 / mlng),
        (lat0 + 800.0 / mlat, lon0 + 800.0 / mlng),
        (lat0 + 800.0 / mlat, lon0),
    ];
    // 锯齿顺序，不是环形顺序
    let must = vec![
        (lat0 + 600.0 / mlat, lon0 + 700.0 / mlng),
        (lat0 + 500.0 / mlat, lon0 + 200.0 / mlng),
        (lat0 + 300.0 / mlat, lon0 + 100.0 / mlng),
        (lat0 + 550.0 / mlat, lon0 + 650.0 / mlng),
    ];
    let r = route_through_in_order(&fence, 1500.0, &must, 11).unwrap();
    assert!(r.length_m > 1000.0, "长度 {:.0}m 太短", r.length_m);

    // 每个打卡点在路径上的「首次到达索引」必须严格递增
    let mut first_idx = Vec::new();
    for m in &must {
        let idx = r
            .points
            .iter()
            .position(|p| distance(*p, *m) < 5.0)
            .unwrap_or_else(|| panic!("点位 {m:?} 没被穿过"));
        first_idx.push(idx);
    }
    for w in first_idx.windows(2) {
        assert!(w[0] < w[1], "经过顺序错了: {first_idx:?}");
    }
}

#[test]
fn narrow_fence_is_rejected() {
    let lat0 = 31.23;
    let lng0 = 121.47;
    // 5m 宽的窄条
    let f = vec![
        (lat0, lng0),
        (lat0, lng0 + 100.0 / m_per_deg_lng(lat0)),
        (
            lat0 + 5.0 / m_per_deg_lat(lat0),
            lng0 + 100.0 / m_per_deg_lng(lat0),
        ),
        (lat0 + 5.0 / m_per_deg_lat(lat0), lng0),
    ];
    assert!(route_in_fence(&f, 2000.0).is_err(), "太窄应该报错");
}

#[test]
fn resample_keeps_spacing() {
    let path: Vec<(f64, f64)> = (0..=100)
        .map(|i| (31.23, 121.47 + f64::from(i) * 10.0 / m_per_deg_lng(31.23)))
        .collect();
    let pts = resample_with_checkpoints(&path, 5.0, &[], 15.0);
    // 1000m 路径 5m 间隔 → 约 200 点
    assert!((190..=210).contains(&pts.len()), "实际 {} 点", pts.len());
    // 相邻间距应接近 5m
    for w in pts.windows(2) {
        let d = distance(w[0], w[1]);
        assert!((3.0..=7.5).contains(&d), "间距 {d:.1}m 偏离 5m");
    }
}

/// 钉入的打卡点必须精确落在路径上（服务端要求 ≤0.5m）。
#[test]
fn pinned_checkpoints_are_exact() {
    let path: Vec<(f64, f64)> = (0..=100)
        .map(|i| (31.23, 121.47 + f64::from(i) * 10.0 / m_per_deg_lng(31.23)))
        .collect();
    // 三个偏离路径 5~20m 的点
    let cps = vec![
        (
            31.23 + 5.0 / m_per_deg_lat(31.23),
            121.47 + 200.0 / m_per_deg_lng(31.23),
        ),
        (
            31.23 - 20.0 / m_per_deg_lat(31.23),
            121.47 + 600.0 / m_per_deg_lng(31.23),
        ),
        (
            31.23 + 12.0 / m_per_deg_lat(31.23),
            121.47 + 900.0 / m_per_deg_lng(31.23),
        ),
    ];
    let pinned = pin_checkpoints(&path, &cps);
    for cp in &cps {
        let hit = pinned.iter().any(|p| distance(*p, *cp) < 0.01);
        assert!(hit, "打卡点 {cp:?} 没被钉进路径");
    }
    // 原有路径点不能丢
    assert_eq!(pinned.len(), path.len() + cps.len());
}

#[test]
fn checkpoints_get_snapped_onto_path() {
    let path: Vec<(f64, f64)> = (0..=100)
        .map(|i| (31.23, 121.47 + f64::from(i) * 10.0 / m_per_deg_lng(31.23)))
        .collect();
    // 故意放一个偏 8m 的点
    let cp = (
        31.23 + 8.0 / m_per_deg_lat(31.23),
        121.47 + 500.0 / m_per_deg_lng(31.23),
    );
    let pts = resample_with_checkpoints(&path, 5.0, &[cp], 15.0);
    let hit = pts.iter().any(|p| distance(*p, cp) < 0.1);
    assert!(hit, "打卡点应该被吸附到路径上");
}

// ---- merged from former `mod order_debug_tests` ----

/// 真实校区尺度下，按序串点不该产出公里级以外的长度。
#[test]
fn in_order_route_is_sane_for_campus_scale() {
    let mlat = m_per_deg_lat(47.38);
    let mlng = m_per_deg_lng(47.38);
    let (lat0, lon0) = (47.37962, 103.95140);
    // 1020 × 883 m 的围栏
    let fence = vec![
        (lat0, lon0),
        (lat0, lon0 + 1020.0 / mlng),
        (lat0 + 883.0 / mlat, lon0 + 1020.0 / mlng),
        (lat0 + 883.0 / mlat, lon0),
    ];
    // 真实打卡点（相对围栏起点）
    let must = vec![
        (lat0 + 760.0 / mlat, lon0 + 730.0 / mlng),
        (lat0 + 700.0 / mlat, lon0 + 300.0 / mlng),
        (lat0 + 640.0 / mlat, lon0 + 200.0 / mlng),
        (lat0 + 700.0 / mlat, lon0 + 720.0 / mlng),
        (lat0 + 640.0 / mlat, lon0 + 600.0 / mlng),
    ];
    let r = route_through_in_order(&fence, 2000.0, &must, 42).unwrap();
    println!("长度 {:.0}m 点数 {}", r.length_m, r.points.len());
    assert!(
        r.length_m < 8000.0,
        "长度 {:.0}m 明显异常（应为 2000m 量级）",
        r.length_m
    );
    // 每个点都该在围栏附近
    for p in &r.points {
        let d = distance(*p, fence[0]);
        assert!(d < 3000.0, "点 ({:.5},{:.5}) 距围栏 {d:.0}m", p.0, p.1);
    }
}

/// 一个 33m × 33m 的矩形，当作一栋楼（纬度 0 附近，1° ≈ 110574m）。
fn building() -> Vec<(f64, f64)> {
    vec![(0.0, 0.0), (0.0, 0.0003), (0.0003, 0.0003), (0.0003, 0.0)]
}

#[test]
fn point_in_poly_works() {
    let b = building();
    assert!(point_in_poly(&b, (0.00015, 0.00015)), "中心点应在楼内");
    assert!(!point_in_poly(&b, (0.0009, 0.00015)), "楼外点不该判成在内");
    assert!(!point_in_poly(&b, (-0.0001, 0.0)), "边界外不该判成在内");
}

#[test]
fn segment_through_building_is_detected() {
    let b = building();
    // 从左往右横穿
    assert!(seg_crosses_poly((0.00015, -0.0005), (0.00015, 0.0008), &b));
    // 完全在楼外
    assert!(!seg_crosses_poly((0.0009, -0.0005), (0.0009, 0.0008), &b));
}

#[test]
fn avoid_blockers_detours_around_building() {
    let b = building();
    let line = vec![(0.00015, -0.0005), (0.00015, 0.0008)];
    let out = avoid_blockers(&line, std::slice::from_ref(&b), 3.0);
    assert!(
        out.len() > 2,
        "横穿楼体应插入绕行点，实际只有 {} 点",
        out.len()
    );
    // 绕行之后任何一段都不能再穿墙
    for w in out.windows(2) {
        assert!(
            !seg_crosses_poly(w[0], w[1], &b),
            "绕行后仍在穿楼: ({:.6},{:.6}) → ({:.6},{:.6})",
            w[0].0,
            w[0].1,
            w[1].0,
            w[1].1
        );
    }
    // 也不该把点留在楼里
    for p in &out {
        assert!(
            !point_in_poly(&b, *p),
            "点 ({:.6},{:.6}) 仍在楼里",
            p.0,
            p.1
        );
    }
    // 起点终点不能被挪走
    assert_eq!(out.first().unwrap(), line.first().unwrap());
    assert_eq!(out.last().unwrap(), line.last().unwrap());
}

#[test]
fn avoid_blockers_pushes_out_interior_points() {
    let b = building();
    let inside = vec![(0.00012, 0.00012), (0.00018, 0.00018)];
    assert!(point_in_poly(&b, inside[0]));
    let out = avoid_blockers(&inside, std::slice::from_ref(&b), 3.0);
    for p in &out {
        assert!(
            !point_in_poly(&b, *p),
            "点 ({:.6},{:.6}) 没被推出去",
            p.0,
            p.1
        );
    }
    // 推出去的距离不应夸张
    for p in &out {
        let d = distance(*p, (0.00015, 0.00015));
        assert!(d < 200.0, "推得太远 {d:.0}m，可能坐标算错了");
    }
}

#[test]
fn avoid_blockers_is_noop_without_blockers() {
    let line = vec![(0.0, 0.0), (0.001, 0.001)];
    let out = avoid_blockers(&line, &[], 3.0);
    assert_eq!(out, line, "没有障碍时应原样返回");
}

#[test]
fn tiny_degenerate_polys_are_ignored() {
    // Overpass 里很多 way 退化成一个点或一条线，不该参与避让
    let degenerate = vec![vec![(0.0, 0.0), (0.0, 0.000_001), (0.0, 0.000_002)]];
    let line = vec![(0.0, 0.0), (0.001, 0.001)];
    let out = avoid_blockers(&line, &degenerate, 3.0);
    assert_eq!(out, line, "退化多边形应被跳过");
}

#[test]
fn detour_debug_real_coords() {
    // 东北某平原校区校区真实纬度上，一个 30m × 30m 的矩形
    let lat = 47.38255;
    let lng = 103.96670;
    let dy = 15.0 / 111_000.0;
    let dx = 15.0 / (111_000.0 * 0.677); // cos(47.38°) ≈ 0.677
    let poly = vec![
        (lat - dy, lng - dx),
        (lat - dy, lng + dx),
        (lat + dy, lng + dx),
        (lat + dy, lng - dx),
    ];
    // 东西向横穿
    let a = (lat, lng - dx * 3.0);
    let b = (lat, lng + dx * 3.0);
    assert!(seg_crosses_poly(a, b, &poly), "应判定为穿过");
    let r = detour_around(a, b, &poly, 3.0);
    println!("detour 结果 = {:?}", r);
    let out = avoid_blockers(&[a, b], std::slice::from_ref(&poly), 3.0);
    println!("avoid_blockers 输出 {} 点: {:?}", out.len(), out);
    let inside = out.iter().filter(|p| point_in_poly(&poly, **p)).count();
    println!("落在矩形内的点 = {inside}");
    assert!(r.is_some(), "detour_around 返回 None，绕行没生成");
    assert!(out.len() > 2, "avoid_blockers 没插点");
    assert_eq!(inside, 0, "仍有 {inside} 个点落在矩形内");
}

/// 蛇形扫描填充多边形，返回折线点（无障碍版本的薄封装）。
fn boustrophedon(poly: &[(f64, f64)], spacing_m: f64) -> (Vec<(f64, f64)>, usize) {
    boustrophedon_avoiding(poly, spacing_m, &[])
}

/// 闭环路线的收尾段可能比「第一次经过」更贴近靠前的点位（加摆动后由
/// seed 决定）。按序回钉必须取**第一次经过**那条顶点，不能按全程最近
/// 跳到收尾段——否则后面几个点位全被挤到路线末端，拉出几十米的直线。
///
/// 夹具：`campus_fixture.json` + seed `1_700_000_000_000`，目标 2490m。
/// 旧实现把 #2 钉在 396/404（回起点的收尾段擦过 #2，#3~#5 只能钉到
/// 37/86/76m 外）。
#[test]
fn sequential_pin_takes_first_pass_not_closing_leg() {
    let fx: serde_json::Value =
        serde_json::from_str(include_str!("campus_fixture.json")).expect("夹具 JSON");
    let nums = |k: &str| -> Vec<(f64, f64)> {
        fx[k]
            .as_array()
            .unwrap_or_else(|| panic!("夹具缺 {k}"))
            .iter()
            .map(|v| {
                (
                    v["lat"].as_f64().expect("lat"),
                    v["lng"].as_f64().expect("lng"),
                )
            })
            .collect()
    };
    let fence = nums("fence");
    let cps = nums("checkpoints");
    let seed = 1_700_000_000_000u64;
    let route = route_through_in_order(&fence, 2490.0, &cps, seed).expect("串点");
    let wandered = add_wander(&route.points, 6.0, 120.0, seed);
    let (pinned, dists) = resample_with_checkpoints_in_order(&wandered, 5.0, &cps, 15.0);
    assert!(
        dists.iter().all(|d| *d <= PIN_FIRST_PASS_M),
        "每个点位都该在第一次经过处回钉（≤{PIN_FIRST_PASS_M}m），实际 {dists:?}"
    );
    let max_gap = pinned
        .windows(2)
        .map(|w| distance(w[0], w[1]))
        .fold(0.0f64, f64::max);
    assert!(
        max_gap < 15.0,
        "回钉把折线拉出 {max_gap:.1}m 的直线（5m 重采样网格不该有这种间距）"
    );
    // 首次经过顺序必须等于数组序，且每个点位都精确命中。
    let mut from = 0usize;
    for (i, &m) in cps.iter().enumerate() {
        let hit = pinned
            .iter()
            .enumerate()
            .skip(from)
            .find(|(_, p)| distance(**p, m) <= 0.05);
        let (bi, _) = hit.unwrap_or_else(|| panic!("P{} 没有按序命中", i + 1));
        from = bi + 1;
    }
}
/// 「莫比乌斯环」护栏：横跨几十公里的错闭合河道不得把路线甩出去。
///
/// 旧行为（未清洗/未护栏）：一段 20m 的直线横穿这个巨面，`detour_around`
/// 会把巨面一侧的全部顶点按投影串进路线，返回一条几十公里的绕行；若路线
/// 落在巨面内部，`push_out` 会把每个点甩到远处的边界。现在两种都必须保持
/// 原样，不能出现远超轨迹尺度的绕行。
#[test]
fn giant_misclosed_river_does_not_throw_route_far_away() {
    let lat0 = 29.5600f64;
    let lng0 = 106.4700f64;
    let mlat = m_per_deg_lat(lat0);
    let mlng = m_per_deg_lng(lat0);
    // 轨迹：校园尺度 200m 的直线，向北
    let route: Vec<(f64, f64)> = (0..=40)
        .map(|i| {
            let t = f64::from(i) * 5.0;
            (lat0 + t / mlat, lng0 + t / mlng)
        })
        .collect();
    // 一条东西向 60km 长、20m 宽的「河」（横在轨迹北端 50~70m 处）：
    // 只有 5/41 个点在面内（不是「整体盖住」），只能靠尺寸护栏拦下
    let far = 0.35f64;
    let (a, b) = (lat0 + 50.0 / mlat, lat0 + 70.0 / mlat);
    let river = vec![
        (a, lng0 - far),
        (a, lng0 + far),
        (b, lng0 + far),
        (b, lng0 - far),
        (a, lng0 - far),
    ];
    let out = avoid_blockers(&route, std::slice::from_ref(&river), 3.0);
    let far_out = out
        .iter()
        .map(|&q| distance(q, (lat0, lng0)))
        .fold(0.0f64, f64::max);
    assert!(
        far_out < 1000.0,
        "巨面把路线甩到 {far_out:.0}m 外，绕成了大环（{} 点）",
        out.len()
    );

    // 路线整体落在巨面内部：也不能被推去边界
    let huge = vec![
        (lat0 - far, lng0 - far),
        (lat0 - far, lng0 + far),
        (lat0 + far, lng0 + far),
        (lat0 + far, lng0 - far),
        (lat0 - far, lng0 - far),
    ];
    let mut pts = route.clone();
    let moved = nudge_outside(&mut pts, std::slice::from_ref(&huge), 2.0);
    assert_eq!(moved, 0, "整条路线都在巨面内时应整体忽略该障碍");
    assert_eq!(pts, route);
}

/// 短而密的轨迹不能把 `compress_startup` 的 clamp 打成 panic。
///
/// `min_per_point` 随点数增长（`k*0.9`），上界却是 `total_len*0.05`；平均点距
/// 小于 2.79m 时下限会顶到上限之上，而 `f64::clamp` 的约定是 panic 而不是
/// 饱和截断 —— 整条生成链路在这里崩掉。2km/555s（点距 ~14.9m）不触发，
/// 所以一直是测试盲区。
#[test]
fn compress_startup_survives_short_dense_track() {
    let lat0 = 47.38f64;
    let lng0 = 103.95f64;
    let mlat = geo::M_PER_DEG_LAT;
    // 100m / 40 点 = 平均点距 2.5m，落在 min_per_point > 0.05*total_len 的区间
    let n = 40usize;
    let step_m = 100.0 / (n - 1) as f64;
    let mut pts: Vec<TrackPoint> = (0..n)
        .map(|i| TrackPoint {
            lat: lat0 + i as f64 * step_m / mlat,
            lon: lng0,
            time_ms: START_MS_SAMPLE_RATE_TESTS + (i as i64 * 555_000 / (n as i64 - 1)),
        })
        .collect();
    // 不 panic 即为通过；压完还要保住首末点与时长
    compress_startup(&mut pts, START_MS_SAMPLE_RATE_TESTS, 555, None, &[]);
    assert_eq!(pts.len(), n);
    assert_eq!(pts.first().unwrap().time_ms, START_MS_SAMPLE_RATE_TESTS);
    assert_eq!(
        pts.last().unwrap().time_ms,
        START_MS_SAMPLE_RATE_TESTS + 555_000
    );
}

/// `cap_advances` 基本盘：削峰、顺延、保总量、保单调。
#[test]
fn cap_advances_trims_and_keeps_total() {
    // 4 步：5 / 20 / 3 / 2，上限都是 10 → 20 被削 10，顺延给后面两步
    let mut adv = vec![0.0, 5.0, 25.0, 28.0, 30.0];
    let caps = vec![10.0, 10.0, 10.0, 10.0];
    cap_advances(&mut adv, &caps, 30.0);
    assert_eq!(adv.len(), 5);
    assert!((adv[4] - 30.0).abs() < 1e-9, "总量不变");
    for w in adv.windows(2) {
        assert!(w[1] >= w[0], "单调不减");
        assert!(w[1] - w[0] <= 10.0 + 1e-9, "单步不越上限");
    }
    // 全程贴着上限跑（总需求 > 总上限）：不强切，保总量
    let mut adv = vec![0.0, 12.0, 24.0, 36.0];
    let caps = vec![10.0, 10.0, 10.0];
    cap_advances(&mut adv, &caps, 36.0);
    assert!((adv[3] - 36.0).abs() < 1e-9, "兜不住时总量仍然不变");
    for w in adv.windows(2) {
        assert!(w[1] >= w[0]);
    }
    // 太短直接返回
    let mut adv = vec![0.0, 100.0];
    cap_advances(&mut adv, &[10.0], 100.0);
    assert_eq!(adv, vec![0.0, 100.0]);
}

/// 窄规则带（3'30"~10'00" → 4.76 m/s）下，`compress_startup` 的仿射放大
/// 不能把单步弧长顶出「规则上限 × 报文时间差 × 1.15」。
///
/// 复现的是 issue #6：手绘轨迹的配速图最快 2'39"（6.3 m/s clamp），
/// 规则带 3'30"~10'00"，肉眼可见越带 36%。成因有两层——OU 顶在规则
/// 上限的整排点被收敛迭代按比例拉伸，再被起步压缩的仿射映射放大
/// 1.1 倍上下；报文 `totalTime` 还是整秒口径，4.91 秒网格的「4 秒段」
/// 又把同样的弧长折算快 25%。三层叠出来就是 2'39"。
#[test]
fn compress_startup_caps_steps_under_narrow_band() {
    let lat0 = 47.38f64;
    let lng0 = 103.95f64;
    let mlat = geo::M_PER_DEG_LAT;
    // 60 点、5 秒网格，位置沿经线：步长交替 25m / 5m（平均 15，起步压缩
    // 放大后 25m 段会顶到 30m+，足够触发封顶；总预算兜得住）
    let n = 60usize;
    let mut arc = 0.0f64;
    let mut pts: Vec<TrackPoint> = Vec::with_capacity(n);
    for i in 0..n {
        if i > 0 {
            arc += if i % 2 == 1 { 25.0 } else { 5.0 };
        }
        pts.push(TrackPoint {
            lat: lat0 + arc / mlat,
            lon: lng0,
            time_ms: START_MS_SAMPLE_RATE_TESTS + i as i64 * 4910,
        });
    }
    let total_before = pts
        .windows(2)
        .map(|w| geo::distance((w[0].lat, w[0].lon), (w[1].lat, w[1].lon)))
        .sum::<f64>();
    compress_startup(&mut pts, START_MS_SAMPLE_RATE_TESTS, 555, Some(4.76), &[]);
    // 起步窗口（前 startup_point_count 个点）弧长被压平是设计行为，只查窗口外
    let su = startup_point_count(
        &pts.iter().map(|p| p.time_ms).collect::<Vec<_>>(),
        START_MS_SAMPLE_RATE_TESTS,
        555,
    );
    let vmax = 4.76f64;
    for w in pts.windows(2).enumerate().skip(su.saturating_sub(1)) {
        let (i, w) = w;
        let dt = (((w[1].time_ms - START_MS_SAMPLE_RATE_TESTS) as f64 / 1000.0).floor()
            - ((w[0].time_ms - START_MS_SAMPLE_RATE_TESTS) as f64 / 1000.0).floor())
        .max(1.0);
        let step = geo::distance((w[0].lat, w[0].lon), (w[1].lat, w[1].lon));
        assert!(
            step <= vmax * dt * 1.15 + 0.75,
            "窗口外第 {i} 步 {step:.1}m 越过 {}m 上限",
            vmax * dt * 1.15
        );
    }
    // 总量不动（封顶只重分配）
    let total_after = pts
        .windows(2)
        .map(|w| geo::distance((w[0].lat, w[0].lon), (w[1].lat, w[1].lon)))
        .sum::<f64>();
    assert!(
        (total_after - total_before).abs() < 1.0,
        "封顶不能吃掉总里程：{total_before:.1} → {total_after:.1}"
    );
}

fn l_path() -> ((f64, f64), Vec<(f64, f64)>) {
    let lat0 = 47.38;
    let lng0 = 103.95;
    let mlat = geo::M_PER_DEG_LAT;
    let mlng = geo::m_per_deg_lng(lat0);
    let mut path = Vec::new();
    for i in 0..=60 {
        path.push((lat0 + f64::from(i) / mlat, lng0));
    }
    for i in 1..=60 {
        path.push((lat0 + 60.0 / mlat, lng0 + f64::from(i) / mlng));
    }
    ((lat0 + 60.0 / mlat, lng0), path)
}

/// 弦是否穿进楼里（用与生产同一个判据）。
fn chords_hit(track: &[TrackPoint], blockers: &[Vec<(f64, f64)>]) -> usize {
    track
        .windows(2)
        .filter(|w| chord_hits_blocker((w[0].lat, w[0].lon), (w[1].lat, w[1].lon), blockers))
        .count()
}

/// **穿墙**：拐角上压一栋楼，15 米弦会从楼的角上切过去，必须补点绕开。
///
/// 这是 5m → 15m 放大之后真正危险的后果（`avoid_blockers` 只保证
/// **折线**不穿楼，不保证 15 米级的**弦**不穿楼）。
#[test]
fn blocker_chord_guard_prevents_wall_cut() {
    let (corner, path) = l_path();
    let mlat = geo::M_PER_DEG_LAT;
    let mlng = geo::m_per_deg_lng(corner.0);
    // 楼体压在「内拐角」那块凹地里：折线本身完全绕开它（两条边各留 2m），
    // 但 15m 的弦从两条边之间直接穿过去——这正是 5m 采样不会出、
    // 15m 采样会出的那种穿墙。
    // 楼要盖住**整个拐角内侧**，不能只盖「某个速度下的弦」。
    //
    // 这个夹具被速度漂移坑过两次：弦长 = v·5s，只要 OU 参数一动，弦就
    // 从楼边上擦过去，断言「不带障碍必须穿楼」当场挂掉——测的已经不是
    // 绕障，而是「当前速度恰好多大」。现在让楼覆盖 lat 40~59.9、
    // lng 1~40 这一大块拐角内腹：
    //   - 竖段 lng=0 < 1  → 折线不碰楼（前提成立）
    //   - 横段 lat=60 > 59.9 → 同样不碰
    //   - 任何从竖段跨到横段的弦（5~30m）中段都落在这块里
    let (by0, by1) = (40.0, 59.9);
    let (bx0, bx1) = (1.0, 40.0);
    let building = vec![
        (lat0_of(&path) + by0 / mlat, corner.1 + bx0 / mlng),
        (lat0_of(&path) + by0 / mlat, corner.1 + bx1 / mlng),
        (lat0_of(&path) + by1 / mlat, corner.1 + bx1 / mlng),
        (lat0_of(&path) + by1 / mlat, corner.1 + bx0 / mlng),
    ];
    // 折线必须全程在楼外（否则这条夹具测的就不是「弦穿楼」）
    assert!(
        !path.windows(2).any(|w| chord_hits_blocker(
            w[0],
            w[1],
            std::slice::from_ref(&building)
        )),
        "夹具不成立：折线本身就穿楼了"
    );
    let blockers = vec![building.clone()];
    let total = geo::path_length(&path);
    let times = sample_times(
        (total / 3.0) as i64,
        START_MS_SAMPLE_RATE_TESTS,
        SAMPLE_INTERVAL_SEC,
    );
    let kin = kinematics::KinParams::default();

    // 不给障碍：两条弦直接从楼里穿过去
    let naive = sample_by_time(
        &path,
        &times,
        START_MS_SAMPLE_RATE_TESTS as u64,
        &kin,
        0.5,
        10.0,
        &[],
        &[],
    );
    let before = chords_hit(&naive, &blockers);
    // 给障碍：补点绕开，一条都不许穿
    let guarded = sample_by_time(
        &path,
        &times,
        START_MS_SAMPLE_RATE_TESTS as u64,
        &kin,
        0.5,
        10.0,
        &blockers,
        &[],
    );
    let after = chords_hit(&guarded, &blockers);
    println!(
        "[blocker] 弦穿楼 {before}/{n0} → {after}/{n1}（补了 {extra} 个点）",
        before = before,
        n0 = naive.len().saturating_sub(1),
        after = after,
        n1 = guarded.len().saturating_sub(1),
        extra = guarded.len().saturating_sub(naive.len())
    );
    assert!(before > 0, "夹具不成立：不带障碍时居然没穿楼");
    assert_eq!(after, 0, "绕开之后仍有 {after} 条弦穿楼");
    // **点数与时间戳一个都不变**：绕开的做法是把采样点挪到拐角顶点上
    // （`override_pos`），不是往网格里插点——插点会把 5 秒间隔切成 1~2 秒，
    // 而真机的 `ΔtotalTime` 里没有这种间隔（`SAMPLE_RATE_SHORT` 会拦）。
    assert_eq!(
        guarded.len(),
        naive.len(),
        "绕开不该改变点数（插点会切碎上报间隔）"
    );
    assert!(
        guarded
            .iter()
            .zip(&naive)
            .any(|(a, b)| geo::distance((a.lat, a.lon), (b.lat, b.lon)) > 1.0),
        "一条弦都没被挪开，绕开逻辑等于没生效"
    );
    for w in guarded.windows(2) {
        assert!(w[1].time_ms > w[0].time_ms);
        assert!(w[1].time_ms - w[0].time_ms >= 1000);
    }
}

/// **端到端穿墙回归**：3 米外绕楼的折线，5 秒采样的**每一条弦**都不许压楼。
///
/// 这是把「5m → 15m」放到真实几何上量：绕行折线本身（5m 密采样）不穿楼，
/// 弦是采样之后才出现的——15 米级的长弦会把绕行拐角切掉，直接从楼角上
/// 搂过去。历史上有过两次同类回归（`471f602` / `13809d2` / `1c9d66a`），
/// 所以这里同时固定三件事：
///
/// - 密采样折线不穿楼（基线，靠 3 米外扩的绕行折线构造成立）；
/// - 5 秒采样的弦不穿楼（靠 [`chord_hits_blocker`] 补点）；
/// - 重复率（折返程度）不因采样变稀而恶化。
#[test]
fn sampled_chords_never_cross_blockers_around_building() {
    let lat0 = 30.5;
    let lng0 = 104.0;
    let mlat = geo::M_PER_DEG_LAT;
    let mlng = geo::m_per_deg_lng(lat0);
    let to_deg = |x: f64, y: f64| (lat0 + y / mlat, lng0 + x / mlng);

    // 33×33m 楼体，中心在轨迹 120m 处（本地坐标 x∈[103.5,136.5], y∈[-16.5,16.5]）
    let (bx0, bx1) = (103.5, 136.5);
    let (by0, by1) = (-16.5, 16.5);
    let building = vec![
        to_deg(bx0, by0),
        to_deg(bx0, by1),
        to_deg(bx1, by1),
        to_deg(bx1, by0),
    ];
    let blockers = vec![building.clone()];

    // 手工绕行：沿 y=0 走到楼前，从北侧绕过去，再回到 y=0（2m 步长）
    //
    // ⚠️ 绕行余量取 **0.5 m**（不是 3 m），这是**为了让夹具前提成立**：
    // 这条门禁的前提是「naive 采样会切到楼角 ⇒ 穿楼」，而「切角是否穿楼」
    // 取决于采样点落在哪儿。余量 3 m 时实测 5 档假设速度里有 2 档
    // （20 点 / 16 点那两档）前提不成立 ⇒ 夹具**偶然失效**；
    // 余量 0.5 m 时，任何跨过楼角的弦都必然蹭进楼里（楼角到绕行线
    // 只有 0.5 m，弦只要往里偏一点就压楼）⇒ 5 档全部成立。
    //
    // ⇒ 教训：门禁的前提也得**构造性**成立，不能靠「碰巧」。
    let m = 0.5;
    let mut path: Vec<(f64, f64)> = Vec::new();
    let mut x = 0.0;
    while x < bx0 - m {
        path.push(to_deg(x, 0.0));
        x += 2.0;
    }
    let mut y = 0.0;
    while y < by1 + m {
        path.push(to_deg(bx0 - m, y));
        y += 2.0;
    }
    let mut px = bx0 - m;
    while px < bx1 + m {
        path.push(to_deg(px, by1 + m));
        px += 2.0;
    }
    let mut y2 = by1 + m;
    while y2 > 0.0 {
        path.push(to_deg(bx1 + m, y2));
        y2 -= 2.0;
    }
    let mut x2 = bx1 + m;
    while x2 <= 240.0 {
        path.push(to_deg(x2, 0.0));
        x2 += 2.0;
    }

    let dense_cross = path
        .windows(2)
        .filter(|w| chord_hits_blocker(w[0], w[1], &blockers))
        .count();
    assert_eq!(dense_cross, 0, "基线不成立：绕行折线自己就压楼了");

    // 5 秒采样（3 m/s → 15m 一点）
    //
    // 回放速度剖面（含每 55s 槽随 seed 出现的短期加速/怠速）决定了
    // 采样点的弧长落点，而「naive 弦切不切楼角」取决于这些落点。
    // 固定单个 start_ms 时，某一把 seed 的落点可能刚好绕过楼角 ⇒
    // 夹具前提偶然失效。这里扫描一批 start_ms：**每把 seed 都必须
    // 零穿墙**，且其中至少一把能复现 naive 切角（前提成立）。
    let total = geo::path_length(&path);
    let kin = kinematics::KinParams::default();
    // 重复率：相邻两步夹角 > 90° 的比例（与 tileroad 折返判据同口径）
    let repeat_rate = |t: &[TrackPoint]| {
        let steps: Vec<(f64, f64)> = t
            .windows(2)
            .map(|w| (w[1].lat - w[0].lat, w[1].lon - w[0].lon))
            .collect();
        let back = steps
            .windows(2)
            .filter(|w| w[0].0 * w[1].0 + w[0].1 * w[1].1 < 0.0)
            .count();
        back as f64 / steps.len().max(1) as f64
    };
    let mut naive_premise = 0usize;
    for k in 0..24i64 {
        let start_ms = START_MS_SAMPLE_RATE_TESTS + k * 60_000;
        let times = sample_times((total / 3.0) as i64, start_ms, SAMPLE_INTERVAL_SEC);
        let naive = sample_by_time(&path, &times, start_ms as u64, &kin, 0.5, 10.0, &[], &[]);
        let guarded = sample_by_time(
            &path,
            &times,
            start_ms as u64,
            &kin,
            0.5,
            10.0,
            &blockers,
            &[],
        );
        let (naive_cross, guarded_cross) = (
            chords_hit(&naive, &blockers),
            chords_hit(&guarded, &blockers),
        );
        if naive_cross > 0 {
            naive_premise += 1;
        }
        println!(
            "[穿墙 seed+{k}] 折线 {} 点 → 5s 采样 {} 点（补点后 {} 点）：弦穿楼 {} → {}；重复率 {:.2}；折线全长 {:.0}m",
            path.len(),
            naive.len(),
            guarded.len(),
            naive_cross,
            guarded_cross,
            repeat_rate(&guarded),
            total
        );
        assert_eq!(
            guarded_cross, 0,
            "5 秒采样后仍有 {guarded_cross} 条弦穿楼（seed+{k}）"
        );
        assert!(
            repeat_rate(&guarded) < 0.5,
            "重复率 {:.2} 过高：采样变稀之后在绕行段来回折返（seed+{k}）",
            repeat_rate(&guarded)
        );
        // 补点后时间戳仍严格递增、每段 ≥1 秒
        for w in guarded.windows(2) {
            assert!(w[1].time_ms > w[0].time_ms);
            assert!(w[1].time_ms - w[0].time_ms >= 1000);
        }
    }
    assert!(
        naive_premise > 0,
        "夹具不成立：24 把 seed 里没有一把的 naive 采样切到楼角"
    );
}

/// `avoid_blockers` 输出的真实折线：5 秒采样**不许新增**任何穿墙。
///
/// 这条测的不是「采样器自己能不能绕楼」（那是上一条），而是「采样变稀
/// 之后会不会把原本干净的绕行折线切出新穿墙」。判据是相对基线：
/// `补点后穿墙数 ≤ 密采样折线的穿墙数`。
///
/// 顺带把 `avoid_blockers` 那个**既有的**缺陷钉在纸面上（与本轮采样改动
/// 无关，改前改后都存在）：楼体把整条直线切成两半时，被推到 3 米外扩环
/// 上的那批点与环外的点之间会拉出一条 ~27.6m 的对角缩短段，它从楼角上
/// 搂过去、最深进楼 6.75m。报文里这段在改前也是 27.6m 的一条直线，
/// 所以不是采样粒度造成的——详见 docs/fix/FIX-SAMPLE-RATE.md「发现的既有缺陷」。
#[test]
fn sampling_never_adds_crossings_to_avoided_route() {
    let lat0 = 30.5;
    let lng0 = 104.0;
    let mlat = geo::M_PER_DEG_LAT;
    let mlng = geo::m_per_deg_lng(lat0);
    let to_deg = |x: f64, y: f64| (lat0 + y / mlat, lng0 + x / mlng);
    let building = vec![
        to_deg(-16.5, -16.5),
        to_deg(-16.5, 16.5),
        to_deg(16.5, 16.5),
        to_deg(16.5, -16.5),
    ];
    let blockers = vec![building];
    // 一条 200m 直线，正穿楼心（2m 步长，与生产密折线同量级）
    let raw: Vec<(f64, f64)> = (0..=100)
        .map(|i| to_deg(-100.0 + f64::from(i) * 2.0, 0.0))
        .collect();
    let avoided = fence_route::avoid_blockers(&raw, &blockers, 3.0);
    let dense_cross = avoided
        .windows(2)
        .filter(|w| chord_hits_blocker(w[0], w[1], &blockers))
        .count();
    let times = sample_times(67, START_MS_SAMPLE_RATE_TESTS, SAMPLE_INTERVAL_SEC);
    let kin = kinematics::KinParams::default();
    let guarded = sample_by_time(
        &avoided,
        &times,
        START_MS_SAMPLE_RATE_TESTS as u64,
        &kin,
        0.5,
        10.0,
        &blockers,
        &[],
    );
    let guarded_cross = chords_hit(&guarded, &blockers);
    println!(
        "[avoid] 绕行折线 {} 点（穿楼 {dense_cross} 段）→ 5s 采样 {} 点（穿楼 {guarded_cross} 段）",
        avoided.len(),
        guarded.len()
    );
    assert!(
        guarded_cross <= dense_cross,
        "采样新增了穿墙：密折线 {dense_cross} 段 → 采样后 {guarded_cross} 段"
    );
}

/// **诊断**：起步里程预算挪到采样阶段后，两条穿墙夹具的每一条弦到底
/// 怎么样（哪条穿楼、在不在起步窗口内、弦长多少）。
///
/// 量具 = 与两条失败夹具**完全同构**的几何，只多打点。
#[test]
#[ignore = "诊断用的量具，不是门禁"]
fn diagnose_startup_budget_chord_crossings() {
    let lat0 = 30.5;
    let lng0 = 104.0;
    let mlat = geo::M_PER_DEG_LAT;
    let mlng = geo::m_per_deg_lng(lat0);
    let to_deg = |x: f64, y: f64| (lat0 + y / mlat, lng0 + x / mlng);

    // ── 夹具 A：手工 3m 绕行折线（33×33m 楼，中心 x=120）──────────
    let (bx0, bx1) = (103.5, 136.5);
    let (by0, by1) = (-16.5, 16.5);
    let a_blockers = vec![vec![
        to_deg(bx0, by0),
        to_deg(bx0, by1),
        to_deg(bx1, by1),
        to_deg(bx1, by0),
    ]];
    let m = 0.5;
    let mut path: Vec<(f64, f64)> = Vec::new();
    let mut x = 0.0;
    while x < bx0 - m {
        path.push(to_deg(x, 0.0));
        x += 2.0;
    }
    let mut y = 0.0;
    while y < by1 + m {
        path.push(to_deg(bx0 - m, y));
        y += 2.0;
    }
    let mut px = bx0 - m;
    while px < bx1 + m {
        path.push(to_deg(px, by1 + m));
        px += 2.0;
    }
    let mut y2 = by1 + m;
    while y2 > 0.0 {
        path.push(to_deg(bx1 + m, y2));
        y2 -= 2.0;
    }
    let mut x2 = bx1 + m;
    while x2 <= 240.0 {
        path.push(to_deg(x2, 0.0));
        x2 += 2.0;
    }

    // ── 夹具 B：直线穿楼 → avoid_blockers（楼在原点）──────────────
    let b_blockers = vec![vec![
        to_deg(-16.5, -16.5),
        to_deg(-16.5, 16.5),
        to_deg(16.5, 16.5),
        to_deg(16.5, -16.5),
    ]];
    let raw_line: Vec<(f64, f64)> = (0..=100)
        .map(|i| to_deg(-100.0 + f64::from(i) * 2.0, 0.0))
        .collect();
    let avoided = fence_route::avoid_blockers(&raw_line, &b_blockers, 3.0);

    // (标签, 折线, 障碍, 假设用时秒数)
    type Case<'a> = (
        &'a str,
        &'a Vec<(f64, f64)>,
        &'a Vec<Vec<(f64, f64)>>,
        Option<i64>,
    );
    let cases: Vec<Case> = vec![
        ("A 手工绕行", &path, &a_blockers, None),
        ("B avoid_blockers", &avoided, &b_blockers, Some(67)),
    ];
    for (tag, p, bl, sec_override) in cases {
        let total = geo::path_length(p);
        // 夹具 A：扫几个「假设速度」，看前提（naive 会切楼角）稳不稳。
        let secs: Vec<i64> = match sec_override {
            Some(v) => vec![v],
            None => vec![
                (total / 2.5) as i64,
                (total / 3.0) as i64,
                (total / 3.5) as i64,
                (total / 4.0) as i64,
                (total / 5.0) as i64,
            ],
        };
        for assumed_sec in secs {
            let times =
                sample_times(assumed_sec, START_MS_SAMPLE_RATE_TESTS, SAMPLE_INTERVAL_SEC);
            let span = (times[times.len() - 1] - times[0]) / 1000;
            let k = startup_point_count(&times, START_MS_SAMPLE_RATE_TESTS, span);
            let win_ms = startup_sec(span) * 1000;
            let naive = sample_by_time_with_ratio(
                p,
                &times,
                START_MS_SAMPLE_RATE_TESTS as u64,
                &kinematics::KinParams::default(),
                0.5,
                10.0,
                &[],
                &[],
                REAL_DEVICE_STARTUP_DIST_RATIO,
            );
            let guarded = sample_by_time_with_ratio(
                p,
                &times,
                START_MS_SAMPLE_RATE_TESTS as u64,
                &kinematics::KinParams::default(),
                0.5,
                10.0,
                bl,
                &[],
                REAL_DEVICE_STARTUP_DIST_RATIO,
            );
            let xy = |t: &TrackPoint| ((t.lon - lng0) * mlng, (t.lat - lat0) * mlat);
            let hits = |t: &[TrackPoint]| -> Vec<String> {
                let mut v = Vec::new();
                for i in 0..t.len().saturating_sub(1) {
                    if chord_hits_blocker(
                        (t[i].lat, t[i].lon),
                        (t[i + 1].lat, t[i + 1].lon),
                        bl,
                    ) {
                        let len =
                            geo::distance((t[i].lat, t[i].lon), (t[i + 1].lat, t[i + 1].lon));
                        let in_win = t[i].time_ms < t[0].time_ms + win_ms;
                        let (ax, ay) = xy(&t[i]);
                        let (bx, by) = xy(&t[i + 1]);
                        v.push(format!(
                            "弦{i}->{} len={len:.2}m 窗口内={in_win} A=({ax:.1},{ay:.1}) B=({bx:.1},{by:.1})",
                            i + 1
                        ));
                    }
                }
                v
            };
            let nh = hits(&naive);
            let gh = hits(&guarded);
            println!(
                "=== {tag} 假设 {assumed_sec}s → 采样 {} 点（窗口 {k} 点）全长 {total:.1}m | naive 穿楼 {} | guarded 穿楼 {}",
                naive.len(),
                nh.len(),
                gh.len()
            );
            for h in &nh {
                println!("    naive   {h}");
            }
            for h in &gh {
                println!("    guarded {h}");
            }
        }
    }
}

/// **折返**：入场尾巴接跑道那种 160° 急转，15 米弦会把「走进去」抹成直线。
#[test]
fn reversal_corner_is_kept() {
    let lat0 = 47.38;
    let lng0 = 103.95;
    let mlat = geo::M_PER_DEG_LAT;
    let mlng = geo::m_per_deg_lng(lat0);
    // 从北往南走 60m，然后立刻折回来（180° 折返，再向东 60m）
    let mut path = Vec::new();
    for i in 0..=60 {
        path.push((lat0 + (60.0 - f64::from(i)) / mlat, lng0));
    }
    for i in 1..=60 {
        path.push((lat0 + f64::from(i) / mlat, lng0 + f64::from(i) / mlng));
    }
    let total = geo::path_length(&path);
    let times = sample_times(
        (total / 3.0) as i64,
        START_MS_SAMPLE_RATE_TESTS,
        SAMPLE_INTERVAL_SEC,
    );
    let track = sample_by_time(
        &path,
        &times,
        START_MS_SAMPLE_RATE_TESTS as u64,
        &kinematics::KinParams::default(),
        0.5,
        10.0,
        &[],
        &[],
    );
    // 折返点（path 第 60 个点）离上报点的最近距离
    let turn = (lat0, lng0);
    let best = track
        .iter()
        .map(|p| geo::distance((p.lat, p.lon), turn))
        .fold(f64::INFINITY, f64::min);
    println!("[reversal] 离折返点最近 {best:.2}m");
    assert!(
        best <= CORNER_CHORD_TOL_M + 0.5,
        "160° 折返被切掉 {best:.2}m，入场尾巴会被抹成一条直线"
    );
}

use super::*;

/// 冷却窗口：失败后 10 分钟内不再打 Overpass，过了窗口重新允许。
#[test]
fn overpass_cooldown_window() {
    let t = 1_790_000_000_000u64;
    assert!(!cooling_at(t, 0), "没失败过，正常请求");
    assert!(cooling_at(t, t - 1_000), "刚失败，冷却中");
    assert!(
        cooling_at(t, t - (DOWN_COOLDOWN_MS - 1)),
        "差 1ms 到窗口，仍冷却"
    );
    assert!(
        !cooling_at(t, t - DOWN_COOLDOWN_MS),
        "到点解冻，重新给 Overpass 机会"
    );
}

/// Raw WGS84 from OSM must be normalized to BD-09 at the parse exit:
/// fences/checkpoints are BD-09, and clipping/snapping raw WGS vertices
/// would sit a few hundred metres off.
#[test]
fn osm_response_normalizes_wgs84_to_bd09() {
    let (wgs_lat, wgs_lon) = (39.9087_f64, 116.3975_f64);
    let (bd_lat, bd_lon) = crate::api::coord::wgs84_to_bd09(wgs_lat, wgs_lon);
    let json = serde_json::json!({
        "elements": [
            {"tags": {"highway": "footway"},
             "geometry": [
                 {"lat": wgs_lat, "lon": wgs_lon},
                 {"lat": wgs_lat + 0.001, "lon": wgs_lon + 0.001}
             ]}
        ]
    })
    .to_string();

    let net = parse_osm_response(&json).expect("解析成功");
    let (lat, lon) = net.segments[0].points[0];
    assert!(
        (lat - bd_lat).abs() < 1e-9 && (lon - bd_lon).abs() < 1e-9,
        "顶点必须是 BD-09"
    );

    // Old behaviour passed WGS through: the output coincided with the raw
    // WGS anchor; after normalization the two are hundreds of metres apart.
    let sep = distance((lat, lon), (wgs_lat, wgs_lon));
    assert!(
        sep > 300.0,
        "归一后的点不该贴在原始 WGS 锚点上（{sep:.0}m）"
    );

    let second = net.segments[0].points[1];
    let expected_second = crate::api::coord::wgs84_to_bd09(wgs_lat + 0.001, wgs_lon + 0.001);
    assert!(
        (second.0 - expected_second.0).abs() < 1e-9 && (second.1 - expected_second.1).abs() < 1e-9
    );
}

/// The Overpass query window must sit on the WGS84 campus, not on the
/// BD-09 shadow a few hundred metres away. Old behaviour passed the BD-09
/// ring straight into `bbox_of`, so the window centre coincided with the
/// BD-09 anchor; after conversion it must be back near the WGS84 anchor.
#[test]
fn overpass_bbox_converts_bd09_ring_to_wgs84() {
    let (wgs_lat, wgs_lon) = (23.05_f64, 113.39_f64);
    let (bd_lat, bd_lon) = crate::api::coord::wgs84_to_bd09(wgs_lat, wgs_lon);
    let ring = [(bd_lat, bd_lon), (bd_lat + 0.002, bd_lon + 0.002)];
    let (la0, lo0, la1, lo1) = bbox_of_bd09(&ring, 60.0);
    let centre = (f64::midpoint(la0, la1), f64::midpoint(lo0, lo1));
    let ring_centre = (bd_lat + 0.001, bd_lon + 0.001);
    let wgs_centre = (wgs_lat + 0.001, wgs_lon + 0.001);
    assert!(
        distance(centre, wgs_centre) < 80.0,
        "window must cover the WGS84 campus"
    );
    assert!(
        distance(centre, ring_centre) > 300.0,
        "window must not sit on the BD-09 shadow"
    );
}

/// 竞速：一个端点先回成功，即使前面有失败也不等其余端点。
#[test]
fn race_returns_first_success_without_waiting() {
    let (tx, rx) = std::sync::mpsc::channel();
    tx.send((0, Err(ErrorKind::fence("主站 502".into()))))
        .unwrap();
    tx.send((1, Ok("{\"elements\":[]}".to_string()))).unwrap();
    // 故意不 drop(tx)：还有一个「慢端点」没回，竞速不能等它。
    let t0 = std::time::Instant::now();
    let (ok, errs) = select_first_ok(&rx, std::time::Duration::from_secs(5));
    drop(tx);
    assert!(ok.expect("应取到成功结果").contains("elements"));
    assert_eq!(errs.len(), 1, "失败原因要一并收集: {errs:?}");
    assert!(
        t0.elapsed() < std::time::Duration::from_secs(1),
        "不该等到窗口结束"
    );
}

/// 竞速：窗口内没有任何成功，返回空并保留失败原因。
#[test]
fn race_collects_errors_when_all_fail() {
    let (tx, rx) = std::sync::mpsc::channel();
    tx.send((0, Err(ErrorKind::fence("a 超时".into()))))
        .unwrap();
    tx.send((1, Err(ErrorKind::fence("b 502".into())))).unwrap();
    tx.send((2, Err(ErrorKind::network("c 内容异常".into()))))
        .unwrap();
    drop(tx);
    let (ok, errs) = select_first_ok(&rx, std::time::Duration::from_secs(1));
    assert!(ok.is_none());
    assert_eq!(errs.len(), 3);
    assert_eq!(errs.last().unwrap(), "网络错误：c 内容异常");
}

/// 竞速：窗口到期一个结果都没有，要按时退出，不能死等。
#[test]
fn race_times_out_at_window() {
    let (_tx, rx) = std::sync::mpsc::channel::<(usize, Result<String, Error>)>();
    let t0 = std::time::Instant::now();
    let (ok, errs) = select_first_ok(&rx, std::time::Duration::from_millis(120));
    assert!(ok.is_none() && errs.is_empty());
    assert!(t0.elapsed() >= std::time::Duration::from_millis(110));
    assert!(
        t0.elapsed() < std::time::Duration::from_secs(1),
        "窗口就是上限"
    );
}

fn l_shape_net() -> RoadNet {
    // 一个直角路口：东西向 + 南北向各一段
    let lat0 = 31.2304;
    let lon0 = 101.4737;
    let mut segs = vec![RoadSegment {
        points: (0..=20)
            .map(|i| (lat0, lon0 + f64::from(i) * 10.0 / m_per_deg_lng(lat0)))
            .collect(),
        kind: "footway".into(),
    }];
    segs.push(RoadSegment {
        points: (0..=20)
            .map(|i| {
                (
                    lat0 + f64::from(i) * 10.0 / m_per_deg_lat(lat0),
                    lon0 + 200.0 / m_per_deg_lng(lat0),
                )
            })
            .collect(),
        kind: "path".into(),
    });
    RoadNet {
        segments: segs,
        source: "test".into(),
        mask: None,
    }
}

/// 必经点在够不着的另一段路上时，必须返回 Err，不能给一条「漏打卡」的 Ok。
///
/// 旧实现只在 30m 内把点从 pending 摘掉，循环结束不校验 pending 是否空：
/// 两段相距 500m、must 在第二段上（max_hop 250m 跳不过去）时照样 Ok。
#[test]
fn must_point_unreachable_returns_err() {
    let lat0 = 31.2304;
    let lon0 = 101.4737;
    let mlng = m_per_deg_lng(lat0);
    let mlat = m_per_deg_lat(lat0);
    // 第一段：东西向 100m，起点区域
    let a: Vec<(f64, f64)> = (0..=10)
        .map(|i| (lat0, lon0 + f64::from(i) * 10.0 / mlng))
        .collect();
    // 第二段：正北 500m 之外，同样 100m 长，与第一段完全不连通
    let b: Vec<(f64, f64)> = (0..=10)
        .map(|i| (lat0 + 500.0 / mlat, lon0 + f64::from(i) * 10.0 / mlng))
        .collect();
    let net = RoadNet {
        segments: vec![
            RoadSegment {
                points: a,
                kind: "footway".into(),
            },
            RoadSegment {
                points: b,
                kind: "footway".into(),
            },
        ],
        source: "test".into(),
        mask: None,
    };
    // 必经点放在第二段中间，离第一段 ~500m
    let must = vec![(lat0 + 500.0 / mlat, lon0 + 50.0 / mlng)];
    let err = route_on_roads(&net, (lat0, lon0), &must, 120.0, 7)
        .expect_err("漏打卡必须报错，不能静默 Ok");
    assert!(
        err.to_string().contains("漏了") && err.to_string().contains("打卡点"),
        "错误信息要说清是漏点，实际: {err}"
    );
}

#[test]
fn bbox_pads_outward() {
    let pts = vec![(31.23, 121.47), (31.24, 121.48)];
    let (a, b, c, d) = bbox_of(&pts, 50.0);
    assert!(a < 31.23 && b < 121.47 && c > 31.24 && d > 121.48);
}

#[test]
fn route_stays_on_segments() {
    let net = l_shape_net();
    let r = route_on_roads(&net, (31.2304, 101.4737), &[], 300.0, 7).unwrap();
    assert!(r.points.len() > 5);
    // 每个点都必须落在某一段路上（端点之间线性插值也在路上）
    for p in &r.points {
        let on = net.segments.iter().any(|s| {
            s.points
                .windows(2)
                .any(|w| point_on_segment(*p, w[0], w[1], 3.0))
        });
        assert!(on, "点 {p:?} 不在任何道路上");
    }
}

#[test]
fn route_length_is_bounded() {
    let net = l_shape_net();
    for want in [100.0, 200.0, 400.0] {
        let r = route_on_roads(&net, (31.2304, 101.4737), &[], want, 3).unwrap();
        assert!(
            r.length_m <= want * 1.1,
            "走了 {:.0}m 超过目标 {want}m",
            r.length_m
        );
    }
}

#[test]
fn empty_net_is_rejected() {
    let net = RoadNet::default();
    assert!(route_on_roads(&net, (31.23, 121.47), &[], 100.0, 1).is_err());
}

/// 点到线段的距离在容差内。
fn point_on_segment(p: (f64, f64), a: (f64, f64), b: (f64, f64), tol_m: f64) -> bool {
    let mlat = m_per_deg_lat(p.0).max(1.0);
    let mlng = m_per_deg_lng(p.0).max(1.0);
    let (py, px) = (0.0, 0.0);
    let (ay, ax) = ((a.0 - p.0) * mlat, (a.1 - p.1) * mlng);
    let (by, bx) = ((b.0 - p.0) * mlat, (b.1 - p.1) * mlng);
    let (vy, vx) = (by - ay, bx - ax);
    let len2 = vy * vy + vx * vx;
    let t = if len2 < 1e-12 {
        0.0
    } else {
        (-(ay * vy + ax * vx) / len2).clamp(0.0, 1.0)
    };
    let (cy, cx) = (ay + vy * t, ax + vx * t);
    ((cy - py).powi(2) + (cx - px).powi(2)).sqrt() < tol_m
}

// ------------------------------------------------------------- 缓存隔离

use crate::test_support::{TestDir, assert_isolated};

const BBOX: (f64, f64, f64, f64) = (31.230, 101.473, 31.240, 101.484);

/// 路网缓存的读写必须全部落在**注入目录**里，并在首次写时自动建目录。
#[test]
fn roadnet_cache_roundtrip_in_isolated_dir() {
    let t = TestDir::new("roadnet-cache");
    let data = t.data();
    assert!(!data.exists(), "注入目录下不该预先存在 .pace-forge");

    // 首次运行：目录不存在也要能写进去
    cache_put_in(t.home(), BBOX, &l_shape_net());
    assert!(data.exists(), "首次写缓存应自动创建数据目录");

    let path = cache_path_in(t.home(), BBOX);
    assert!(path.exists(), "缓存文件应存在: {}", path.display());
    assert!(path.starts_with(t.home()), "缓存必须写在注入基目录下");

    let back = cache_get_in(t.home(), BBOX).expect("应能读回缓存");
    assert_eq!(back.segments.len(), 2);
    assert_eq!(back.segments[0].kind, "footway");
    // 命中缓存时 source 里有「本地缓存」字样
    assert!(back.source.contains("本地缓存"), "source={}", back.source);

    // 没写过的 bbox 读不到
    assert!(cache_get_in(t.home(), (10.0, 20.0, 10.1, 20.1)).is_none());
}

/// 手绘禁区（blockers.json）走同一套隔离与建目录逻辑。
#[test]
fn blockers_roundtrip_in_isolated_dir() {
    let t = TestDir::new("roadnet-blockers");
    assert!(!t.data().exists());

    let polys = vec![
        vec![(31.23, 121.47), (31.23, 121.48), (31.24, 121.48)],
        vec![(31.25, 121.49), (31.25, 121.50), (31.26, 121.50)],
    ];
    save_local_blockers_in(t.home(), &polys).unwrap();
    assert!(t.data().exists(), "首次写禁区应自动创建数据目录");
    assert!(blockers_path_in(t.home()).starts_with(t.home()));

    let back = load_local_blockers_in(t.home());
    assert_eq!(back.len(), 2);
    assert!((back[0][0].0 - 31.23).abs() < 1e-9);

    // 从未写过 → 空列表而不是 panic
    let t2 = TestDir::new("roadnet-blockers-empty");
    assert!(load_local_blockers_in(t2.home()).is_empty());
    assert!(!t2.data().exists(), "读路径不该创建数据目录");
}

/// 禁区存盘是 GCJ-02、规划用 BD-09：`load_local_blockers_bd09` 必须转，
/// 否则避让落在地图上几百米外的空地——河南某校区实测 `(112.428567,
/// 34.602633)` 的 BD-09 是 `(112.434996,34.608916)`，差约 900m
/// （issue #135：红线明明围着楼，轨迹照样穿楼）。
#[test]
fn local_blockers_are_converted_from_gcj02_to_bd09() {
    let t = TestDir::new("roadnet-blockers-bd09");
    // 河南某校区的一圈禁区，GCJ-02（高德底图上圈出来的原始坐标）
    let gcj = vec![vec![
        (34.602_633_f64, 112.428_567_f64),
        (34.603_000, 112.429_200),
        (34.603_400, 112.428_900),
    ]];
    save_local_blockers_in(t.home(), &gcj).unwrap();

    let bd = load_local_blockers_bd09_in(t.home());
    assert_eq!(bd.len(), 1);
    assert_eq!(bd[0].len(), 3);
    for (got, src) in bd[0].iter().zip(gcj[0].iter()) {
        let want = crate::api::coord::gcj02_to_bd09(src.0, src.1);
        assert!(
            (got.0 - want.0).abs() < 1e-9 && (got.1 - want.1).abs() < 1e-9,
            "每个点都要逐点转换: {got:?} vs {want:?}"
        );
    }
    // 这条断言是防回归的核心：漏了转换两点会重合，位移 0m。
    let shift = crate::track::geo::distance(bd[0][0], gcj[0][0]);
    assert!(
        shift > 200.0,
        "GCJ-02 → BD-09 应位移几百米（实测该校区约 900m），当前 {shift:.0}m"
    );
}

/// 空的水域/建筑结果不能写缓存：上游一次瞬时空响应不该把「这一带没有
/// 障碍物」锁死 30 天，否则后续规划持续缺楼缺水。
#[test]
fn empty_polys_are_not_cached() {
    let t = TestDir::new("roadnet-empty-cache");
    poly_cache_put_in(t.home(), BBOX, "buildings", &[]);
    assert!(
        poly_cache_get_in(t.home(), BBOX, "buildings").is_none(),
        "空建筑结果不该命中缓存"
    );
    water_cache_put_in(t.home(), BBOX, &[]);
    assert!(
        water_cache_get_in(t.home(), BBOX).is_none(),
        "空水域结果不该命中缓存"
    );
}

/// 水体 / 建筑轮廓缓存同样要能注入。
#[test]
fn poly_and_water_cache_roundtrip_in_isolated_dir() {
    let t = TestDir::new("roadnet-poly");
    let polys = vec![vec![
        (31.231, 101.474),
        (31.231, 101.479),
        (31.236, 101.479),
        (31.236, 101.474),
        (31.231, 101.474),
    ]];

    poly_cache_put_in(t.home(), BBOX, "buildings", &polys);
    let got = poly_cache_get_in(t.home(), BBOX, "buildings").expect("建筑缓存应命中");
    assert_eq!(got.len(), 1);
    assert!(poly_cache_path_in(t.home(), BBOX, "buildings").starts_with(t.data()));

    water_cache_put_in(t.home(), BBOX, &polys);
    let got = water_cache_get_in(t.home(), BBOX).expect("水体缓存应命中");
    assert_eq!(got.len(), 1);
    assert!(water_cache_path_in(t.home(), BBOX).starts_with(t.data()));
}

/// 护栏：四类缓存路径的默认 base 都**绝不能**落到真实 `$HOME/.pace-forge`。
///
/// 模式与 `session::tests::test_data_dir_is_isolated_from_real_home` 一致。
/// 谁哪天把 `cache_put_in` / `save_local_blockers_in` 改回 `cache_put` /
/// `save_local_blockers`，注入路径就会等于生产路径，这条立刻炸。
#[test]
fn roadnet_cache_paths_are_isolated_from_real_home() {
    let t = TestDir::new("roadnet-isolated");
    let home = t.home();
    let real = crate::test_support::real_home();

    for (label, injected, production) in [
        (
            "roads 缓存",
            cache_path_in(home, BBOX),
            cache_path_in(&real, BBOX),
        ),
        ("blockers", blockers_path_in(home), blockers_path_in(&real)),
        (
            "buildings 缓存",
            poly_cache_path_in(home, BBOX, "buildings"),
            poly_cache_path_in(&real, BBOX, "buildings"),
        ),
        (
            "water 缓存",
            water_cache_path_in(home, BBOX),
            water_cache_path_in(&real, BBOX),
        ),
    ] {
        assert_isolated(injected.parent().unwrap(), label);
        assert_ne!(injected, production, "{label}: 注入路径不能等于生产路径");
        assert!(
            !injected.starts_with(crate::test_support::real_data_dir()),
            "{label}: 不能落在真实 $HOME/.pace-forge 之下: {}",
            injected.display()
        );
    }
}

/// 面状障碍清洗：不闭合的线（河道中心线）必须丢掉，退化成细线的「伪面」
/// 必须丢掉，框内的正常闭合面原样保留。
#[test]
fn unclosed_line_and_sliver_are_not_polygons() {
    let line = vec![
        (BBOX.0, BBOX.1),
        (BBOX.0 + 0.002, BBOX.1 + 0.003),
        (BBOX.2, BBOX.3),
    ];
    // 闭合但极度扁（≈0.2 m²）：河道线首尾一闭就是这种
    let sliver = vec![
        (31.2310, 101.4740),
        (31.2350, 101.4740),
        (31.2330, 101.4740_0001),
        (31.2310, 101.4740),
    ];
    let inside = vec![
        (31.2310, 101.4740),
        (31.2310, 101.4790),
        (31.2360, 101.4790),
        (31.2360, 101.4740),
        (31.2310, 101.4740),
    ];
    let out = sanitize_polygons(&[line, sliver, inside.clone()], BBOX);
    assert_eq!(out.len(), 1, "只应留下闭合的正常面：{out:?}");
    assert_eq!(out[0], inside, "框内闭合面不该被改动");
}

/// 跨出查询框的闭合水面必须裁到框内：Overpass `out geom` 会吐出整条 way，
/// 不裁的话 `detour_around` 会沿着几十公里外的河岸绕出「莫比乌斯环」。
#[test]
fn oversized_polygon_is_clipped_to_bbox() {
    let huge = vec![
        (BBOX.0 - 0.4, BBOX.1 - 0.4),
        (BBOX.2 + 0.4, BBOX.1 - 0.4),
        (BBOX.2 + 0.4, BBOX.3 + 0.4),
        (BBOX.0 - 0.4, BBOX.3 + 0.4),
        (BBOX.0 - 0.4, BBOX.1 - 0.4),
    ];
    let out = sanitize_polygons(&[huge], BBOX);
    assert_eq!(out.len(), 1, "裁完仍应是一块面");
    for &(la, ln) in &out[0] {
        assert!(
            la >= BBOX.0 - 1e-9
                && la <= BBOX.2 + 1e-9
                && ln >= BBOX.1 - 1e-9
                && ln <= BBOX.3 + 1e-9,
            "裁剪结果越出查询框: {la},{ln}"
        );
    }
    let (mut la0, mut la1, mut lo0, mut lo1) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
    for &(la, ln) in &out[0] {
        la0 = la0.min(la);
        la1 = la1.max(la);
        lo0 = lo0.min(ln);
        lo1 = lo1.max(ln);
    }
    let dlat = (la1 - la0) * 111_320.0;
    let dlng = (lo1 - lo0) * 111_320.0 * la0.to_radians().cos();
    let span = dlat.hypot(dlng);
    assert!(span <= 2_200.0, "裁剪后跨度仍有 {span:.0}m，没裁干净");
}

/// 旧水域缓存里存着跨区河道（整条闭合巨面）时，读出路径必须同样清洗，
/// 不然升级后旧缓存会让异常再持续 30 天。
#[test]
fn old_water_cache_with_giant_polygon_is_cleaned_on_read() {
    let t = TestDir::new("roadnet-giant-water");
    let giant = vec![
        (BBOX.0 - 0.5, BBOX.1 - 0.5),
        (BBOX.2 + 0.5, BBOX.1 - 0.5),
        (BBOX.2 + 0.5, BBOX.3 + 0.5),
        (BBOX.0 - 0.5, BBOX.3 + 0.5),
        (BBOX.0 - 0.5, BBOX.1 - 0.5),
    ];
    water_cache_put_in(t.home(), BBOX, &[giant]);
    let got = water_cache_get_in(t.home(), BBOX).expect("旧缓存应命中");
    assert_eq!(got.len(), 1);
    for &(la, ln) in &got[0] {
        assert!(
            (BBOX.0..=BBOX.2).contains(&la) && (BBOX.1..=BBOX.3).contains(&ln),
            "旧缓存读出来仍越出查询框: {la},{ln}"
        );
    }
}

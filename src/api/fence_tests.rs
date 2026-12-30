use super::*;

/// 配置映射等价性：锚点成对注入 → env_anchor 返回 Some；
/// 撤销后回落 None（走围栏质心）。成对校验本身在 pace-forge-config 测。
#[test]
fn anchor_pair_comes_from_config() {
    assert_eq!(env_anchor(), None, "默认无锚点");
    let _g = crate::config::Guard::replace(crate::config::Config {
        run: crate::config::Run {
            center_lat: Some(30.5),
            center_lng: Some(104.0),
            ..Default::default()
        },
        ..Default::default()
    });
    assert_eq!(env_anchor(), Some((30.5, 104.0)));
}

/// issue #36：`geoFences=null` 的学校不能 panic，要给出可操作的错误。
#[test]
fn center_from_fences_rejects_unconfigured() {
    let e = center_from_fences(&[]).expect_err("empty fences must be rejected");
    // The kind matters as much as the text: this is a geometry problem (HTTP 400).
    assert!(matches!(e, ErrorKind::Fence(_)), "{e:?}");
    assert!(e.to_string().contains("PACE_CENTER_LAT"), "{e}");
}

/// 成环的围栏照样报错，但一个不成环的围栏不能 panic。
#[test]
fn center_from_fences_rejects_ringless_fence() {
    let fs = vec![Fence {
        id: Some(1),
        name: "f".into(),
        ring: vec![],
        pass_points: vec![],
    }];
    assert!(center_from_fences(&fs).is_err());
}

/// 真实 `geoFences: null` 响应 → 空数组 → 可诊断错误，整条链不 panic。
#[test]
fn unconfigured_response_yields_actionable_error() {
    assert!(geo_fences_unconfigured(
        &json!({ "data": { "geoFences": null } })
    ));
    assert_eq!(
        choose_center(None, &[]).unwrap_err().to_string(),
        center_from_fences(&[]).unwrap_err().to_string()
    );
}

#[test]
fn center_from_fences_returns_ring_centroid() {
    let fs = vec![Fence {
        id: Some(1),
        name: "f".into(),
        ring: vec![(40.0, 100.0), (40.0, 100.002), (40.002, 100.002)],
        pass_points: vec![],
    }];
    assert_eq!(
        center_from_fences(&fs).unwrap(),
        ((120.002_f64) / 3.0, 300.004 / 3.0)
    );
}

#[test]
fn choose_center_prefers_anchor_over_empty_fences() {
    assert_eq!(choose_center(Some((1.0, 2.0)), &[]).unwrap(), (1.0, 2.0));
    assert!(choose_center(None, &[]).is_err());
}

fn square(lat0: f64, lon0: f64, d: f64) -> Vec<(f64, f64)> {
    vec![
        (lat0, lon0),
        (lat0, lon0 + d),
        (lat0 + d, lon0 + d),
        (lat0 + d, lon0),
    ]
}

fn two_campuses() -> Vec<Fence> {
    vec![
        Fence {
            id: Some(1774),
            name: "东校区".into(),
            ring: square(39.90, 116.40, 0.01),
            pass_points: Vec::new(),
        },
        Fence {
            id: Some(1775),
            name: "西校区".into(),
            ring: square(39.90, 116.30, 0.01),
            pass_points: Vec::new(),
        },
    ]
}

#[test]
fn picks_fence_containing_anchor() {
    let fences = two_campuses();
    // 锚点落在西校区
    let pick = select_by_anchor(&fences, (39.905, 116.305), 0).unwrap();
    assert!(!pick.fallback);
    assert_eq!(pick.selected.run_area_id, 1775, "应选中西校区 id");
    assert_eq!(pick.selected.name, "西校区");
    assert_eq!(pick.selected.polygons.len(), 1);
}

#[test]
fn overlapping_fences_are_merged() {
    let mut fences = two_campuses();
    // 加一个与东校区重叠的围栏
    fences.push(Fence {
        id: Some(1800),
        name: "东区扩展".into(),
        ring: square(39.905, 116.405, 0.01),
        pass_points: Vec::new(),
    });
    let pick = select_by_anchor(&fences, (39.907, 116.407), 0).unwrap();
    assert!(!pick.fallback);
    assert_eq!(pick.selected.polygons.len(), 2, "重叠围栏应合并几何");
}

#[test]
fn falls_back_to_nearest_when_outside() {
    let fences = two_campuses();
    let pick = select_by_anchor(&fences, (39.95, 116.305), 0).unwrap();
    assert!(pick.fallback, "锚点在围栏外应触发兜底");
    assert_eq!(pick.selected.run_area_id, 1775, "应选最近的西校区");
    assert!(pick.distance_m > 0.0);
}

#[test]
fn empty_fences_is_error() {
    assert!(select_by_anchor(&[], (39.9, 116.4), 0).is_err());
}

#[test]
fn parses_fences_from_response() {
    let v = json!({
        "data": {
            "geoFences": [{
                "id": 1774,
                "name": "主校区",
                "points": [
                    {"lat": 30.5, "lon": 104.0},
                    {"lat": 30.5, "lon": 104.01},
                    {"lat": 30.51, "lon": 104.01}
                ]
            }]
        }
    });
    let fences = parse_fences(&v).unwrap();
    assert_eq!(fences.len(), 1);
    assert_eq!(fences[0].id, Some(1774));
    assert_eq!(fences[0].ring.len(), 3);
}

#[test]
fn skips_degenerate_rings() {
    let v = json!({
        "geoFences": [{
            "id": 1,
            "points": [{"lat": 30.5, "lon": 104.0}, {"lat": 30.5, "lon": 104.01}]
        }]
    });
    // 只有 2 个点，构不成环
    assert!(parse_fences(&v).unwrap().is_empty());
}

#[test]
fn fence_diag_names_the_actual_cause() {
    // 三条互不相同的失败原因，必须能区分开——用户看到哪一句，
    // 决定了他该等一会儿重试还是该来找我。

    // 1. 压根没有这个字段
    let missing = json!({ "code": 0, "data": {} });
    assert!(fence_diag(&missing).contains("没有 geoFences"));

    // 2. 字段在，但是空数组
    let empty = json!({ "data": { "geoFences": [] } });
    assert!(fence_diag(&empty).contains("空数组"));

    // 3. 有围栏但点数不够成环，且要能报出字段真名
    let degenerate = json!({
        "data": {
            "geoFences": [
                { "id": 7, "points": [{"lat": 47.38, "lon": 103.95}] },
                { "id": 8, "points": [] }
            ]
        }
    });
    let d = fence_diag(&degenerate);
    assert!(d.contains("geoFences=2"), "应报出围栏个数: {d}");
    assert!(d.contains("[1,0]"), "应报出每个围栏的点数: {d}");
    assert!(d.contains("points"), "应列出字段名: {d}");
}

/// geoFences 不是数组也不是字符串的形状（issue #8 跟评里那所学校的
/// 报错就是「既不是数组也不是 JSON 字符串」）：单个对象、id→围栏映射、
/// null，都必须能解析或至少报出真实形状。
#[test]
fn fence_items_from_handles_object_shapes() {
    // 1. 服务端只配了一个围栏，geoFences 直接给对象
    let single = json!({
        "data": {
            "geoFences": {
                "id": 7,
                "points": [
                    { "lat": 47.38, "lon": 103.95 },
                    { "lat": 47.39, "lon": 103.95 },
                    { "lat": 47.39, "lon": 103.96 },
                    { "lat": 47.38, "lon": 103.96 }
                ]
            }
        }
    });
    let fs = parse_fences(&single).unwrap();
    assert_eq!(fs.len(), 1, "单个围栏对象要能收下: {fs:?}");
    assert_eq!(fs[0].id, Some(7));
    assert_eq!(fs[0].ring.len(), 4);

    // 2. id→围栏 的映射
    let map = json!({
        "geoFences": {
            "a": { "id": 1, "points": [
                { "lat": 47.38, "lon": 103.95 },
                { "lat": 47.39, "lon": 103.95 },
                { "lat": 47.39, "lon": 103.96 }
            ]},
            "b": { "id": 2, "points": [
                { "lat": 47.40, "lon": 103.97 },
                { "lat": 47.41, "lon": 103.97 },
                { "lat": 47.41, "lon": 123.98 }
            ]}
        }
    });
    let fs = parse_fences(&map).unwrap();
    assert_eq!(fs.len(), 2, "映射形状要逐个收下: {fs:?}");

    // 3. points 序列化成字符串
    let stringy = json!({
        "geoFences": [{
            "id": 3,
            "points": "[{\"lat\":47.38,\"lon\":103.95},{\"lat\":47.39,\"lon\":103.95},{\"lat\":47.39,\"lon\":103.96}]"
        }]
    });
    let fs = parse_fences(&stringy).unwrap();
    assert_eq!(fs.len(), 1);
    assert_eq!(fs[0].ring.len(), 3, "字符串化的环要就地反序列化");

    // 4. null：解析不出，但诊断要报出真实形状而不是老的那句谜语
    let null_fence = json!({ "data": { "geoFences": null } });
    let d = fence_diag(&null_fence);
    assert!(parse_fences(&null_fence).unwrap().is_empty());
    assert!(d.contains("null"), "诊断要点名 null: {d}");
    assert!(d.contains("解析不出围栏"), "诊断要说清是解析问题: {d}");

    // 5. 没见过的对象形状：报出字段名 + 原始内容开头，下次日志贴回来
    //    就能直接对形状修
    let weird = json!({ "data": { "geoFences": { "fenceList": 3, "total": 9 } } });
    let d = fence_diag(&weird);
    assert!(d.contains("对象"), "要点名是对象: {d}");
    assert!(d.contains("fenceList"), "要报出字段名: {d}");

    // 6. 空数组的老消息不能丢（和「形状没见过」是两种处境）
    let empty = json!({ "data": { "geoFences": [] } });
    assert!(fence_diag(&empty).contains("空数组"));
}

/// 服务端「没配围栏」的各种写法都要认成未配置，不能当解析失败。
///
/// issue #34（v0.1.11）：该校围栏下发 null，计分跑直接被「计分跑必须拿到
/// 官方围栏」拦住。但 service 端判定项里没有围栏这一条。
///
/// issue #76/#77：南华大学与另一校的围栏是空数组 / `[null]`，或整段
/// `data.geoFence.geoFences` 嵌套，老代码一律报「不成边界」，两校都跑不了。
#[test]
fn geo_fences_absent_shapes_are_unconfigured_not_error() {
    // 显式 null（#34）
    assert!(geo_fences_unconfigured(
        &json!({"data": {"geoFences": null}})
    ));
    assert!(geo_fences_unconfigured(&json!({"geoFences": null})));
    // 空数组（#76 的策略响应里就是 []）
    assert!(geo_fences_unconfigured(&json!({"data": {"geoFences": []}})));
    // 数组里只有一个 null（#77 日志里 [null]）
    assert!(geo_fences_unconfigured(
        &json!({"data": {"geoFences": [null]}})
    ));
    // 序列化字符串
    assert!(geo_fences_unconfigured(
        &json!({"data": {"geoFences": "[]"}})
    ));
    assert!(geo_fences_unconfigured(
        &json!({"data": {"geoFences": "null"}})
    ));
    // 多包一层 geoFence（#76 的响应形态）
    assert!(geo_fences_unconfigured(
        &json!({"data": {"geoFence": {"updateTime": 1_561_910_400_000_i64, "geoFences": []}}})
    ));
    // data 整个是 null / 字段整个缺失
    assert!(geo_fences_unconfigured(
        &json!({"error": 10000, "data": null})
    ));
    assert!(geo_fences_unconfigured(&json!({"data": {}})));
    // 真有围栏内容时不能误判成「没配」
    assert!(!geo_fences_unconfigured(&json!({
        "data": {"geoFences": [{"id": 1, "points": [{"lat": 1.0, "lng": 2.0}]}]}
    })));
    assert!(!geo_fences_unconfigured(&json!({
        "data": {"geoFence": {"geoFences": [{"id": 7, "points": []}]}}
    })));
}

/// 嵌套在 `geoFence` 里的围栏内容也要能解析出来（不只是判空）。
#[test]
fn parse_fences_reads_nested_geo_fence_wrapper() {
    let v = json!({
        "error": 10000,
        "data": {"geoFence": {"updateTime": 0, "geoFences": [{
            "id": 1668,
            "name": "校区",
            "points": [
                {"lat": 30.500, "lng": 104.000},
                {"lat": 30.501, "lng": 104.000},
                {"lat": 30.501, "lng": 104.001},
                {"lat": 30.500, "lng": 104.001},
            ]
        }]}}
    });
    let fs = parse_fences(&v).unwrap();
    assert_eq!(fs.len(), 1);
    assert_eq!(fs[0].ring.len(), 4);
}

#[test]
fn fetch_fences_rejects_degenerate_instead_of_empty() {
    // 解析不出环不该安静地返回空数组——上游拿不到区别，
    // 只能给用户一句「没返回围栏」，查不下去。
    let v = json!({ "data": { "geoFences": [{ "id": 1, "points": [] }] } });
    assert!(parse_fences(&v).unwrap().is_empty());
    let diag = fence_diag(&v);
    assert!(diag.contains("geoFences=1"));
}

/// 围栏对象的形状：默认只发 `points`，`PACE_FENCE_FULL=1` 时发完整结构。
///
/// 完整结构是照 10-02 那份真机样本（rrid 1200000001）补的，但那份样本
/// **没有配过 App 截图**。有截图的那条（样本A 11-11，App 显示 5 个点）
/// 发的是 `runAreaId=1668` + `[{"points":[…]}]`。所以默认走后者。
#[test]
fn geo_fence_json_matches_device_shape() {
    let ring = square(30.5, 104.0, 0.001);
    // 默认形态：只有 points
    let s = geo_fence_json(1668, Some(1668), "学校", &ring);
    let v: Value = serde_json::from_str(&s).unwrap();
    assert_eq!(
        v[0].as_object().unwrap().keys().collect::<Vec<_>>(),
        vec!["points"]
    );
    let pts = v[0]["points"].as_array().unwrap();
    assert_eq!(pts.len(), 4);
    assert!(pts[0].get("glat").is_some());
    assert!(pts[0].get("glng").is_some());
    // 两套坐标都是真值，且 GCJ-02 与 BD-09 不相等
    let (lat, lng) = (
        pts[0]["lat"].as_f64().unwrap(),
        pts[0]["lng"].as_f64().unwrap(),
    );
    let (glat, glng) = (
        pts[0]["glat"].as_f64().unwrap(),
        pts[0]["glng"].as_f64().unwrap(),
    );
    assert!(lat != 0.0 && lng != 0.0 && glat != 0.0 && glng != 0.0);
    assert!((lat - glat).abs() > 1e-4 && (lng - glng).abs() > 1e-4);
    // 6 位小数：与真机样本的精度一致（≈0.1m）
    let frac = format!("{glat}")
        .split('.')
        .nth(1)
        .map(|f| f.len())
        .unwrap_or(0);
    assert!(frac <= 6, "围栏坐标应保留 6 位小数，实际 {glat}");
    // 完整结构：run.fence_full=1 时补上 distance / id / name
    let _g = crate::config::Guard::replace(crate::config::Config {
        run: crate::config::Run {
            fence_full: true,
            ..Default::default()
        },
        ..Default::default()
    });
    let full = geo_fence_json(1668, Some(1668), "学校", &ring);
    let vf: Value = serde_json::from_str(&full).unwrap();
    assert_eq!(
        vf[0]["id"],
        json!(1668),
        "完整结构里围栏 id 必须是真实围栏 id"
    );
    assert_eq!(vf[0]["name"], json!("学校"));
    assert_eq!(vf[0]["distance"], json!(0.0));
    // 围栏响应没有 id 时退回 runAreaId，不能发 null
    let s2 = geo_fence_json(1775, None, "", &ring);
    let v2: Value = serde_json::from_str(&s2).unwrap();
    assert_eq!(v2[0]["id"], json!(1775));
}

#[test]
fn point_in_polygon_basic() {
    let ring = square(0.0, 0.0, 10.0);
    assert!(ring_contains(&ring, (5.0, 5.0)));
    assert!(!ring_contains(&ring, (15.0, 5.0)));
    assert!(!ring_contains(&ring, (-1.0, 5.0)));
}

#[test]
fn parses_pass_points_with_bd09() {
    let v = serde_json::json!({
        "passPoints": [
            {"lat": 30.5, "lon": 104.0, "glat": 30.501, "glon": 104.002,
             "isFixed": 1, "pointName": "P1"},
            {"lat": 30.6, "lon": 104.1, "isFixed": 0, "pointName": "P2"}
        ]
    });
    let pps = parse_pass_points(&v);
    assert_eq!(pps.len(), 2);
    assert_eq!(pps[0].point_name, "P1");
    assert_eq!(pps[0].is_fixed, 1);
    assert!((pps[0].glat - 30.501).abs() < 1e-9);
    // 第二条没有 glat，输出时要现算
    let (items, bd, gcj) = pass_point_items(&pps);
    assert_eq!(items.len(), 2);
    assert_eq!(bd.len(), 2);
    assert_eq!(gcj.len(), 2);
    assert!(
        (items[1]["glat"].as_f64().unwrap() - pps[1].glat).abs() > 1e-9,
        "缺 GCJ 坐标时必须由 BD-09 反算出来"
    );
}

#[test]
fn pass_points_only_glat_are_recovered() {
    let v = serde_json::json!({
        "passPoints": "[{\"glat\": 30.5, \"glon\": 104.0, \"isFixed\": 1, \"pointName\": \"X\"}]"
    });
    let pps = parse_pass_points(&v);
    assert_eq!(pps.len(), 1, "字符串化数组必须能解析");
    assert!(
        pps[0].lat != 0.0 && pps[0].lon != 0.0,
        "只有 GCJ 时要反算出 BD-09"
    );
    assert_eq!(pps[0].point_name, "X");
}

#[test]
fn pass_points_empty_and_garbage() {
    assert!(parse_pass_points(&serde_json::json!({})).is_empty());
    assert!(parse_pass_points(&serde_json::json!({"passPoints": []})).is_empty());
    assert!(
        parse_pass_points(&serde_json::json!({
            "passPoints": [{"lat": 0, "lon": 0}, {"pointName": "无坐标"}]
        }))
        .is_empty()
    );
}

#[test]
fn fences_carry_pass_points() {
    let v = serde_json::json!({
        "data": {"geoFences": [{
            "id": 1864,
            "name": "主校区",
            "points": [
                {"lat": 30.50, "lon": 104.00},
                {"lat": 30.50, "lon": 104.02},
                {"lat": 30.52, "lon": 104.02},
                {"lat": 30.52, "lon": 104.00}
            ],
            "passPoints": [{"lat": 30.51, "lon": 104.01, "isFixed": 1, "pointName": "必经"}]
        }]}
    });
    let fs = parse_fences(&v).unwrap();
    assert_eq!(fs.len(), 1);
    assert_eq!(fs[0].pass_points.len(), 1);
    let pick = select_by_anchor(&fs, (30.51, 104.01), -1).unwrap();
    assert_eq!(pick.selected.pass_points.len(), 1);
    assert_eq!(pick.selected.pass_points[0].point_name, "必经");
}

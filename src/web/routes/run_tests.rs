use super::{CenterSource, center_source, input_to_bd09, preview_sel, track_coords_gcj};
use crate::api::coord::{bd09_to_gcj02, gcj02_to_bd09};
use crate::track::geo::distance;
use crate::web::dto::run::PlanForm;

/// 围栏环必须从 BD-09 转到 GCJ-02，且转换量级要**明显可见**。
///
/// issue #3 里「电子围栏还是处于偏离状态」的根因就是这个：`Fence.ring`
/// 是 BD-09，前端铺的是高德瓦片（GCJ-02），以前直接画，整圈偏几百米。
/// 这条测试钉住两件事：
///
/// 1. `ringGcj` 的每个点都等于 `bd09_to_gcj02(ring)`（不是原样拷贝）；
/// 2. 偏移量在百米量级——如果哪天有人把转换删了，位移会变成 0，
///    这条立刻红。
#[test]
fn preview_selection_rounds_instead_of_zeroing() {
    // 100m × 0.9 = 90、13s × 0.9 = 11.7 → 12；小值不能被吃掉
    assert_eq!(preview_sel(100, 13), (90, 12));
    assert_eq!(preview_sel(5, 5), (5, 5));
}

#[test]
fn fence_ring_must_be_converted_to_gcj() {
    // 东北某平原校区一带（issue 里那位用户的学校）
    let ring_bd = [
        (47.3794, 103.9502),
        (47.3800, 103.9510),
        (47.3790, 103.9520),
    ];
    let ring_gcj: Vec<(f64, f64)> = ring_bd.iter().map(|&(a, b)| bd09_to_gcj02(a, b)).collect();

    assert_eq!(ring_gcj.len(), ring_bd.len(), "点数不能变");
    for (i, (&(ba, bo), &(ga, go))) in ring_bd.iter().zip(&ring_gcj).enumerate() {
        assert_ne!((ba, bo), (ga, go), "第 {i} 点没有转换（原样拷贝）");
        let d = crate::track::geo::distance((ba, bo), (ga, go));
        assert!(
            (80.0..=1200.0).contains(&d),
            "第 {i} 点 BD-09→GCJ-02 位移 {d:.1}m，不在百米量级——\n\
             这条判断的依据是真机围栏整体偏几百米；如果位移接近 0，\n\
             说明转换被删了，或者两个坐标系被搞混了"
        );
    }
}

/// 往返一次要回到原点。
///
/// 容差 1e-5 度（≈1.1m）不是凑数：BD-09 ↔ GCJ-02 是有名的**近似**变换，
/// 官方从不公开逆变换，业界这套多项式的往返误差本身就在 0.1~1m 量级
/// （实测这里 1.6e-6 度 ≈ 0.18m）。容差设成 1e-6 是在要求这个近似算法
/// 精确可逆，那做不到，也不该由这条测试来保证。
#[test]
fn fence_ring_roundtrip_rounds_back() {
    let p = (47.3794, 103.9502);
    let (ga, go) = bd09_to_gcj02(p.0, p.1);
    let (ba, bo) = gcj02_to_bd09(ga, go);
    assert!(
        (ba - p.0).abs() < 1e-5 && (bo - p.1).abs() < 1e-5,
        "往返 ({} {}) → ({} {}) 偏差过大",
        p.0,
        p.1,
        ba,
        bo
    );
}

#[test]
fn track_coords_gcj_converts_bd09_points() {
    let gcj_in = (30.572_800_f64, 104.066_800_f64);
    let (bd_lat, bd_lon) = gcj02_to_bd09(gcj_in.0, gcj_in.1);
    let pts = vec![crate::track::TrackPoint {
        lat: bd_lat,
        lon: bd_lon,
        time_ms: 0,
    }];
    let out = track_coords_gcj(&pts, 200);
    assert_eq!(out.len(), 1);
    let pair = out[0].as_array().unwrap();
    let got = (pair[0].as_f64().unwrap(), pair[1].as_f64().unwrap());
    let err_m = distance(gcj_in, got);
    assert!(err_m < 2.0, "预览坐标应回到原始 GCJ-02，偏差 {err_m:.2}m");
    assert!(
        distance((bd_lat, bd_lon), got) > 300.0,
        "预览坐标不应原样返回 BD-09"
    );
}

// ---- merged from former `mod alt_range_tests` ----

/// 合法的海拔区间原样返回。
#[test]
fn accepts_valid_range() {
    let v = serde_json::json!({"altMin": 100, "altMax": 140});
    assert_eq!(PlanForm::parse(&v).alt_range(), Some((100.0, 140.0)));
    // 沿海校区：区间窄但仍有意义（比 GPS 高程噪声 0.8m 宽就行）
    let v = serde_json::json!({"altMin": 5.0, "altMax": 9.0});
    assert_eq!(PlanForm::parse(&v).alt_range(), Some((5.0, 9.0)));
}

/// 上下界搞反、只填一个、超出地形范围，一律当没填（退回默认），
/// 不报错——用户填这个是无所谓的，填错不该让整次生成失败。
#[test]
fn ignores_bad_input_without_failing() {
    let cases = [
        serde_json::json!({"altMin": 140, "altMax": 100}), // 反了
        serde_json::json!({"altMin": 100}),                // 缺一个
        serde_json::json!({"altMax": 100}),                // 缺一个
        serde_json::json!({}),                             // 都没填
        serde_json::json!({"altMin": -600, "altMax": 100}), // 死海以下
        serde_json::json!({"altMin": 100, "altMax": 12000}), // 高于珠峰
        serde_json::json!({"altMin": 100, "altMax": 100.5}), // 区间太窄
        serde_json::json!({"altMin": "高", "altMax": "低"}), // 不是数字
    ];
    for c in cases {
        assert_eq!(PlanForm::parse(&c).alt_range(), None, "该拒绝的没拒绝: {c}");
    }
}

// ---- merged from former `mod center_input_tests` ----

/// 三个坐标系喂同一个地点，转成 BD-09 后彼此相差几百米——这正是
/// 不转换的代价。若哪天有人把转换删了，这条会立刻炸。
#[test]
fn each_coord_system_lands_somewhere_different() {
    let (lat, lng) = (47.3790, 103.9586);
    let gcj = input_to_bd09(lat, lng, "gcj02").unwrap();
    let wgs = input_to_bd09(lat, lng, "wgs84").unwrap();
    let bd = input_to_bd09(lat, lng, "bd09").unwrap();

    // bd09 原样透传
    assert_eq!(bd, (lat, lng));

    // BD-09 相对 GCJ-02 的偏移随纬度变化（经度方向被 cos(lat) 压缩，
    // 这个纬度上实测 855m），所以只断言量级，不断言具体值。
    let d_gcj = distance((lat, lng), gcj);
    assert!(
        d_gcj > 100.0 && d_gcj < 1500.0,
        "gcj02→bd09 偏移异常: {d_gcj}m"
    );

    // WGS-84 多叠一层，和 GCJ-02 的结果必须真的不一样——两者若被
    // 当成同一套处理，说明转换链有一环没接上。
    let d_wgs = distance((lat, lng), wgs);
    assert!(
        d_wgs > 100.0 && d_wgs < 2000.0,
        "wgs84→bd09 偏移异常: {d_wgs}m"
    );
    assert!(
        (d_wgs - d_gcj).abs() > 50.0,
        "两套转换结果几乎重合，可能有一层没生效: {d_wgs}m vs {d_gcj}m"
    );
}

#[test]
fn rejects_invalid_center() {
    // (0,0) 是几内亚湾，不是任何一所学校
    assert!(input_to_bd09(0.0, 0.0, "gcj02").is_err());
    assert!(input_to_bd09(91.0, 123.0, "gcj02").is_err());
    assert!(input_to_bd09(47.0, 181.0, "gcj02").is_err());
    assert!(input_to_bd09(-91.0, 0.0, "wgs84").is_err());
}

#[test]
fn unknown_system_falls_back_to_gcj02() {
    // 前端下拉以外的值不该让整个请求炸掉，按最常见的 GCJ-02 处理
    let a = input_to_bd09(47.3790, 103.9586, "whatever").unwrap();
    let b = input_to_bd09(47.3790, 103.9586, "gcj02").unwrap();
    assert_eq!(a, b);
}

/// 表单坐标优先于配置锚点，配置锚点优先于服务端围栏。
#[test]
fn center_source_prefers_input_then_anchor_then_fences() {
    let input = Some((47.3790, 103.9586));
    let anchor = Some((47.3794, 103.9502));
    assert_eq!(
        center_source(input, anchor),
        CenterSource::Input((47.3790, 103.9586))
    );
    assert_eq!(
        center_source(None, anchor),
        CenterSource::Anchor((47.3794, 103.9502))
    );
    assert_eq!(center_source(None, None), CenterSource::Fences);
}

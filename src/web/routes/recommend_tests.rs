use super::*;

/// 东八区 2026-12-08 15:20:00 的 UTC 毫秒戳（白天安全窗口内）。
const DAYTIME_MS: i64 = 1_796_714_400_000;
/// 东八区 2026-12-08 23:40:00 的 UTC 毫秒戳（深夜敏感窗口）。
const MIDNIGHT_MS: i64 = 1_796_744_400_000;
const TZ_CST: i64 = 8 * 3600;

fn policy_with(
    min_distance: i64,
    pace_range: Option<(f64, f64)>,
    step_range: Option<(i64, i64)>,
    min_run_time: i64,
    daily_cap_m: i64,
) -> PolicyInfo {
    PolicyInfo {
        min_distance,
        pace_range,
        step_range,
        min_run_time,
        daily_cap_m,
        ..PolicyInfo::default()
    }
}

#[test]
fn default_campus_policy_hits_zero_warning_band() {
    let pol = policy_with(1500, Some((3.0, 10.0)), Some((40, 300)), 0, 0);
    let rec = solve_recommendation(
        &pol,
        None,
        Some((34.22, 117.20)),
        &HistoryContext::default(),
        DAYTIME_MS,
        TZ_CST,
    );
    assert_eq!(rec.distance_km, 1.7);
    assert!(!rec.stride_relaxed);
    // 第五代起步窗口是固定 40 秒（不再按 15.5% 外推），主体配速余量比
    // 老口径宽，安全带整体下移约 0.1~0.2 分/公里。
    assert!(rec.pace_min >= 7.0 && rec.pace_max <= 8.1);
    assert!(rec.pace_max > rec.pace_min);
    assert!(rec.expected_stride_m <= 1.012);
    assert!(rec.expected_body_pace_sec > 300);
    assert_eq!((rec.alt_min, rec.alt_max), (32, 48));
    assert_eq!(rec.alt_source, "geo");
    assert_eq!(rec.start_time.when_mode, "now");
}

#[test]
fn narrow_5_to_10_policy_leaves_body_pace_margin() {
    let pol = policy_with(2000, Some((5.0, 10.0)), Some((60, 250)), 0, 3000);
    let rec = solve_recommendation(
        &pol,
        Some(3.5),
        None,
        &HistoryContext::default(),
        DAYTIME_MS,
        TZ_CST,
    );
    assert_eq!(rec.distance_km, 2.7);
    assert!(!rec.stride_relaxed);
    assert!(rec.expected_body_pace_sec >= 340);
    assert!(rec.expected_stride_m <= 1.03);
}

#[test]
fn keeps_valid_user_distance_and_bumps_too_short_distance() {
    let pol = policy_with(1500, Some((3.0, 10.0)), Some((40, 300)), 0, 0);
    let kept = solve_recommendation(
        &pol,
        Some(2.4),
        None,
        &HistoryContext::default(),
        DAYTIME_MS,
        TZ_CST,
    );
    assert_eq!(kept.distance_km, 2.4);

    let bumped = solve_recommendation(
        &pol,
        Some(1.2),
        None,
        &HistoryContext::default(),
        DAYTIME_MS,
        TZ_CST,
    );
    assert_eq!(bumped.distance_km, 1.7);
}

#[test]
fn fast_only_policy_prioritizes_school_pace_limit() {
    let pol = policy_with(1500, Some((3.0, 6.5)), Some((60, 250)), 0, 0);
    let rec = solve_recommendation(
        &pol,
        None,
        None,
        &HistoryContext::default(),
        DAYTIME_MS,
        TZ_CST,
    );
    assert!(rec.stride_relaxed);
    assert!(rec.pace_min >= 3.0 && rec.pace_max <= 6.5);
    assert!(rec.expected_body_pace_sec >= 195);
}

#[test]
fn slow_only_policy_uses_slow_jog_branch() {
    let pol = policy_with(1500, Some((8.5, 12.0)), Some((60, 250)), 0, 0);
    let rec = solve_recommendation(
        &pol,
        None,
        None,
        &HistoryContext::default(),
        DAYTIME_MS,
        TZ_CST,
    );
    assert!(!rec.stride_relaxed);
    assert!(rec.pace_min >= 8.5 && rec.pace_max <= 12.0);
    assert!(rec.expected_stride_m <= 1.03);
}

#[test]
fn high_min_run_time_is_satisfied() {
    let pol = policy_with(1500, Some((3.0, 10.0)), Some((60, 250)), 960, 0);
    let rec = solve_recommendation(
        &pol,
        Some(2.0),
        None,
        &HistoryContext::default(),
        DAYTIME_MS,
        TZ_CST,
    );
    assert!(
        rec.duration_min * 60.0 >= 960.0,
        "时长 {:.1}s 必须满足最短时长 960s",
        rec.duration_min * 60.0
    );
}

#[test]
fn midnight_switches_to_safe_daytime_and_avoids_flat_history() {
    let pol = policy_with(1500, Some((3.0, 10.0)), Some((40, 300)), 0, 0);
    let hist = HistoryContext {
        count: 6,
        dist_mean_km: 2.0,
        dist_cv: 0.01,
        pace_cv: 0.01,
        top_hour: 17,
        hour_share: 0.80,
        streak_cur: 5,
        history_alt: Some((35, 49)),
        requires_point_order: Some(false),
    };
    let rec = solve_recommendation(
        &pol,
        Some(2.0),
        Some((34.22, 117.20)),
        &hist,
        MIDNIGHT_MS,
        TZ_CST,
    );
    // 深夜自动切回安全白天时段，且避开历史最集中的 17 点
    assert_eq!(rec.start_time.when_mode, "at");
    assert!(!rec.start_time.at_time.starts_with("17:"));
    // 历史里程过于雷同（cv=0.01），自动错开 +0.2 km
    assert_eq!(rec.distance_km, 2.2);
    // 优先采纳历史实测海拔
    assert_eq!((rec.alt_min, rec.alt_max), (35, 49));
    assert_eq!(rec.alt_source, "history");
}

#[test]
fn order_requirement_detects_type9_and_non_ordered_schools() {
    let non_ordered = json!({
        "reasonList": [
            {"type": 2, "reason": "经过必经点位"},
            {"type": 3, "reason": "至少通过2个普通点位"},
            {"type": 1, "reason": "最少要跑2.00公里"}
        ]
    });
    assert_eq!(extract_order_requirement(&non_ordered), Some(false));

    let ordered = json!({
        "reasonList": [
            {"type": 9, "reason": "按顺序通过所有点位"},
            {"type": 1, "reason": "最少要跑2.00公里"}
        ]
    });
    assert_eq!(extract_order_requirement(&ordered), Some(true));

    assert_eq!(extract_order_requirement(&json!({})), None);
}

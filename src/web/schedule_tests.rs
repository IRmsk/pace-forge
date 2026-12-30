use super::*;
use crate::test_support::TestDir;

fn local_minute_of_day(now_ms: i64) -> i64 {
    (now_ms + tz_min() * 60_000).rem_euclid(86_400_000) / 60_000
}

fn item(uid: &str, lo: i64, hi: i64) -> SpreadItem {
    SpreadItem {
        uid: uid.into(),
        lo,
        hi,
    }
}

/// 第五节的样例：第 6 个账号下界早 3 分钟，先就绪先排。
#[test]
fn spread_matches_the_worked_example() {
    let items = vec![
        item("1", 419, 1315),
        item("2", 419, 1315),
        item("3", 419, 1315),
        item("4", 419, 1315),
        item("5", 419, 1315),
        item("6", 416, 1315),
    ];
    let out = spread(5, &items);
    assert_eq!(out.placed.len(), 6);
    let order: Vec<&str> = out.placed.iter().map(|p| p.uid.as_str()).collect();
    assert_eq!(order, ["6", "1", "2", "3", "4", "5"]);
    let slots: Vec<i64> = out.placed.iter().map(|p| p.slot).collect();
    assert_eq!(slots, [416, 421, 426, 431, 436, 441]);
    assert!(out.dropped.is_empty());
}

/// 区间太窄就排不下，丢掉的给出原因，容量与区间长度一致。
#[test]
fn spread_drops_overflow_and_reports_capacity() {
    let items = vec![
        item("a", 600, 610),
        item("b", 600, 610),
        item("c", 600, 610),
    ];
    let out = spread(5, &items);
    assert_eq!(out.placed.len(), 3);
    assert_eq!(out.capacity, 3);

    let items = vec![
        item("a", 600, 600),
        item("b", 600, 600),
        item("c", 600, 600),
        item("d", 600, 600),
    ];
    let out = spread(5, &items);
    assert_eq!(out.placed.len(), 1, "同一分钟只排得下一条");
    assert_eq!(out.dropped.len(), 3);
}

#[test]
fn gap_is_clamped_to_one_minute() {
    let out = spread(0, &[item("a", 600, 610), item("b", 600, 610)]);
    assert_eq!(out.placed[1].slot, 601);
}

/// 下界要扣掉最长时长 + 5 秒；上界留 5 分钟。
#[test]
fn bounds_reserve_duration_and_jitter() {
    let plan = Plan {
        duration_hi: 24.0,
        distance_hi: 2.0,
        pace_max: 9.0,
        ..Default::default()
    };
    let w = Window {
        start_min: 390,
        end_min: 1320,
    };
    assert_eq!(plan_bounds(&plan, w), (390 + 24 + 5, 1315));

    // 学校最短时长比采样上界更严时，排程要按最短时长留位置。
    let strict = Plan {
        duration_hi: 18.0,
        min_min: 40.0,
        ..Default::default()
    };
    assert_eq!(plan_bounds(&strict, w), (390 + 40 + 5, 1315));
}

/// 默认起始时刻取所有启用计划里最早的可用下界；同校 06:30 窗口得 06:59。
#[test]
fn default_start_is_the_earliest_lower_bound() {
    let config = ScheduleConfig {
        plans: vec![
            Plan {
                uid: "slow".into(),
                duration_hi: 24.0,
                distance_hi: 2.0,
                ..Default::default()
            },
            Plan {
                uid: "fast".into(),
                duration_hi: 21.0,
                distance_hi: 2.0,
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    let w = Window {
        start_min: 390,
        end_min: 1320,
    };
    let windows: HashMap<String, Option<Window>> =
        [("slow".to_string(), Some(w)), ("fast".to_string(), Some(w))].into();
    let start = default_spread_start(&config, &windows);
    assert_eq!(start.map(fmt_min), Some("06:56".to_string()));

    // 起始时刻被显式指定时，排出的槽位不从更早的下界开始。
    let (_, outcome) = plan_spread(&config, &windows, 5, start);
    assert_eq!(outcome.placed.first().map(|p| p.slot), Some(416));
}

/// 排程留出的时长必须装得下任意一天采样出来的时长。
#[test]
fn sampled_duration_never_exceeds_reserved_bound() {
    // 时长区间比「距离 × 最快配速」更短：配速夹取会把时长拉长到区间之外。
    let plan = Plan {
        uid: "u".into(),
        distance_lo: 4.2,
        distance_hi: 4.3,
        duration_lo: 10.0,
        duration_hi: 12.0,
        min_min: 8.0,
        pace_min: 4.0,
        pace_max: 9.0,
        ..Default::default()
    };
    let bound = max_duration_min(&plan);
    assert!(
        (bound - 4.3 * 4.0).abs() < 1e-9,
        "上界应为距离 × 最快配速: {bound}"
    );
    for day in 1..=28 {
        let (_, t) = sample_params(&plan, &format!("2026-02-{day:02}"));
        assert!(t <= bound + 1e-9, "第 {day} 天采样 {t} 超过上界 {bound}");
        assert!(t >= plan.min_min, "第 {day} 天采样 {t} 低于最短时长");
    }
}

#[test]
fn weekday_expression_accepts_ranges_and_lists() {
    assert!(days_of_week_match("1-7", 1));
    assert!(days_of_week_match("1-7", 7));
    assert!(!days_of_week_match("1-5", 6));
    assert!(days_of_week_match("6,7", 7));
    assert!(!days_of_week_match("6,7", 5));
}

#[test]
fn plan_date_range_and_weekday_filter() {
    let plan = Plan {
        days_of_week: "1-7".into(),
        start_date: "2026-09-01".into(),
        end_date: "2026-12-31".into(),
        ..Default::default()
    };
    assert!(plan_active_on(&plan, "2026-12-14"));
    assert!(!plan_active_on(&plan, "2026-08-31"));
    assert!(!plan_active_on(&plan, "2027-01-01"));

    let weekend_only = Plan {
        days_of_week: "6,7".into(),
        ..Default::default()
    };
    // 2026-12-12 是周六，12-14 是周一。
    assert!(plan_active_on(&weekend_only, "2026-12-12"));
    assert!(!plan_active_on(&weekend_only, "2026-12-14"));
}

/// 采样必须落在区间里，并且同一天可重复。
#[test]
fn sample_stays_inside_bounds_and_is_stable() {
    let plan = Plan {
        uid: "u1".into(),
        distance_lo: 3.0,
        distance_hi: 4.0,
        duration_lo: 20.0,
        duration_hi: 30.0,
        min_min: 20.0,
        pace_min: 4.0,
        pace_max: 9.0,
        ..Default::default()
    };
    let (d1, t1) = sample_params(&plan, "2026-12-14");
    let (d2, t2) = sample_params(&plan, "2026-12-14");
    assert_eq!((d1, t1), (d2, t2), "同一天重试参数不能变");
    assert!((3.0..=4.0).contains(&d1), "距离越界: {d1}");
    assert!(t1 >= 20.0 && t1 <= d1 * 9.0, "时长越界: {t1}");
    let _ = t2;
}

/// 时钟换算：本地日界与分钟。
#[test]
fn cross_midnight_window_uses_one_absolute_axis() {
    // 22:00–02:00 以往被当成非法窗口退回 06:30–22:00，整队的槽位就排到了
    // 学校不认的时段。现在记成 1320..1560，全部比较都在同一根轴上。
    let w = window_of("22:00", "02:00").expect("跨零点窗口应当有效");
    assert_eq!(w.start_min, 22 * 60);
    assert_eq!(w.end_min, 24 * 60 + 2 * 60);
    assert_eq!(w.span_minutes(), 4 * 60);
    // 零长度与坏值仍然判非法。
    assert_eq!(window_of("22:00", "22:00"), None);
    assert_eq!(window_of("22:00", "xx:00"), None);

    // 区间：时长 30 分钟 + 5 分钟余量 → 22:35 起，01:55 收口。
    let plan = Plan {
        duration_lo: 30.0,
        duration_hi: 30.0,
        distance_lo: 3.0,
        distance_hi: 3.0,
        min_min: 20.0,
        pace_min: 5.0,
        pace_max: 6.0,
        ..Default::default()
    };
    let (lo, hi) = plan_bounds(&plan, w);
    assert_eq!(lo, 22 * 60 + 35);
    assert_eq!(hi, 24 * 60 + 115);
    assert!(lo <= hi);

    // 排出来的槽位跨过零点后仍然是单调递增的，不需要任何环绕判断。
    let items = vec![
        SpreadItem {
            uid: "a".into(),
            lo,
            hi,
        },
        SpreadItem {
            uid: "b".into(),
            lo,
            hi,
        },
    ];
    let out = spread(5, &items);
    assert_eq!(out.placed.len(), 2);
    assert_eq!(out.placed[0].slot, lo);
    assert_eq!(out.placed[1].slot, lo + 5);

    // 绝对时刻：起点在当日 22:35，终点落到次日 02:00。
    let day_ms = start_time::days_from_civil(2026, 12, 14);
    let (start_abs, end_abs) = window_bounds_ms(w, day_ms);
    assert_eq!(end_abs - start_abs, 4 * 3_600_000);
    assert!(start_time::format_ms(start_abs, tz_min()).starts_with("2026-12-14 22:00"));
    // 收口归到次日：日期是 12-15，不是把钟点写成 26:00。
    assert!(start_time::format_ms(end_abs, tz_min()).starts_with("2026-12-15 02:00"));

    // 显示层只取钟面，绝不出现 24:30 这类写法。
    assert_eq!(fmt_min(w.end_min), "02:00");
    assert_eq!(fmt_min(lo), "22:35");
    assert!(!fmt_min(24 * 60 + 30).contains("24:"));
}

#[test]
fn local_time_helpers_use_utc8() {
    let n =
        start_time::days_from_civil(2026, 12, 14) * 86_400_000 + 7 * 3_600_000 - tz_min() * 60_000;
    assert_eq!(today_key(n), "2026-12-14");
    assert_eq!(local_minute_of_day(n), 7 * 60);
    assert_eq!(fmt_min(419), "06:59");
    assert_eq!(parse_hms_minutes("06:30:59"), Some(390));
    assert_eq!(parse_hms_minutes("24:00"), None);
}

#[test]
fn crontab_import_keeps_slots_and_params() {
    let text = "\
20 7 * * * /opt/services/pace-forge/run-web.sh 10111826 4.25 24
50 9 * * * /opt/services/pace-forge/run-web.sh 10278701 4.25 24
";
    let plans = import_crontab(text);
    assert_eq!(plans.len(), 2);
    assert_eq!(plans[0].slot, "07:20");
    assert_eq!(plans[0].uid, "10111826");
    // 中心值 4.25 / 24 向两侧展开，均值保持
    assert!((plans[0].distance_lo - 4.08).abs() < 1e-9);
    assert!((plans[0].distance_hi - 4.42).abs() < 1e-9);
    assert!(
        (plans[0].duration_lo - 20.0).abs() < 1e-9,
        "下界要抬到学校最短时长"
    );
    assert!((plans[0].duration_hi - 28.8).abs() < 1e-9);
    assert_eq!(plans[1].slot, "09:50");
}

/// 导入的计划不能留下退化区间：lo == hi 会让每天的参数完全一致。
#[test]
fn imported_plan_is_not_a_degenerate_range() {
    let plans = import_crontab("20 7 * * * run-web.sh 10111826 4.25 24");
    let plan = &plans[0];
    assert!(
        plan.distance_hi > plan.distance_lo,
        "距离区间退化：{plan:?}"
    );
    assert!(
        plan.duration_hi > plan.duration_lo,
        "时长区间退化：{plan:?}"
    );
}

/// 导入后连跑 14 天，配速必须有可见跨度，而不是每天同一个值。
#[test]
fn imported_plan_varies_pace_across_days() {
    let plans = import_crontab("20 7 * * * run-web.sh 10111826 4.25 24");
    let plan = &plans[0];
    let mut paces: Vec<f64> = (1..=14)
        .map(|d| {
            let (dist, dur) = sample_params(plan, &format!("2026-03-{d:02}"));
            dur / dist
        })
        .collect();
    paces.sort_by(f64::total_cmp);
    let span = paces.last().unwrap() - paces.first().unwrap();
    assert!(
        span > 0.5,
        "14 天里配速跨度只有 {span:.2} 分/公里，采样的区间不够宽"
    );
}

#[test]
fn cron_weekday_expressions_are_converted() {
    let cases = [
        ("20 7 * * 1-5 run-web.sh a 4 24", "1,2,3,4,5"),
        ("20 7 * * 0,7 run-web.sh b 4 24", "7"),
        // 星期域的 */2 从周日 0 起：0,2,4,6 -> 7,2,4,6。
        ("0 9 * * */2 run-web.sh c 4 24", "2,4,6,7"),
        ("0 9 * * mon-fri run-web.sh d 4 24", "1,2,3,4,5"),
    ];
    for (line, want) in cases {
        let plans = import_crontab(line);
        assert_eq!(plans.len(), 1, "line: {line}");
        assert_eq!(plans[0].days_of_week, want, "line: {line}");
    }
}

#[test]
fn imported_plans_are_disabled_drafts() {
    let report = import_crontab_report("20 7 * * 1-5 run-web.sh 10111826 4.25 24");
    assert_eq!(report.plans.len(), 1);
    assert!(!report.plans[0].enabled);
    assert!(report.warnings.is_empty());
}

#[test]
fn unsupported_weekday_is_reported_not_daily() {
    // Quartz 的 `?` 在 cron 星期里不合法：必须告警并跳过，不能按每天导入。
    let report = import_crontab_report("20 7 * * ? run-web.sh 10111826 4.25 24");
    assert!(report.plans.is_empty());
    assert!(report.warnings.iter().any(|w| w.contains("星期")));
}

#[test]
fn duplicate_uid_slots_are_reported() {
    let text = "\
20 7 * * * run-web.sh u1 4 24
40 18 * * * run-web.sh u1 4 24
";
    let report = import_crontab_report(text);
    assert_eq!(report.plans.len(), 1, "同账号只保留一条");
    assert_eq!(report.plans[0].slot, "07:20", "保留文件中的第一条");
    assert!(report.warnings.iter().any(|w| w.contains("多个槽位")));
}

#[test]
fn sample_distance_is_raised_to_min_km() {
    let plan = Plan {
        min_km: 5.0,
        distance_lo: 3.6,
        distance_hi: 4.4,
        duration_lo: 20.0,
        duration_hi: 34.0,
        ..Default::default()
    };
    let (distance, _) = sample_params(&plan, "2026-03-01");
    assert!(distance >= 5.0, "距离 {distance} 低于学校最短里程");
}

#[test]
fn validate_rejects_distance_hi_below_min_km() {
    let mut cfg = ScheduleConfig {
        plans: vec![Plan {
            uid: "u1".into(),
            slot: "07:00".into(),
            min_km: 5.0,
            distance_lo: 3.6,
            distance_hi: 4.4,
            ..Default::default()
        }],
        ..Default::default()
    };
    assert!(validate_config(&mut cfg).is_err());
}

#[test]
fn submit_stage_network_failure_is_unknown_not_retry() {
    use crate::web::routes::run::RunFailure;
    let submit = RunFailure::Submit {
        error: ErrorKind::Network("connection reset".into()),
        logs: Vec::new(),
    };
    assert!(matches!(classify_failure(&submit).0, Verdict::Unknown));

    // 提交前的同类网络错误仍可安全重试。
    let typed = RunFailure::Typed(ErrorKind::Network("dns".into()));
    assert!(matches!(classify_failure(&typed).0, Verdict::Retry(_)));
}

#[test]
fn missing_state_file_is_default_but_garbage_is_error() {
    let t = TestDir::new("schedule-state-load");
    std::fs::create_dir_all(t.data()).unwrap();
    let path = t.data().join("schedule-state.json");
    assert!(load_state_from(&path).is_ok(), "不存在应视为空状态");
    std::fs::write(&path, b"{ not json").unwrap();
    assert!(
        load_state_from(&path).is_err(),
        "损坏文件必须报错而不是清空"
    );
}

/// 计划文件往返落在注入目录里，坏文件必须报错而不是静默清空。
#[test]
fn config_roundtrip_in_isolated_dir() {
    let t = TestDir::new("schedule-config");
    let path = t.data().join("schedule.json");
    let cfg = ScheduleConfig {
        gap_min: 7,
        plans: vec![Plan {
            uid: "u1".into(),
            slot: "06:59".into(),
            ..Default::default()
        }],
        ..Default::default()
    };
    save_config_to(&path, &cfg).unwrap();
    let back = load_config_from(&path).unwrap();
    assert_eq!(back.gap_min, 7);
    assert_eq!(back.plans[0].slot, "06:59");

    std::fs::write(&path, b"{ broken").unwrap();
    assert!(load_config_from(&path).is_err());
}

/// Saving is the single choke point for validation: the CLI import path
/// used to write unvalidated plans straight to disk. An invalid plan must
/// be rejected before the file is created or touched.
#[test]
fn save_rejects_invalid_plan_before_touching_disk() {
    let t = TestDir::new("schedule-save-guard");
    let path = t.data().join("schedule.json");
    let cfg = ScheduleConfig {
        plans: vec![Plan {
            uid: "u1".into(),
            slot: "07:00".into(),
            distance_lo: 9.0,
            distance_hi: 4.4,
            ..Default::default()
        }],
        ..Default::default()
    };
    assert!(save_config_to(&path, &cfg).is_err());
    assert!(!path.exists(), "invalid plan must not reach the disk");
}

/// 状态文件只留 14 天，`running` 在重启后转 `unknown` 且不重试。
#[test]
fn state_prunes_and_fails_running() {
    let mut state = ScheduleState::default();
    for d in 1..=20 {
        state.days.insert(
            format!("2026-12-{d:02}"),
            BTreeMap::from([(
                "u1".to_string(),
                Entry {
                    status: if d == 20 {
                        "running".into()
                    } else {
                        "done".into()
                    },
                    ..Default::default()
                },
            )]),
        );
    }
    state.prune("2026-12-20");
    assert_eq!(state.days.len(), STATE_KEEP_DAYS);
    assert!(!state.days.contains_key("2026-12-06"));
    assert!(state.fail_running());
    assert_eq!(state.entry("2026-12-20", "u1").unwrap().status, "unknown");
    assert!(!state.fail_running());
}

#[test]
fn validate_rejects_duplicate_and_bad_slot() {
    let mut cfg = ScheduleConfig {
        plans: vec![Plan {
            uid: "u1".into(),
            slot: "7:00".into(),
            ..Default::default()
        }],
        ..Default::default()
    };
    assert!(validate_config(&mut cfg).is_ok());
    assert_eq!(cfg.plans[0].slot, "07:00");

    cfg.plans.push(cfg.plans[0].clone());
    assert!(validate_config(&mut cfg).is_err());
}

/// run_mode / sport_type / 配速区间非法值不能等到跑的时候才炸。
#[test]
fn validate_rejects_bad_run_mode_sport_type_and_pace() {
    let mut cfg = ScheduleConfig {
        plans: vec![Plan {
            uid: "u1".into(),
            ..Default::default()
        }],
        ..Default::default()
    };
    assert!(validate_config(&mut cfg).is_ok());

    cfg.plans[0].run_mode = 2;
    assert!(validate_config(&mut cfg).is_ok());
    cfg.plans[0].run_mode = 0;
    assert!(validate_config(&mut cfg).is_err());
    cfg.plans[0].run_mode = 3;
    assert!(validate_config(&mut cfg).is_err());
    cfg.plans[0].run_mode = 1;

    cfg.plans[0].sport_type = 4;
    assert!(validate_config(&mut cfg).is_ok());
    cfg.plans[0].sport_type = 2;
    assert!(validate_config(&mut cfg).is_err());
    cfg.plans[0].sport_type = 1;

    cfg.plans[0].pace_min = f64::NAN;
    assert!(validate_config(&mut cfg).is_err());
    cfg.plans[0].pace_min = 0.0;
    assert!(validate_config(&mut cfg).is_err());
    cfg.plans[0].pace_min = 4.0;
    cfg.plans[0].pace_max = 25.0;
    assert!(validate_config(&mut cfg).is_err());
    cfg.plans[0].pace_max = f64::INFINITY;
    assert!(validate_config(&mut cfg).is_err());
    cfg.plans[0].pace_max = 9.0;
    assert!(validate_config(&mut cfg).is_ok());
}

/// 星期与日期写错会让计划永远不触发，保存时就该拦下。
#[test]
fn validate_rejects_bad_weekday_and_dates() {
    let mut cfg = ScheduleConfig {
        plans: vec![Plan {
            uid: "u1".into(),
            ..Default::default()
        }],
        ..Default::default()
    };
    assert!(validate_config(&mut cfg).is_ok());

    cfg.plans[0].days_of_week = "8".into();
    assert!(validate_config(&mut cfg).is_err());
    cfg.plans[0].days_of_week = "5-1".into();
    assert!(validate_config(&mut cfg).is_err());
    cfg.plans[0].days_of_week = "1,,7".into();
    assert!(validate_config(&mut cfg).is_err());
    cfg.plans[0].days_of_week = "6, 7".into();
    assert!(validate_config(&mut cfg).is_ok());

    cfg.plans[0].start_date = "2026-03-01".into();
    cfg.plans[0].end_date = "2026-02-01".into();
    assert!(validate_config(&mut cfg).is_err());
    cfg.plans[0].start_date = "2026-13-01".into();
    assert!(validate_config(&mut cfg).is_err());
    cfg.plans[0].start_date.clear();
    cfg.plans[0].end_date = "2026-02-01".into();
    assert!(validate_config(&mut cfg).is_ok());
}

/// 预览要能用界面上还没保存的计划：不加这条，新加的一条在预览里会凭空消失。
#[test]
fn spread_preview_uses_the_plans_in_the_request() {
    let body = serde_json::json!({
        "plans": [
            {"uid": "a", "enabled": true, "slot": "07:00"},
            {"uid": "b", "enabled": true, "slot": "07:05"},
        ]
    });
    let plans = plans_override(&body).expect("能解析").expect("带了计划");
    assert_eq!(plans.len(), 2);
    assert_eq!(plans[1].uid, "b", "顺序要和界面表格一致");
    assert!(plans[0].enabled);

    // 没带就沿用已保存的，不报错。
    assert!(
        plans_override(&serde_json::json!({}))
            .expect("ok")
            .is_none()
    );
    // 带了个坏的结构要明说，别当成没带。
    let bad = serde_json::json!({"plans": "不是数组"});
    assert!(plans_override(&bad).is_err());
}

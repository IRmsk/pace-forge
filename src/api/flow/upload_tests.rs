use super::*;

/// 主体配速越界要明说，区间内不啰嗦。
///
/// 这条钉住的是「平均配速合规但主体越界」这个最容易被忽略的形态：
/// 4.25km / 24min 的平均配速 5'39"，起步窗口吃掉 40s 之后主体跑到 5'31"，
/// 学校区间 6'00"~10'00" 时逐点全红。
#[test]
fn body_pace_note_flags_out_of_range_body() {
    let note = body_pace_note(2000.0, 600, Some((6.0, 10.0))).expect("必须提示越界");
    assert!(note.contains("快于下界"), "{note}");
    assert!(note.contains("起步窗口"), "{note}");
    // 1500m / 700s 的主体配速约 7'20"，离两侧边界都有 1 分钟以上余量：
    // 只报一行信息，不带 `!` 前缀（那是「会标红」的语气）
    let info = body_pace_note(1500.0, 700, Some((6.0, 10.0))).expect("区间内也要报主体配速");
    assert!(!info.starts_with('!'), "{info}");
    assert!(info.contains("余量"), "{info}");
    // 而 1200m / 480s（6'07"，只差 7 秒）要提示「余量不足」
    let tight = body_pace_note(1200.0, 480, Some((6.0, 10.0))).expect("余量不足要提示");
    assert!(tight.starts_with('!'), "{tight}");
    // 没有配速区间、参数非法都返回 None，不 panic
    assert_eq!(body_pace_note(2000.0, 600, None), None);
    assert_eq!(body_pace_note(0.0, 600, Some((6.0, 10.0))), None);
    assert_eq!(body_pace_note(2000.0, 0, Some((6.0, 10.0))), None);
}

/// 自由跑才省略 `fivePointJson`，记分跑原样保留。
#[test]
fn free_run_omits_five_point_json() {
    let mut body = serde_json::json!({"fivePointJson": "{}", "runDistance": 1000});
    assert!(omit_five_point_for_free_run(&mut body, true));
    assert!(body.get("fivePointJson").is_none());
    assert_eq!(body["runDistance"], 1000);

    let mut keep = serde_json::json!({"fivePointJson": "{}"});
    assert!(!omit_five_point_for_free_run(&mut keep, false));
    assert!(keep.get("fivePointJson").is_some());
}

/// 静默窗口是「大于等于」，边界那一秒不能再挡。
#[test]
fn silence_window_is_inclusive() {
    let last = 1_700_000_000_000;
    assert!(!silence_ok(last, last));
    assert!(!silence_ok(last, last + SILENCE_SEC * 1000 - 1));
    assert!(silence_ok(last, last + SILENCE_SEC * 1000));
}

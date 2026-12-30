use super::*;

use super::fixed::*;



use crate::track::TrackPoint;

use std::collections::HashSet;

/// 四条高频驳回码必须有针对性提示，其余码不能瞎编。
///
/// 这条同时钉住可达性：`expect_ok` 对 11016 直接返回 Err（所以早先
/// `if err != 0 && err != 10000` 的 match 是死代码），现在由 Err 分支里
/// 的 `reject_hint` 接手。
#[test]
fn reject_hints_are_reachable_and_specific() {
    for code in [11016i64, 10003, 10121, 10603] {
        assert!(!reject_hint(code).is_empty(), "错误码 {code} 缺针对性提示");
    }
    assert_eq!(reject_hint(10000), "", "成功码不该有提示");
    assert_eq!(reject_hint(0), "");
    assert_eq!(reject_hint(-1), "");
    assert_eq!(reject_hint(-10000), "", "集群故障走 expect_ok 的长文案");
    // 反面证据：11016 在 expect_ok 处就已经是 Err，拿不到 Value
    assert!(crate::api::client::expect_ok(r#"{"error":11016,"message":"x"}"#).is_err());
}

/// 给旧测试造一份 sim，桶用确定值（不依赖 OU 随机）。
pub(super) fn test_sim(p: &SubmitParams, pts: &[TrackPoint]) -> crate::track::SimResult {
    let _ = p;
    let n = (p.total_time_sec / 10).max(1) as usize;
    let per = (f64::from(p.total_steps.max(0)) / n as f64).ceil() as i32;
    // 桶的 `queueNum` 与点位同一条 floor 分区，`su` 用**桶**自己的起步窗口
    // （`startup_sec/10` 整桶截断），不是点位那个 `su`。
    let su = crate::track::buckets::bucket_startup(p.total_time_sec);
    crate::track::SimResult {
        speeds: vec![2.8; pts.len().max(1)],
        cadences: vec![160.0; pts.len().max(1)],
        strides: vec![1.05; pts.len().max(1)],
        total_steps: p.total_steps,
        avg_cadence: 160.0,
        speed_buckets: (0..n)
            .map(|i| crate::track::SpeedBucket {
                distance: 28.0,
                begin_time: p.start_time_ms + i as i64 * 10_000,
                end_time: p.start_time_ms + (i as i64 + 1) * 10_000,
                flag: p.start_time_ms,
                id: 60_000 + i as i64,
                state: 0,
                queue_num: crate::track::queue_num(i, n, su),
            })
            .collect(),
        step_buckets: (0..n)
            .map(|i| crate::track::StepBucket {
                steps_num: per,
                begin_time: p.start_time_ms + i as i64 * 10_000,
                end_time: p.start_time_ms + (i as i64 + 1) * 10_000,
                flag: p.start_time_ms,
                id: 60_000 + i as i64,
                max_diff: 2,
                min_diff: 0,
                avg_diff: 1,
                state: 0,
                queue_num: crate::track::queue_num(i, n, su),
            })
            .collect(),
        actual_length_m: p.total_distance_m as f64,
    }
}

/// 抹掉 `geeToken` 的值（签名原文里是 `geeToken=…&`，JSON 里是
/// `"geeToken": "…"`）。每次加密换随机盐，值不参与「报文结构是否被改坏」的比较。
fn redact_marker(s: &str, marker: &str, stops: &[char]) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find(marker) {
        out.push_str(&rest[..i + marker.len()]);
        out.push_str("<REDACTED>");
        let after = &rest[i + marker.len()..];
        let end = after.find(stops).unwrap_or(after.len());
        rest = &after[end..];
    }
    out.push_str(rest);
    out
}

/// 抹掉每次都会变的字段：`geeToken`（随机盐）和它派生的 `signature`。
/// 签名原文的其余部分照常逐字比较，签名算法本身不会因此漏掉。
fn scrub_volatile(s: &str) -> String {
    let s = redact_marker(s, "\"geeToken\": \"", &['"']);
    let s = redact_marker(&s, "\"signature\": \"", &['"']);
    let s = redact_marker(&s, "geeToken=", &['&', '"']);
    let s = redact_marker(&s, "signature=", &['&', '"']);
    // `include_str!` 拿到的是工作区里的 fixture。Windows 上若按 CRLF 检出，
    // 每行会多一个 `\r`，与生成的 LF 文本逐字比必然红（CI 的 windows-latest
    // 就是这么红的）。统一成 LF 再比，比较对象的字节数不受平台影响。
    s.replace("\r\n", "\n")
}

/// 报文口径的字节级护栏（#60）：同一组输入必须产出逐字节相同的
/// `objectKey` / 签名原文 / 点位数组 / `save/record`。
///
/// 这个提交前对 `submit.rs` 做过两次大改（点位统一构造、桶序列对齐），
/// 每次都得靠人在真机上比对才敢说「没变」。现在把当前 HEAD 的产物钉成
/// 一份 fixture，后续拆函数只做搬移——搬完这里红了，就说明搬出了问题，
/// 不用等真机。更新方式：`UPDATE_GOLDEN=1 cargo test --lib golden`。
#[test]
fn built_payload_is_byte_identical_golden() {
    let p = params();
    let pts = points();
    let sim = test_sim(&p, &pts);
    let sub = build(&p, &pts, &[], &sim).expect("报文应能组装");
    let mut got = String::new();
    got.push_str("object_key: ");
    got.push_str(&sub.object_key);
    got.push_str("\ncanonical: ");
    got.push_str(&sub.canonical);
    got.push_str("\npoints: ");
    got.push_str(&serde_json::to_string(&sub.points).unwrap());
    got.push_str("\nsave_record: ");
    got.push_str(&serde_json::to_string_pretty(&sub.save_record).unwrap());
    got.push('\n');
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/golden/submit_payload.txt"
    );
    if std::env::var("UPDATE_GOLDEN").is_ok() {
        std::fs::write(path, &got).expect("写 golden 文件");
        return;
    }
    let want = include_str!("../../../tests/golden/submit_payload.txt");
    // `geeToken` 每次加密都换随机盐，值本身不参与「报文结构是否被改坏」的判断。
    assert_eq!(
        scrub_volatile(&got),
        scrub_volatile(want),
        "报文变了。如果这次是**有意**改口径，跑 UPDATE_GOLDEN=1 更新 fixture 并说明原因；\
         如果只是拆函数，说明搬移出错"
    );
}

fn params() -> SubmitParams {
    SubmitParams {
        uid: "123456".into(),
        unid: "88".into(),
        uuid: "00000000-0000-4000-8000-000000000001".into(),
        sport_type: 1,
        total_distance_m: 2000,
        total_time_sec: 720,
        total_steps: 2300,
        start_time_ms: 1_730_000_000_000,
        stop_time_ms: 1_730_000_720_000,
        sel_distance_m: 1800,
        sel_run_time_sec: 600,
        policy: "1".into(),
        run_area_id: 7,
        geo_fences_json: "[]".into(),
        total_ascent: 0,
        alt_range: None,
    }
}

fn points() -> Vec<TrackPoint> {
    let n = 200;
    let step = 720_000 / i64::from(n - 1);
    (0..n)
        .map(|i| TrackPoint {
            lat: 30.5 + f64::from(i) * 1e-5,
            lon: 104.0,
            time_ms: if i == n - 1 {
                1_730_000_000_000 + 720_000
            } else {
                1_730_000_000_000 + i64::from(i) * step
            },
        })
        .collect()
}

#[test]
fn speed_is_pace_not_velocity() {
    // 2000m / 720s → 配速 6.0 分/km → 6000
    assert_eq!(speed_field(2000.0, 720), 6000);
    // 若误按 m/s×1000 会得到 2777，明显不同
    assert_ne!(
        speed_field(2000.0, 720),
        (2000.0f64 / 720.0 * 1000.0).round() as i64
    );
    assert_eq!(speed_field(0.0, 720), 0);
    assert_eq!(speed_field(2000.0, 0), 0);
}

#[test]
fn speed_is_rounded_to_two_decimals_like_device() {
    // 真机 setSpeed：(long)(round2(配速) * 1000)
    // 1007m / 407s → 配速 6.7360… → 6.74 → 6740（不是 6736）
    assert_eq!(speed_field(1007.0, 407), 6740);
    // 非整齐配速下，末位恒为 0 —— 这是官方客户端的可辨特征
    for (dis, t) in [
        (2000.0, 720),
        (1007.0, 407),
        (5000.0, 1801),
        (1234.5, 399),
        (3000.0, 1111),
    ] {
        let v = speed_field(dis, t);
        assert_eq!(v % 10, 0, "{dis}m/{t}s 的 speed 应为 {v}，末位必须是 0");
    }
}

#[test]
fn payload_has_all_required_fields() {
    let sim = test_sim(&params(), &points());
    let sub = build(&params(), &points(), &[], &sim).unwrap();
    let v = &sub.save_record;
    for k in [
        "allLocJson",
        "fivePointJson",
        "speedPerTenSec",
        "stepsPerTenSec",
        "signature",
        "speed",
        "avgStepFreq",
        "complete",
        "unCompleteReason",
        "totalDis",
        "totalTime",
        "totalSteps",
        "uid",
        "uuid",
        "sportType",
    ] {
        assert!(v.get(k).is_some(), "缺字段 {k}");
    }
}

#[test]
fn nested_json_is_double_serialized() {
    let sim = test_sim(&params(), &points());
    let sub = build(&params(), &points(), &[], &sim).unwrap();
    let v = &sub.save_record;
    // allLocJson 必须是**空串**，与真机一致，点集只走 OBS 的 run_data。
    // 注意：这不是「画不出线」的原因——详情接口对这类提交固定回
    // allLocJson=null、jsonFromObs=1，塞点也一样（实测 50/50）。
    assert_eq!(v["allLocJson"], json!(""), "allLocJson 应发空串");
    assert!(
        !sub.points.is_empty(),
        "点集要在 Submission.points 里备着给 OBS/自检用"
    );

    // speedPerTenSec / stepsPerTenSec 是**数组**，不要套成字符串。
    // 早先按 allLocJson 的模式一起套了，提交回来 -10000。
    assert!(v["speedPerTenSec"].is_array(), "speedPerTenSec 应为数组");
    assert!(v["stepsPerTenSec"].is_array(), "stepsPerTenSec 应为数组");
    assert!(!v["speedPerTenSec"].as_array().unwrap().is_empty());
    assert!(!v["stepsPerTenSec"].as_array().unwrap().is_empty());
}

/// 签名里的 bool 必须是小写。
///
/// Android 的 `String.valueOf(false)` 是 `"false"`，而 Rust 的
/// `false.to_string()` 是 `"false"`、手写 `"False"` 就成了大写。
/// 差一个字母，服务端直接回 10501 验证签名失败。
#[test]
fn sign_bool_is_lowercase() {
    let sim = test_sim(&params(), &points());
    let sub = build(&params(), &points(), &[], &sim).unwrap();
    let orig = sub.save_record["originalSign"].as_str().unwrap();
    assert!(
        !orig.contains("=True") && !orig.contains("=False"),
        "originalSign 里出现大写 bool: {orig}"
    );
    assert!(orig.contains("getPrize=false"), "getPrize 应为小写: {orig}");
    assert!(orig.contains("complete="), "complete 应参与签名");
}

#[test]
fn signature_is_32_hex() {
    let sim = test_sim(&params(), &points());
    let sub = build(&params(), &points(), &[], &sim).unwrap();
    let sig = sub.save_record["signature"].as_str().unwrap();
    assert_eq!(sig.len(), 32);
    assert!(sig.chars().all(|c| c.is_ascii_hexdigit()));
}

#[test]
fn complete_flag_follows_targets() {
    let sim = test_sim(&params(), &points());
    // 达标
    let sub = build(&params(), &points(), &[], &sim).unwrap();
    assert_eq!(sub.save_record["complete"], true);
    assert_eq!(sub.save_record["unCompleteReason"], 0);

    // 不达标
    let mut p = params();
    p.sel_distance_m = 5000;
    let sub2 = build(&p, &points(), &[], &sim).unwrap();
    assert_eq!(sub2.save_record["complete"], false);
    assert_eq!(sub2.save_record["unCompleteReason"], 10);
}

#[test]
fn buckets_match_duration() {
    let sim = test_sim(&params(), &points());
    let sub = build(&params(), &points(), &[], &sim).unwrap();
    let sb = sub.save_record["speedPerTenSec"]
        .as_array()
        .expect("speedPerTenSec 应为数组");
    assert_eq!(sb.len(), 72, "720s 应有 72 个桶");
    let st = sub.save_record["stepsPerTenSec"]
        .as_array()
        .expect("stepsPerTenSec 应为数组");
    assert_eq!(st.len(), 72, "步数桶也要 72 个");
}

#[test]
fn object_key_shape() {
    let sim = test_sim(&params(), &points());
    let sub = build(&params(), &points(), &[], &sim).unwrap();
    // 详情页 key：run_data/{YYYYMMDDHH}/{uuid}.json
    assert!(
        sub.object_key.starts_with("run_data/"),
        "{}",
        sub.object_key
    );
    assert!(sub.object_key.ends_with(".json"), "{}", sub.object_key);
    assert!(
        sub.object_key
            .contains("00000000-0000-4000-8000-000000000001")
    );
}

#[test]
fn submit_buckets_use_60000_ids() {
    let p = params();
    let sim = test_sim(&p, &points());
    let sub = build(&p, &points(), &[], &sim).unwrap();
    let sp = &sub.save_record["speedPerTenSec"];
    let arr = sp.as_array().expect("speedPerTenSec 应该是数组");
    assert!(!arr.is_empty());
    assert_eq!(arr[0]["id"], 60000);
    assert_eq!(arr[1]["id"], 60001);

    // `queueNum` 与点位同一条 floor 分区：起步窗口固定 40 秒 ⇒ 桶网格上
    // `40/10 = 4` 个整桶，所以前 4 个桶是 0；之后 `ceil((72-1-4)/24) = 3`
    // 个桶一档。旧口径（15.5% 外推成 112 秒）是 11 个整桶。
    let n = arr.len();
    assert_eq!(n, 72);
    let su = crate::track::buckets::bucket_startup(p.total_time_sec);
    assert_eq!(su, 4, "40 秒的起步窗口落在 4 个整桶上");
    for (i, b) in arr.iter().enumerate() {
        let want = crate::track::queue_num(i, n, su);
        assert_eq!(b["queueNum"], want, "第 {i} 个速度桶 queueNum 错");
    }
    assert_eq!(arr[0]["queueNum"], 0, "起步段首个桶是 0 档");
    assert_eq!(arr[su]["queueNum"], 1, "出起步窗口的桶从 1 起");
    // 起步窗口 4 桶之后还剩 67 个格子铺 24 档 → 步长 ceil(67/24)=3，
    // `24×3 = 72 > 67`，所以只用到第 23 档（真机 555 秒那组走到 17 档）。
    // 上限仍是 24，绝不会出现桶序号 71。
    assert_eq!(arr[n - 1]["queueNum"], 23, "720 秒末桶落在第 23 档");
    assert!(arr.iter().all(|b| b["queueNum"].as_i64().unwrap() <= 24));

    // stepsPerTenSec 用同样的 id / queueNum 规则
    let sa = sub.save_record["stepsPerTenSec"]
        .as_array()
        .expect("应为数组");
    assert_eq!(sa[0]["id"], 60000);
    for (i, b) in sa.iter().enumerate() {
        let want = crate::track::queue_num(i, n, su);
        assert_eq!(b["queueNum"], want, "第 {i} 个步频桶 queueNum 错");
    }
    // 全场量纲必须是 0..24，不是桶序号 0..71（旧实现就是这么错的）
    let max = arr
        .iter()
        .map(|b| b["queueNum"].as_i64().unwrap())
        .max()
        .unwrap();
    assert!(max <= 24, "queueNum 上限 24，实际 {max}");
    assert!(max < n as i64 - 1, "不能退化成桶序号");
}

#[test]
fn rejects_empty_track() {
    assert!(build(&params(), &[], &[], &test_sim(&params(), &[])).is_err());
}

// ---- merged from former `mod point_shape_tests` ----

fn params_point_shape_tests() -> SubmitParams {
    SubmitParams {
        uid: "123456".into(),
        unid: "88".into(),
        uuid: "00000000-0000-4000-8000-000000000001".into(),
        sport_type: 1,
        total_distance_m: 2000,
        total_time_sec: 720,
        total_steps: 2300,
        start_time_ms: 1_790_000_000_000,
        stop_time_ms: 1_790_000_720_000,
        sel_distance_m: 1800,
        sel_run_time_sec: 600,
        policy: "1".into(),
        run_area_id: 7,
        geo_fences_json: "[]".into(),
        total_ascent: 0,
        alt_range: None,
    }
}

fn tp(lat: f64, lon: f64, t: i64) -> TrackPoint {
    TrackPoint {
        lat,
        lon,
        time_ms: t,
    }
}

/// 所有采样点的 `flag` 必须是**同一个**整场起始毫秒戳。
///
/// 这条断言原来写的是「逐点递增」，依据是一句没有真机样本的推测。
/// 真机样本 `evidence/obs_real_20261002.json` 里 114 个点的 flag
/// 全部等于 1790913882164（去重后只有 1 个值，跨度 0），segment_json /
/// speed_json / step_freq_json / laps_json / fixed_point_json 里也是
/// 这个值。时间进度由 totalTime（累计秒）和 gainTime（可读时间串）表达。
#[test]
fn flag_is_constant_across_points() {
    let pts: Vec<TrackPoint> = (0..10)
        .map(|i| {
            tp(
                31.2304 + i as f64 * 2e-4,
                101.4737,
                1_790_000_000_000 + i * 5000,
            )
        })
        .collect();
    let params_point_shape_tests = params_point_shape_tests();
    let sim = test_sim(&params_point_shape_tests, &pts);
    let sub = build(&params_point_shape_tests, &pts, &[], &sim).unwrap();
    let arr: Vec<serde_json::Value> = sub.points.clone();

    let flags: Vec<i64> = arr.iter().map(|p| p["flag"].as_i64().unwrap()).collect();
    let uniq: std::collections::HashSet<i64> = flags.iter().copied().collect();
    assert_eq!(uniq.len(), 1, "flag 只能有一个值，实际 {uniq:?}");
    assert_eq!(
        flags[0], params_point_shape_tests.start_time_ms,
        "flag 必须等于整场起始毫秒戳"
    );
    // 时间维度改由 totalTime 承担，它必须逐点递增
    let tt: Vec<i64> = arr
        .iter()
        .map(|p| p["totalTime"].as_i64().unwrap())
        .collect();
    assert!(
        tt.windows(2).all(|w| w[1] >= w[0]),
        "totalTime 必须单调不减，实际 {tt:?}"
    );
    assert!(tt.last().unwrap() > &tt[0], "totalTime 要能表达时间进度");
}

/// 采样点字段值域必须落在真机观测范围内，且相互自洽。
///
/// 这条测试锁的是「注释声称 vs 代码实际」，同时把取值区间钉在真机样本
/// `evidence/obs_real_20261002.json` 上：`count` 实测 40~53、`bdA`
/// 实测 142.4~158.5（东北某平原校区）、`radius` 实测 1.4~2.3。早先按 10~34 /
/// 20~64 / 3.6~4.3 生成，三处都与真机差一截。
///
/// 同时锁 `speed`(km/h) 与 `bdS`(m/s) 的单位关系：这两个字段早先各夹
/// 各的区间，速度落在两端时 `speed/3.6` 和 `bdS` 对不上。
#[test]
fn point_field_ranges_match_real_device() {
    // 走一段圆弧：直线轨迹的方位角必然恒定，测不出 bdD 是否真的在算
    let pts: Vec<TrackPoint> = (0..200)
        .map(|i| {
            let a = i as f64 * 0.03;
            tp(
                31.2304 + (a.cos() - 1.0) * 0.008,
                101.4737 + a.sin() * 0.008,
                1_790_000_000_000 + i * 1700,
            )
        })
        .collect();
    let params_point_shape_tests = params_point_shape_tests();
    let sim = test_sim(&params_point_shape_tests, &pts);
    let sub = build(&params_point_shape_tests, &pts, &[], &sim).unwrap();
    let arr: Vec<serde_json::Value> = sub.points.clone();

    // ① 卫星数：真机 40~53（众数 46~49），且不是常量
    let counts: Vec<i64> = arr.iter().map(|p| p["count"].as_i64().unwrap()).collect();
    for &c in &counts {
        assert!((40..=53).contains(&c), "count={c} 超出真机 40~53");
    }
    let uniq: std::collections::HashSet<i64> = counts.iter().copied().collect();
    assert!(
        uniq.len() >= 8,
        "count 只有 {} 种取值，等于常量",
        uniq.len()
    );

    // ② 海拔：真机 142.4~158.5（东北某平原校区），相邻点不许跳变
    let alts: Vec<f64> = arr.iter().map(|p| p["bdA"].as_f64().unwrap()).collect();
    for &a in &alts {
        assert!((142.0..=158.5).contains(&a), "bdA={a} 超出真机 142~158");
    }
    let spread = alts.iter().cloned().fold(f64::MIN, f64::max)
        - alts.iter().cloned().fold(f64::MAX, f64::min);
    assert!(spread > 5.0, "海拔跨度只有 {spread:.1}m，太像常量");
    let max_step = alts
        .windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0, f64::max);
    // 真机相邻点 |ΔbdA|: 均值 1.13 / p90 2.9 / max 4.7，所以上限放到 4.0
    assert!(
        max_step < 4.0,
        "相邻点海拔跳变 {max_step:.2}m，比真机噪声大"
    );

    // ③ 航向角：首点 0，其余在 [0,360) 且有变化
    let bearings: Vec<f64> = arr.iter().map(|p| p["bdD"].as_f64().unwrap()).collect();
    assert_eq!(bearings[0], 0.0, "首点没有上一点，航向记 0");
    for &b in &bearings {
        assert!((0.0..360.0).contains(&b), "bdD={b} 超出 [0,360)");
    }
    let buniq: std::collections::HashSet<String> =
        bearings.iter().map(|b| format!("{b:.1}")).collect();
    assert!(
        buniq.len() > 5,
        "bdD 只有 {} 种取值，恒 0 是老问题",
        buniq.len()
    );

    // ④ gainTime：非空且是可读时间串
    for p in &arr {
        let g = p["gainTime"].as_str().unwrap();
        assert_eq!(g.len(), 19, "gainTime 应为 19 位时间串，实际 {g:?}");
        assert_eq!(&g[4..5], "-", "gainTime 格式不对: {g}");
        assert_eq!(&g[10..11], " ", "gainTime 格式不对: {g}");
    }

    // ⑤ `speed` 是**配速 min/km**、`avgSpeed` 是**点间速度 m/s**，
    //    两者之间恒有 `speed × avgSpeed = 1000/60 = 16.6667`。
    //
    //    这条断言是被审计（AUDIT-round A2）点名改掉的那一条：原来写的是
    //    `bdS == speed/3.6`，把「speed 是 km/h」当成不变量，于是单位认反
    //    也照样绿。配速与 km/h 的区别就在这个乘积上——写成乘积关系，
    //    「speed 当 km/h 发」会让乘积变成 16.667/v² 量级（v≈3 时差 9 倍），
    //    一眼就红。
    for (i, p) in arr.iter().enumerate() {
        let speed = p["speed"].as_f64().unwrap();
        let avg = p["avgSpeed"].as_f64().unwrap();
        let bds = p["bdS"].as_f64().unwrap();
        if avg <= 0.0 {
            // 速度为 0 的点：真机三项都是硬 0，不是 ∞、也不是截断的大数
            assert_eq!(speed, 0.0, "第 {i} 点 avgSpeed=0 但 speed={speed}");
            assert_eq!(bds, 0.0, "第 {i} 点 avgSpeed=0 但 bdS={bds}");
            continue;
        }
        let want = 1_000.0 / (60.0 * avg);
        assert!(
            (speed - want).abs() <= want * 0.01 + 0.01,
            "第 {i} 点 speed={speed} 应为配速 {want:.4}（speed 是 min/km，不是 km/h）"
        );
        // bdS 是低通后的同一个量（m/s），与 avgSpeed 同量纲、慢一拍，
        // 单点残差真机最大 2.0 m/s，这里放宽到 3.2 只锁「量级/量纲」。
        let gap = (bds - avg).abs();
        assert!(
            gap <= 3.2,
            "第 {i} 点 bdS={bds} 与 avgSpeed={avg} 差 {gap:.2}，\
             不是同一个量纲（bdS 是 m/s 的低通值，不是 speed/3.6）"
        );
    }
}

/// 海拔不能是常量。
#[test]
fn altitude_varies() {
    let pts: Vec<TrackPoint> = (0..40)
        .map(|i| {
            tp(
                31.2304 + i as f64 * 2e-4,
                101.4737,
                1_790_000_000_000 + i * 5000,
            )
        })
        .collect();
    let params_point_shape_tests = params_point_shape_tests();
    let sim = test_sim(&params_point_shape_tests, &pts);
    let sub = build(&params_point_shape_tests, &pts, &[], &sim).unwrap();
    let arr: Vec<serde_json::Value> = sub.points.clone();

    let alts: Vec<f64> = arr.iter().map(|p| p["bdA"].as_f64().unwrap()).collect();
    // 恒 1.0 是「这个点没有海拔数据」的特征，服务端据此算累计爬升
    assert!(
        alts.iter().any(|&a| a > 1.5),
        "海拔应脱离 1.0，实际均值约 {}",
        alts.iter().sum::<f64>() / alts.len() as f64
    );

    // 相邻点变化要有真机量级的上限：195 秒的跑步走 2026-12-14 真机海拔
    // 曲线的起步段（16m 量程 = 模板 60.3m 的 0.27 倍），模板自然斜率最大
    // 3.5m/s → 5 秒间隔上界 3.5×0.27×5 ≈ 4.6m，再留白噪余量。
    let max_step = alts
        .windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0, f64::max);
    assert!(
        max_step < 5.0,
        "相邻点海拔跳变 {max_step:.2}m，超过真机曲线在 16m 量程下的自然斜率"
    );

    // 整条轨迹要有起伏
    let mean = alts.iter().sum::<f64>() / alts.len() as f64;
    let var = alts.iter().map(|a| (a - mean).powi(2)).sum::<f64>() / alts.len() as f64;
    assert!(
        var.sqrt() > 0.05,
        "海拔标准差 {} 太小，等于一条直线",
        var.sqrt()
    );
}

#[test]
fn altitude_respects_requested_range() {
    let pts: Vec<TrackPoint> = (0..200)
        .map(|i| {
            tp(
                31.2304 + i as f64 * 2e-4,
                101.4737,
                1_790_000_000_000 + i * 5000,
            )
        })
        .collect();
    let mut params_point_shape_tests = params_point_shape_tests();
    // 高原校区：200~260m
    params_point_shape_tests.alt_range = Some((200.0, 260.0));
    let sim = test_sim(&params_point_shape_tests, &pts);
    let sub = build(&params_point_shape_tests, &pts, &[], &sim).unwrap();
    let alts: Vec<f64> = sub
        .points
        .iter()
        .map(|p| p["bdA"].as_f64().unwrap())
        .collect();

    let lo = alts.iter().cloned().fold(f64::INFINITY, f64::min);
    let hi = alts.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
    assert!(
        lo >= 200.0 - 0.05 && hi <= 260.0 + 0.05,
        "海拔越界：实际 {lo:.1}~{hi:.1}，要求 200~260"
    );
    // 均值要靠近中点，不能整条贴着下界（那说明幅值没铺开）
    let mean = alts.iter().sum::<f64>() / alts.len() as f64;
    assert!(
        (mean - 230.0).abs() < 18.0,
        "均值 {mean:.1} 偏离区间中点 230 太多"
    );
    // 区间拉高到 60m（= 真机 12-14 记录的量程）后，相邻 5 秒点允许出现
    // 真机同款陡段：模板最陡 3.52m/s ⇒ 5 秒上界 17.6m（真机同记录 5 秒
    // 采样 max 12.3m）。超过这个斜率就不是回放的那条曲线了。
    let max_step = alts
        .windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0, f64::max);
    assert!(
        max_step < 3.6 * 5.0 + 0.5,
        "相邻点海拔跳变 {max_step:.2}m 超过真机最大斜率 3.5m/s × 5s（真机同记录 12.3m）"
    );
}

#[test]
fn altitude_range_rejects_bad_input() {
    let pts: Vec<TrackPoint> = (0..30)
        .map(|i| {
            tp(
                31.2304 + i as f64 * 2e-4,
                101.4737,
                1_790_000_000_000 + i * 5000,
            )
        })
        .collect();
    let mut params_point_shape_tests = params_point_shape_tests();
    // 给反了：应当忽略，退回默认 150±8（真机 bdA 实测 142.4~158.5）
    params_point_shape_tests.alt_range = Some((300.0, 100.0));
    let sim = test_sim(&params_point_shape_tests, &pts);
    let sub = build(&params_point_shape_tests, &pts, &[], &sim).unwrap();
    let mean = sub
        .points
        .iter()
        .map(|p| p["bdA"].as_f64().unwrap())
        .sum::<f64>()
        / sub.points.len() as f64;
    assert!(
        (mean - 150.0).abs() < 12.0,
        "反向区间应退回默认基准 150，实际均值 {mean:.1}"
    );
}

#[test]
fn all_loc_json_has_server_fields() {
    let pts = vec![
        tp(31.2304, 101.4737, 1_790_000_000_000),
        tp(31.2306, 101.4741, 1_790_000_005_000),
        tp(31.2309, 101.4745, 1_790_000_010_000),
    ];
    let params_point_shape_tests = params_point_shape_tests();
    let sim = test_sim(&params_point_shape_tests, &pts);
    let sub = build(&params_point_shape_tests, &pts, &[], &sim).unwrap();
    let arr: Vec<serde_json::Value> = sub.points.clone();
    assert_eq!(arr.len(), 3);

    let p0 = &arr[0];
    // lat/lng 是**占位 -1.0**，真实坐标只走 gLat/gLng。
    //
    // 这个断言中间被反着改过一次（改成「lat 必须是真坐标 BD-09」），
    // 依据是「服务端按 lat/lng 判点位」的推测。真机样本
    // evidence/obs_real_20261002.json 里 114 个点的 lat/lng 无一例外
    // 都是 -1.0，所以按真机对齐只能填 -1.0；判点位取 gLat/gLng
    // （verify_view 也是从 gLat/gLng 反解轨迹的）。
    for (i, q) in arr.iter().enumerate() {
        assert_eq!(
            q["lat"].as_f64().unwrap(),
            -1.0,
            "第 {i} 个点 lat 不是 -1.0"
        );
        assert_eq!(
            q["lng"].as_f64().unwrap(),
            -1.0,
            "第 {i} 个点 lng 不是 -1.0"
        );
    }
    // 另一套坐标在 gLat/gLng，已转到 gcj02
    assert!(p0["gLat"].as_f64().unwrap() > 31.0);
    assert!(p0["gLng"].as_f64().unwrap() > 101.0);
    assert_ne!(p0["gLat"].as_f64().unwrap(), 31.2304, "应该是转换后的坐标");
    assert_eq!(p0["coorType"], "gcj02");

    // 关键字段齐全
    for k in [
        "avgSpeed",
        "flag",
        "id",
        "locType",
        "queueNum",
        "radius",
        "speed",
        "state",
        "totalDis",
        "totalTime",
        "type",
        "validDis",
        "validTime",
    ] {
        assert!(p0.get(k).is_some(), "缺字段 {k}");
    }
    // 真机点里没有 steps 字段（步数只在 segment_json / laps_json 里）
    assert!(p0.get("steps").is_none(), "真机没有 steps 字段，不该多发");

    // type 只认最新真机（实测账号，104 点）：起点 5、倒数第二 3、末点 6，
    // 其余全 0。老样本那套 7 / -1 / 2 已经不对了，见 `ptype` 处的注释。
    assert_eq!(arr[0]["type"], 5, "真机起点 type=5");
    let last = arr.len() - 1;
    assert_eq!(arr[last]["type"], 6, "终点 type=6");
    assert_eq!(arr[last - 1]["type"], 3, "倒数第二个点 type=3");
    // 中间那些必须是 0，不能再冒出 -1 / 2 / 7
    for (i, q) in arr.iter().enumerate().take(last - 1).skip(1) {
        assert_eq!(
            q["type"].as_i64(),
            Some(0),
            "第 {i} 点 type 应为 0，实际 {:?}",
            q["type"]
        );
    }

    // 累计量递增
    let d0 = arr[0]["totalDis"].as_f64().unwrap();
    let d2 = arr[2]["totalDis"].as_f64().unwrap();
    assert!(d2 > d0, "累计里程要递增");

    // speed 是**配速 min/km**，不是 km/h。
    //
    // 原来这条写的是 `sp > 1.0 && sp < 30.0`（「speed 应在 km/h 量级」）——
    // 配速 2.6~16.7 也全部落在这个区间里，所以这条断言根本区分不了两种
    // 口径，正是 A2（单位认反）能溜过去的原因。现在改成拿报文自己的
    // `totalDis`/`totalTime` 反算点间速度，要求 `speed` 与
    // `1000/(60v)` 的相对误差 <1%：按 km/h 发的话这里会差 (16.67/v) 倍。
    let (d1, d2) = (
        arr[1]["totalDis"].as_f64().unwrap(),
        arr[2]["totalDis"].as_f64().unwrap(),
    );
    let (t1, t2) = (
        arr[1]["totalTime"].as_i64().unwrap(),
        arr[2]["totalTime"].as_i64().unwrap(),
    );
    // 生成侧把点间速度夹到 MAX_POINT_SPEED_MPS（这件事本身在
    // `speed_is_pace_not_velocity` 之外没有别处断，夹完的配速照样满足
    // 同一条等式），所以这里用夹过的 v 反算期望值。
    let v = ((d2 - d1) / (t2 - t1) as f64).min(MAX_POINT_SPEED_MPS);
    let sp = arr[2]["speed"].as_f64().unwrap();
    let want = 1_000.0 / (60.0 * v);
    assert!(
        (sp - want).abs() / want < 0.01,
        "speed={sp} 与配速 1000/(60v)={want:.4} 相对误差超过 1%\
         （v={v:.3}m/s；若 speed 是 km/h 这里会是 v×3.6={:.3}）",
        v * 3.6
    );
    // 同一时刻 bdS 是 m/s 量级（≈v），不是 speed/3.6
    let bs = arr[2]["bdS"].as_f64().unwrap();
    assert!(
        (bs - v).abs() <= 3.2,
        "bdS={bs} 与点间速度 v={v:.3}m/s 差得太多（bdS 不是 speed/3.6）"
    );
}

#[test]
fn point_types_cover_realistic_mix() {
    let n = 200;
    let pts: Vec<TrackPoint> = (0..n)
        .map(|i| {
            tp(
                31.2304 + f64::from(i) * 1e-5,
                101.4737,
                1_790_000_000_000 + i64::from(i) * 5000,
            )
        })
        .collect();
    let p0 = params_point_shape_tests();
    let sim = test_sim(&p0, &pts);
    let sub = build(&p0, &pts, &[], &sim).unwrap();
    let arr: Vec<serde_json::Value> = sub.points.clone();

    let mut types = std::collections::HashSet::new();
    for p in &arr {
        types.insert(p["type"].as_i64().unwrap());
    }
    // 新版真机（实测账号，104 点）分布 {0: 101, 3: 1, 5: 1, 6: 1}
    assert!(types.len() >= 2, "点位类型要有变化，实际 {types:?}");
    for t in &types {
        assert!(
            [0, 3, 5, 6].contains(t),
            "type={t} 不在新版真机取值集合里（老样本的 -1/2/7 已废弃）"
        );
    }
    // 老样本那套必须彻底不出现
    for gone in [-1, 1, 2, 7] {
        assert!(
            !types.contains(&gone),
            "type={gone} 是老样本口径，新版真机不发"
        );
    }
}

use super::body_pace_note;

use super::day_key_of;

use super::stadium::*;

use super::*;

use crate::api::submit::{self, FixedPoint, SubmitParams};

use crate::track::{Checkpoint, KinParams, TrackPoint};

use base64::Engine;

use flate2::read::GzDecoder;

use serde_json::json;

use std::io::Read;

#[test]
fn epoch_is_1970_01_01() {
    assert_eq!(day_key_of(0), "1970-01-01");
}

#[test]
fn leap_day_is_handled() {
    // 2020-02-29 12:00 UTC = 东八区 20:00
    let ms = 1_582_977_600_000i64; // 2020-02-29T12:00:00Z
    assert_eq!(day_key_of(ms), "2020-02-29");
    // 2021-02-28T00:00:00Z → 东八区 08:00，仍是 28 日（非闰年没有 29 日）
    let ms2 = 1_614_499_200_000i64;
    assert_eq!(day_key_of(ms2), "2021-02-28");
}

#[test]
fn ignores_utc_vs_local_but_uses_plus8() {
    // 2026-11-23T15:30:00Z = 东八区 23:30 → 仍是 23 日
    let ms = 1_795_447_800_000i64;
    assert_eq!(day_key_of(ms), "2026-11-23");
}

// ---- merged from former `mod body_pace_tests` ----

/// 已经越界：2km/600s，扣除 40 秒起步窗口后主体约 4'40"，快于 5'00" 下界。
#[test]
fn too_fast_body_is_flagged() {
    let note = body_pace_note(2000.0, 600, Some((5.0, 10.0))).unwrap();
    assert!(note.contains("快于下界"), "{note}");
}

/// 2km/16min：主体 7'12"，落在区间中央，不该报警。
#[test]
fn central_body_is_not_warned() {
    let note = body_pace_note(2000.0, 960, Some((5.0, 10.0))).unwrap();
    assert!(note.starts_with("[pace] 主体配速"), "{note}");
    assert!(!note.starts_with('!'), "不该是警告：{note}");
}

/// 贴边：2km/720s，扣掉 40 秒起步窗口后主体配速 5'40"，距 5'00" 下界 40 秒。
/// 这就是用户那张图「在 5' 线上反复穿越」的直接成因。
#[test]
fn hugging_the_edge_warns() {
    let note = body_pace_note(2000.0, 720, Some((5.0, 10.0))).unwrap();
    assert!(note.starts_with("! [pace]"), "{note}");
    assert!(note.contains("距区间边界只有"), "{note}");
    assert!(note.contains("5'40"), "应报出主体配速，实际 {note}");
}

/// 太慢：主体超过上界。
#[test]
fn too_slow_body_is_flagged() {
    let note = body_pace_note(2000.0, 1500, Some((5.0, 10.0))).unwrap();
    assert!(note.contains("慢于上界"), "{note}");
}

#[test]
fn no_policy_means_no_note() {
    assert!(body_pace_note(2000.0, 720, None).is_none());
}

#[test]
fn degenerate_inputs_are_silent() {
    assert!(body_pace_note(0.0, 720, Some((5.0, 10.0))).is_none());
    assert!(body_pace_note(2000.0, 0, Some((5.0, 10.0))).is_none());
    assert!(body_pace_note(2000.0, 720, Some((0.0, 0.0))).is_none());
}

/// 区间上下界写反了也要能认（`speedTop` / `speedBottom` 语义不保证）。
#[test]
fn reversed_range_is_normalized() {
    let a = body_pace_note(2000.0, 720, Some((5.0, 10.0))).unwrap();
    let b = body_pace_note(2000.0, 720, Some((10.0, 5.0))).unwrap();
    assert_eq!(a, b);
}

// ---- merged from former `mod obs_tests` ----

/// OBS 对象必须是 10 个键，且每个值都是 gzip+base64。
///
/// 之前传的是明文 JSON，键名也不同，服务端读不出轨迹，详情页显示
/// 「这条记录没有轨迹坐标」。
#[test]
fn obs_payload_has_ten_gzipped_keys() {
    use flate2::read::GzDecoder;
    use std::io::Read;

    let start_ms = 1_793_966_000_000i64;
    let pts: Vec<crate::track::TrackPoint> = (0..50)
        .map(|i| crate::track::TrackPoint {
            lat: 31.23 + f64::from(i) * 5.0 / 111_320.0,
            lon: 121.47,
            time_ms: start_ms + i64::from(i) * 1500,
        })
        .collect();
    let sim = crate::track::SimResult {
        speeds: vec![3.0; 50],
        cadences: vec![150.0; 50],
        strides: vec![1.2; 50],
        total_steps: 300,
        avg_cadence: 150.0,
        speed_buckets: vec![],
        step_buckets: vec![],
        actual_length_m: 1000.0,
    };
    // 点位走唯一构造点（`build_points`），与提交报文同一份来源
    let loc = crate::api::submit::build_points(&pts, &[], start_ms, None).expect("points");
    let v = detail_payload_rrid(&sim, "123", 99, start_ms, "U", "[]", &loc);

    let keys: Vec<&String> = v.as_object().unwrap().keys().collect();
    // 真机对象顶层就是这 10 个键（evidence/obs_real_20261002.json），
    // 没有 extension_json——早先按两处参考实现多发了第 11 个键。
    assert_eq!(keys.len(), 10, "必须是 10 个键，实际 {keys:?}");
    assert!(v.get("extension_json").is_none(), "真机没有 extension_json");
    // 键名清单来自真机抓包（协议事实）。
    for k in [
        "rrid",
        "uuid",
        "uid",
        "run_data",
        "fixed_point_json",
        "segment_json",
        "speed_json",
        "step_freq_json",
        "laps_json",
        "runFaceCheck",
    ] {
        assert!(v.get(k).is_some(), "缺 key: {k}");
    }

    // 每个值都要能 base64 解码 + gzip 解压
    for k in keys {
        let raw = v[k].as_str().unwrap_or_else(|| panic!("{k} 不是字符串"));
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(raw)
            .unwrap_or_else(|e| panic!("{k} base64 解码失败: {e}"));
        assert_eq!(&bytes[..2], &[31, 139], "{k} 不是 gzip 头");
        let mut out = String::new();
        GzDecoder::new(&bytes[..])
            .read_to_string(&mut out)
            .unwrap_or_else(|e| panic!("{k} gzip 解压失败: {e}"));
    }
}

// ---- merged from former `mod tests` ----

/// 回归：只有用户明确选了操场才反推跑道。
///
/// 「自动规划」被 `run_mode == 1` 一条判据带到 `try_stadium_track`，
/// 打卡点围成矩形就判成操场，画出一条不在跑道上的椭圆。
#[test]
fn stadium_attempt_requires_explicit_choice() {
    assert!(should_try_stadium(1, true), "选了操场绕圈，试");
    assert!(!should_try_stadium(1, false), "选了自动规划，不试");
    assert!(!should_try_stadium(2, true), "户外跑没有操场可绕");
}

/// 自由跑报文省略 fivePointJson；记分跑原样保留。
#[test]
fn free_run_omits_five_point_json() {
    let mut body = json!({ "sportType": 4, "fivePointJson": "{}", "uid": "1" });
    assert!(omit_five_point_for_free_run(&mut body, true));
    assert!(
        body.get("fivePointJson").is_none(),
        "自由跑不应带 fivePointJson"
    );
    assert_eq!(body["sportType"], json!(4), "其余字段不动");

    let mut scored = json!({ "sportType": 1, "fivePointJson": "{}" });
    assert!(!omit_five_point_for_free_run(&mut scored, false));
    assert!(scored.get("fivePointJson").is_some(), "记分跑必须保留");
}

/// 自由跑默认关闭：Default 不得悄悄改变记分跑行为。
#[test]
fn free_run_defaults_off() {
    assert!(!RunParams::default().free_run);
}

/// 回归：补跑时刻必须按校时偏移搬到服务器轴上。
///
/// 原来 `Some(t) => t + 0..4000` 只加了抖动，`skew` 只写进日志就被丢掉——
/// 本机时钟偏快时，补跑记录落到服务器未来轴，被「开始 + 时长 ≤ 现在」
/// 驳回（与「现在跑」同一条判据，只堵了一个入口）。
#[test]
fn rerun_start_shifts_onto_server_clock() {
    let local_t = 1_790_913_882_164i64;
    // 本机快 10 分钟 → 服务器比本机慢 → skew = -600_000
    let shifted = rerun_start_ms(local_t, Some(-600_000));
    assert_eq!(shifted, local_t - 600_000);
    assert!(shifted < local_t, "本机偏快时补跑时刻必须往前挪");

    // 本机慢 3 分钟 → skew = +180_000
    assert_eq!(rerun_start_ms(local_t, Some(180_000)), local_t + 180_000);
    // 校时失败时保持原值，不做隐式偏移
    assert_eq!(rerun_start_ms(local_t, None), local_t);
}

/// 「现在跑」生成的记录必须**整条落在过去**：服务端判据是
/// 「开始 + 时长 ≤ 服务器当前时间」，早先这里写成 `now + 0~5s`，
/// 导致 stopTime 必然在未来、自检还查不出来。
#[test]
fn immediate_run_lands_entirely_in_the_past() {
    let now = 1_790_913_882_164i64;
    for dur in [1i64, 60, 600, 3600, 11_000] {
        for margin in [5_000i64, 9_000] {
            let start = start_for_immediate_run(now, dur, margin);
            let stop = start + dur * 1000;
            assert_eq!(stop, now - margin, "时长 {dur}s 时 stop 应为 now-margin");
            assert!(stop < now, "时长 {dur}s：stopTime 落到了未来");
        }
    }
}

/// 标准 400m 跑道的半径不能被上限压小。
///
/// 原来 `radius` 是 `clamp(20, 30)`，而第 1 道运行半径是 36.8——整圈
/// 往里缩 6.8 米，直段直接落进中央足球场。实测三种打卡点分布（外沿、
/// 内场边线、内场里面）算出来全是 30，一个都没跑掉。
#[test]
fn stadium_radius_keeps_standard_400m_track() {
    let lat0 = 47.386;
    let lng0 = 103.956;
    let klat = crate::track::geo::m_per_deg_lat(lat0);
    let klng = crate::track::geo::m_per_deg_lng(lat0);
    let mk = |dy: f64, dx: f64| Checkpoint {
        lat: lat0 + dy / klat,
        lng: lng0 + dx / klng,
        glat: lat0 + dy / klat,
        glon: lng0 + dx / klng,
        name: "P".into(),
    };
    // 标准 400m 跑道外框：长 84.39+2*46.26 ≈ 177，宽 2*46.26 ≈ 92.5
    let (half_l, half_w) = (88.5, 46.26);
    let cps = vec![
        mk(0.0, -half_l),
        mk(0.0, half_l),
        mk(2.0 * half_w, -half_l),
        mk(2.0 * half_w, half_l),
    ];
    let logs: std::rc::Rc<std::cell::RefCell<Vec<String>>> = Default::default();
    let l2 = std::rc::Rc::clone(&logs);
    let mut log = move |s: &str| l2.borrow_mut().push(s.to_string());
    let r = try_stadium_track(&cps, &[], 2000.0, 10.0, 42, &mut log);
    drop(log);
    assert!(r.is_some(), "标准 400m 外框该认成操场");

    let got = logs.borrow();
    // 日志里那句带 半径XXm，抠出来核对没被压到 30
    let line = got
        .iter()
        .find(|l| l.contains("操场绕圈"))
        .expect("缺少操场日志");
    let rad: f64 = line
        .split("半径")
        .nth(1)
        .and_then(|t| t.split('m').next())
        .and_then(|t| t.parse().ok())
        .unwrap_or(0.0);
    assert!(
        (rad - 36.8).abs() < 1.0,
        "标准 400m 外框应该直接按第 1 道 36.8m 生成，实际 {rad}m：{line}"
    );
    assert!(
        got.iter().any(|l| l.contains("标准 400m")),
        "应该走标准跑道那条分支：{got:?}"
    );
}

/// 造一个 major×minor 矩形四角的打卡点（用来喂外框形状判据）。
///
/// 沿用上面那条测试的坐标约定：**长轴在东西向**（经度），短轴在南北向（纬度）。
fn rect_checkpoints(major: f64, minor: f64) -> Vec<Checkpoint> {
    let (lat0, lng0) = (47.386, 103.956);
    let klat = crate::track::geo::m_per_deg_lat(lat0);
    let klng = crate::track::geo::m_per_deg_lng(lat0);
    let (dx, dy) = (major / 2.0, minor / 2.0);
    [(-dx, -dy), (dx, -dy), (dx, dy), (-dx, dy)]
        .into_iter()
        .map(|(x, y)| Checkpoint {
            lat: lat0 + y / klat,
            lng: lng0 + x / klng,
            glat: lat0 + y / klat,
            glon: lng0 + x / klng,
            name: "P".into(),
        })
        .collect()
}

/// issue #37：**太圆**的外框不该按跑道拟合。
///
/// 长宽比之前只有上限没有下限，123×86（1.43）这种形状会漏过去；而且它
/// 正好卡在「小场拟合」的两个容差之间（|123-160|=37<30 不成立，但
/// 130.8×93.5 是 29.2<30 与 18.5<20 两边都擦边命中）⇒ 按半径 26m 生成
/// （真跑道 36.8）⇒ 打卡点落到圈外 ⇒ 只能硬吸附 ⇒ 里程缩水 11.6%、
/// 点位顺序乱，服务端按「按顺序通过所有点位」判失败。
///
/// ⚠️ **但它也不该退回「路线规划」**：那条是「折线 + 每段一条鼓出弧」，
/// 在图上是一团交叠的乱线（实测上报尺度上 >25° 的急转 41 处、>60° 24 处、
/// 最大 152°）⇒ 一样会被服务端判「运动数据有问题」（type=0）。
///
/// ⇒ 改走「按点位数组序穿过全部打卡点的闭合样条环」：同样是绕圈，
/// 但穿过点位、全程光滑，里程与点位首次经过次序都成立。
/// 服务端实测（2026-11-30，rrid 1200000004）：这样提交后
/// status=0 / isCheat=0 / reasonList 五项全 PASS，**无 type=0**。
#[test]
fn stadium_too_round_frame_falls_back_to_loop_track() {
    for (major, minor) in [(123.0, 86.0), (130.8, 93.5)] {
        let cps = rect_checkpoints(major, minor);
        let logs: std::rc::Rc<std::cell::RefCell<Vec<String>>> = Default::default();
        let l2 = std::rc::Rc::clone(&logs);
        let mut log = move |s: &str| l2.borrow_mut().push(s.to_string());
        let r = try_stadium_track(&cps, &[], 2000.0, 10.0, 42, &mut log);
        drop(log);
        assert!(
            r.is_some(),
            "外框 {major}×{minor}m 太圆（长宽比 {:.2}），应改走闭合样条环",
            major / minor
        );
        assert!(
            logs.borrow().iter().any(|l| l.contains("太圆")),
            "应该说明是「太圆」而改走样条环：{:?}",
            logs.borrow()
        );
    }
}

/// 160×75 的外框不该被新加的长宽比下限挡掉（长宽比 2.13，远在 1.5 之上）。
///
/// ⚠️ 这条**测的不是小场分支**：标准 400m 的容差是长 ±28 / 宽 ±22，
/// |160-177|=17、|75-92.5|=17.5 都落在容差里 ⇒ 160×75 先被
/// 「标准 400m」分支认走。所以它守的是「新下限不误伤标准分支」。
/// 真正走小场分支的用 140×65（见下一条）。
#[test]
fn stadium_160x75_not_rejected_by_aspect_floor() {
    let cps = rect_checkpoints(160.0, 75.0);
    let logs: std::rc::Rc<std::cell::RefCell<Vec<String>>> = Default::default();
    let l2 = std::rc::Rc::clone(&logs);
    let mut log = move |s: &str| l2.borrow_mut().push(s.to_string());
    let r = try_stadium_track(&cps, &[], 2000.0, 10.0, 42, &mut log);
    drop(log);
    assert!(r.is_some(), "160×75 不该被长宽比下限挡掉");
    assert!(
        !logs.borrow().iter().any(|l| l.contains("太圆")),
        "160×75 的长宽比是 2.13，不该被判成太圆：{:?}",
        logs.borrow()
    );
}

/// 小场分支必须真的被走到。
///
/// 140×65 不满足标准跑道尺寸（长轴差 37m > 容差 28m），但满足小场的
/// 尺寸（|140-160|=20<30、|65-75|=10<20）、短轴（65 ≤ 140×0.55=77）
/// 与形状条件 ⇒ 必须进「280m 校内小场」分支。
///
/// 断言落在日志上（小场分支的日志先输出，不依赖后面的贴合检查结果）。
#[test]
fn stadium_small_oval_branch_is_reached() {
    let cps = rect_checkpoints(140.0, 65.0);
    let logs: std::rc::Rc<std::cell::RefCell<Vec<String>>> = Default::default();
    let l2 = std::rc::Rc::clone(&logs);
    let mut log = move |s: &str| l2.borrow_mut().push(s.to_string());
    let _ = try_stadium_track(&cps, &[], 2000.0, 10.0, 42, &mut log);
    drop(log);
    assert!(
        logs.borrow().iter().any(|l| l.contains("280m 校内小场")),
        "140×65 应进入小场分支：{:?}",
        logs.borrow()
    );
}

/// 「小场」分支要的是**形状**，不是两个独立容差各自擦边。
///
/// 135×85（长宽比 1.59）会落进小场分支的两个容差里
/// （|135-160|=25<30、|85-75|=10<20），但短轴占了长轴的 0.63 ——
/// 真实小场是 160×75、短轴只占 0.47。按半径 26m 生成会把打卡点甩到圈外，
/// 所以「短轴明显短于长轴」这条形状一致性要一起判。
#[test]
fn stadium_does_not_fit_a_roundish_frame_as_small_oval() {
    let cps = rect_checkpoints(135.0, 85.0);
    let logs: std::rc::Rc<std::cell::RefCell<Vec<String>>> = Default::default();
    let l2 = std::rc::Rc::clone(&logs);
    let mut log = move |s: &str| l2.borrow_mut().push(s.to_string());
    let _ = try_stadium_track(&cps, &[], 2000.0, 10.0, 42, &mut log);
    drop(log);
    assert!(
        !logs.borrow().iter().any(|l| l.contains("小场")),
        "135×85 的短轴占长轴 0.63，不该按 280m 小场（半径 26m）生成：{:?}",
        logs.borrow()
    );
}

/// 四角围成跑道外框 → 认成操场，生成的椭圆首尾闭合。
#[test]
fn stadium_detects_oval_from_four_corners() {
    let lat0 = 47.386;
    let lng0 = 103.956;
    let klat = crate::track::geo::m_per_deg_lat(lat0);
    let klng = crate::track::geo::m_per_deg_lng(lat0);
    let mk = |dy: f64, dx: f64| Checkpoint {
        lat: lat0 + dy / klat,
        lng: lng0 + dx / klng,
        glat: lat0 + dy / klat,
        glon: lng0 + dx / klng,
        name: "P".into(),
    };
    // 100(长) × 60(宽) 米，四个角
    let cps = vec![
        mk(0.0, -50.0),
        mk(0.0, 50.0),
        mk(60.0, -50.0),
        mk(60.0, 50.0),
    ];
    let logs: std::rc::Rc<std::cell::RefCell<Vec<String>>> = Default::default();
    let l2 = std::rc::Rc::clone(&logs);
    let mut log = move |s: &str| l2.borrow_mut().push(s.to_string());
    let r = try_stadium_track(&cps, &[], 2000.0, 10.0, 42, &mut log);
    drop(log);

    let pts = r.expect("100×60m 的四角应该识别成操场");
    assert!(pts.len() > 80, "点数 {} 太少", pts.len());
    // 首尾不闭合是设计——campus_oval_track 带一段 15~35m 的入场尾巴，
    // 真机轨迹也是这样（人从场外走进跑道才开始计圈）。所以这里断言
    // 总长度落在目标附近，而不是断言闭合。
    let len = crate::track::geo::path_length(&pts);
    assert!(
        (len - 2000.0).abs() < 400.0,
        "长度 {len:.0}m 偏离目标 2000m 太多"
    );
    let got = logs.borrow();
    assert!(
        got.iter().any(|l| l.contains("操场绕圈")),
        "缺少操场日志: {got:?}"
    );
}

/// 打卡点散在几百米范围 → 不是操场，必须返回 None 走路线规划。
#[test]
fn stadium_rejects_scattered_checkpoints() {
    let lat0 = 47.386;
    let lng0 = 103.956;
    let klat = crate::track::geo::m_per_deg_lat(lat0);
    let klng = crate::track::geo::m_per_deg_lng(lat0);
    let mk = |dy: f64, dx: f64| Checkpoint {
        lat: lat0 + dy / klat,
        lng: lng0 + dx / klng,
        glat: lat0 + dy / klat,
        glon: lng0 + dx / klng,
        name: "P".into(),
    };
    // 校园各处的点：横跨 500m
    let cps = vec![
        mk(0.0, 0.0),
        mk(0.0, 500.0),
        mk(300.0, 0.0),
        mk(300.0, 500.0),
    ];
    let logs: std::rc::Rc<std::cell::RefCell<Vec<String>>> = Default::default();
    let l2 = std::rc::Rc::clone(&logs);
    let mut log = move |s: &str| l2.borrow_mut().push(s.to_string());
    let r = try_stadium_track(&cps, &[], 2000.0, 10.0, 42, &mut log);
    drop(log);
    assert!(r.is_none(), "500m 跨度的打卡点不该识别成操场");
    let got = logs.borrow();
    assert!(
        got.iter().any(|l| l.contains("不像操场")),
        "应该记一条回退原因: {got:?}"
    );
}

/// 「田径场中」这类内场点位（距跑道 16~45m）：轨迹必须凹进去一段才
/// 经过它。吸附了几次、最深多少米要打进日志——用户反馈「轨迹穿进
/// 足球场」时，从日志就能分辨是点位吸附（正常，必须打卡）还是跑偏。
#[test]
fn stadium_snaps_infield_checkpoint_and_logs() {
    let lat0 = 47.386;
    let lng0 = 103.956;
    let klat = crate::track::geo::m_per_deg_lat(lat0);
    let klng = crate::track::geo::m_per_deg_lng(lat0);
    let mk = |dy: f64, dx: f64| Checkpoint {
        lat: lat0 + dy / klat,
        lng: lng0 + dx / klng,
        glat: lat0 + dy / klat,
        glon: lng0 + dx / klng,
        name: "P".into(),
    };
    // 标准 400m 外框四角 + 一个场地正中的点位
    let cps = vec![
        mk(0.0, -88.5),
        mk(0.0, 88.5),
        mk(92.5, -88.5),
        mk(92.5, 88.5),
        mk(46.25, 0.0),
    ];
    let logs: std::rc::Rc<std::cell::RefCell<Vec<String>>> = Default::default();
    let l2 = std::rc::Rc::clone(&logs);
    let mut log = move |s: &str| l2.borrow_mut().push(s.to_string());
    let r = try_stadium_track(&cps, &[], 2000.0, 10.0, 42, &mut log);
    drop(log);
    let pts = r.expect("内场有一个点位也该生成操场轨迹（吸附过去）");
    let got = logs.borrow();
    assert!(
        got.iter().any(|l| l.contains("已吸附")),
        "内场点位被吸附时要写日志: {got:?}"
    );
    assert!(
        got.iter().any(|l| l.contains("打卡点贴合")),
        "要记录贴合统计: {got:?}"
    );
    // 吸附后的轨迹必须真的经过那个内场点位（30m 内）
    let mut best = f64::MAX;
    for q in &pts {
        best = best.min(crate::track::geo::distance(*q, (cps[4].lat, cps[4].lng)));
    }
    assert!(best < 30.0, "吸附后距内场点位 {best:.0}m，还是没经过它");
}

/// 吸附够不着的点位（>45m）必须拒绝操场形状，回退路线规划——计分跑
/// 漏打卡等于白烧一次提交额度。现在的尺寸保护让这种点位进不了操场
/// 分支，这条主要是防将来放宽阈值后悄悄漏打卡。
#[test]
fn stadium_cp_fits_rejects_far_checkpoint() {
    let pts = vec![(47.386, 103.956), (47.387, 103.956)];
    let cps = vec![Checkpoint {
        lat: 47.396,
        lng: 103.956,
        glat: 47.396,
        glon: 103.956,
        name: "远处".into(),
    }];
    let logs: std::rc::Rc<std::cell::RefCell<Vec<String>>> = Default::default();
    let l2 = std::rc::Rc::clone(&logs);
    let mut log = move |s: &str| l2.borrow_mut().push(s.to_string());
    assert!(
        !stadium_cp_fits(&pts, &cps, &mut log),
        "1.1km 外的点位不该判贴合"
    );
    drop(log);
    let got = logs.borrow();
    assert!(
        got.iter().any(|l| l.contains("漏打卡")),
        "拒绝时要写明后果: {got:?}"
    );
}

/// 操场多圈的 GPS 抖动必须随采样间距缩放：θ/σ 是在真机 14.9m 间距下
/// 标定的，固定值用在 5m 间距上逐点噪声占比翻三倍——#6 实测标准
/// 400m 一圈量出 429m（+7.3%），画出来一整条「河」。
#[test]
fn campus_oval_wobble_scales_with_spacing() {
    let spec = crate::track::OvalSpec {
        straight: 84.39,
        radius: 36.8,
        heading: 0.82,
        laps: 5.0,
    };
    let clean = 2.0 * spec.straight + 2.0 * std::f64::consts::PI * spec.radius;
    let clean_total = clean * spec.laps;
    for spacing in [5.2f64, 10.0, 14.9] {
        for seed in [42u64, 20_261_119, 7] {
            let pts = crate::track::campus_oval_track((47.386, 103.956), &spec, spacing, seed);
            let len = crate::track::geo::path_length(&pts);
            assert!(
                len < clean_total * 1.03 + 40.0,
                "间距 {spacing}m 种子 {seed}：操场轨迹 {len:.0}m，抖动把长度吹过头（目标 {clean_total:.0}m）"
            );
            assert!(
                len > clean_total,
                "间距 {spacing}m：{len:.0}m 比干净椭圆 {clean_total:.0}m 还短，轨迹断了"
            );
        }
    }
}

#[test]
fn silence_window() {
    let t0 = 1_730_000_000_000i64;
    assert!(silence_ok(t0, t0 + 600_000));
    assert!(silence_ok(t0, t0 + 700_000));
    assert!(!silence_ok(t0, t0 + 599_999));
    assert!(!silence_ok(t0, t0));
}

#[test]
fn detail_payload_has_required_fields() {
    let pts = vec![
        crate::track::TrackPoint {
            lat: 30.5,
            lon: 104.0,
            time_ms: 1000,
        },
        crate::track::TrackPoint {
            lat: 30.5001,
            lon: 104.0,
            time_ms: 2000,
        },
    ];
    let sim = crate::track::SimResult {
        speeds: vec![2.0],
        cadences: vec![150.0],
        strides: vec![0.8],
        total_steps: 100,
        avg_cadence: 150.0,
        speed_buckets: vec![],
        step_buckets: vec![],
        actual_length_m: 11.1,
    };
    let p = RunParams::default();
    let v = detail_payload(&pts, &sim, &p, "12345");
    for k in [
        "uid",
        "sportType",
        "totalDistance",
        "totalTime",
        "totalSteps",
        "route",
    ] {
        assert!(v.get(k).is_some(), "缺字段 {k}");
    }
    assert_eq!(v["route"].as_array().unwrap().len(), 2);
}

#[test]
fn default_params_are_sane() {
    let p = RunParams::default();
    assert!(p.distance_m > 0.0);
    assert!(p.duration_sec > 0);
    // 配速应该在合理区间
    let pace = 1000.0 / (p.distance_m / p.duration_sec as f64) / 60.0;
    assert!((3.0..=12.0).contains(&pace), "默认配速 {pace:.2} 不合理");
}

// ---- merged from former `mod fixed_point_payload_tests` ----

/// OBS 的 fixed_point_json 必须是裸点位数组。
///
/// 之前把主报文那层 envelope（{fivePointJson, useZip, runAreaId, ...}）
/// 整个塞进去，服务端解不出点位列表，`按顺序通过所有点位` 永远 False。
#[test]
fn fixed_point_json_is_bare_array() {
    let raw = r#"[{"lon":123.9,"lat":47.3,"position":1}]"#;
    let v: serde_json::Value = serde_json::from_str(raw).unwrap();
    assert!(v.is_array(), "必须是数组");
    assert_eq!(v.as_array().unwrap().len(), 1);
    assert!(v[0].get("position").is_some());
}

/// 从 envelope 里抽裸数组：主报文是双层，OBS 要单层。
#[test]
fn envelope_unwraps_to_bare_array() {
    let inner = r#"[{"lon":1.0,"lat":2.0,"position":3}]"#;
    let envelope = serde_json::json!({
        "fivePointJson": inner,
        "useZip": false,
        "runAreaId": 1668,
    })
    .to_string();
    let extracted = serde_json::from_str::<serde_json::Value>(&envelope)
        .ok()
        .and_then(|v| v.get("fivePointJson").cloned())
        .and_then(|v| v.as_str().map(|s| s.to_string()))
        .unwrap_or_default();
    assert_eq!(extracted, inner);
    let arr: serde_json::Value = serde_json::from_str(&extracted).unwrap();
    assert!(arr.is_array());
}

/// 明细里的打卡点标记必须仍然落在正确的采样点上。
///
/// `position` 从「轨迹下标」改成「0..N-1 连续序号」之后，OBS 侧不能
/// 再拿它当轨迹下标用（那样会把 type=2 标到轨迹开头几个点上）。这里
/// 用一个 `position=0`、但实际落在第 25 个采样点附近的必到点验证：
/// 标记必须按坐标匹配出来，落在 23~27 之间。
#[test]
fn obs_checkpoint_marking_uses_coords_not_position() {
    use super::detail_payload_rrid;
    use base64::Engine;
    use flate2::read::GzDecoder;
    use std::io::Read;

    let start_ms = 1_794_561_660_939i64;
    let pts: Vec<crate::track::TrackPoint> = (0..50)
        .map(|i| crate::track::TrackPoint {
            lat: 31.23 + f64::from(i) * 5.0 / 111_320.0,
            lon: 121.47,
            time_ms: start_ms + i64::from(i) * 1500,
        })
        .collect();
    let sim = crate::track::SimResult {
        speeds: vec![3.0; 50],
        cadences: vec![150.0; 50],
        strides: vec![1.2; 50],
        total_steps: 300,
        avg_cadence: 150.0,
        speed_buckets: Vec::new(),
        step_buckets: Vec::new(),
        actual_length_m: 245.0,
    };
    // 必到点坐标 = 第 25 个采样点；报文里 position 是 0（连续序号），
    // 与轨迹下标 25 毫无关系——这正是改动的核心。
    let target = &pts[25];
    let inner = serde_json::json!([{
        "flag": start_ms,
        "glat": target.lat,
        "glon": target.lon,
        "id": 81,
        "isFixed": 1,
        "isPass": true,
        "lat": target.lat,
        "lon": target.lon,
        "pointName": "P25",
        "position": 0,
        "state": 0,
    }]);
    let five = serde_json::json!({
        "fivePointJson": inner.to_string(),
        "freedomShowFence": false,
        "geoFencesJson": "[]",
        "runAreaId": -1,
        "useZip": false,
    })
    .to_string();

    // 点位由 `build_points` 造一次，OBS 明细原样复用。这份明细不带必到点
    // （传 `&[]`，无必到点跑法的新口径）：`allLocJson` 里不撒打卡标记
    // （见下面 marked 的断言），`isPass` 由 `fixed_point_items` 按坐标命中
    // 算进 `fivePointJson`，两条路径互不依赖。
    let loc = crate::api::submit::build_points(&pts, &[], start_ms, None).expect("points");
    let obj = detail_payload_rrid(&sim, "123", 99, start_ms, "U", &five, &loc);
    let raw = obj["run_data"]
        .as_str()
        .expect("run_data 是 gzip+base64 字符串");
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(raw)
        .expect("base64");
    let mut text = String::new();
    GzDecoder::new(&bytes[..])
        .read_to_string(&mut text)
        .expect("gunzip");
    let run: serde_json::Value = serde_json::from_str(&text).unwrap();
    let loc: Vec<serde_json::Value> =
        serde_json::from_str(run["allLocJson"].as_str().unwrap()).unwrap();

    // 新版真机（实测账号，rrid 1200000009）的 allLocJson 里
    // **没有任何打卡标记**：这份夹具不带必到点（传 `&[]`），走无必到点
    // 跑法的新口径 `{0: 101, 3: 1, 5: 1, 6: 1}`。带必到点的计分跑才会
    // 撒 `type=2`（见 submit::PointTypeScheme 与 issue #8 的回归）。
    let marked: Vec<usize> = loc
        .iter()
        .enumerate()
        .filter(|(_, q)| q["type"].as_i64() == Some(2))
        .map(|(i, _)| i)
        .collect();
    assert!(
        marked.is_empty(),
        "新版真机不撒 type=2 打卡标记（App 靠 fivePointJson 渲染），实际撒了 {} 个: {marked:?}",
        marked.len()
    );
    // 命中判定半径 10m、采样间距 5m，所以「首次命中」可能是第 24 个点，
    // 加上 ±2 的标记窗口，形成一段连续标记。
    //
    // `type=2` 同时也是「次一级打卡 / 弱定位」，`point_json_full` 会给
    // 普通采样点按 5% 概率撒这个值（真机分布里 type=2 有 5 个点），所以
    // 这里不断言「全部标记都落在窗口内」——只断言**打卡点本身**被标到：
    // 第 25 个点必须在标记集合里，且标记不能整体跑到轨迹开头（那样就是
    // 又把 `position` 当轨迹下标用了）。
    // 新版真机不发 type=2，上面已断言 marked 为空；这里保留「position 不能
    // 被当成轨迹下标」的另一半检查：fivePointJson 的 position 必须是 0..N-1
    // 连续序号，一旦又变成轨迹下标（0/71/88/170/51 那种），App 会少画点位。
    let fps: Vec<serde_json::Value> = serde_json::from_str::<serde_json::Value>(&five)
        .ok()
        .and_then(|v| v.get("fivePointJson").cloned())
        .and_then(|v| v.as_str().and_then(|x| serde_json::from_str(x).ok()))
        .unwrap_or_default();
    assert!(!fps.is_empty(), "fivePointJson 不能为空");
    for (i, f) in fps.iter().enumerate() {
        assert_eq!(
            f["position"].as_i64(),
            Some(i as i64),
            "第 {i} 个必到点的 position 必须是连续序号，实际 {:?}",
            f["position"]
        );
    }
}

// ---- merged from former `mod single_point_source_tests` ----

// A4：**自检那份点位必须就是上传那份**（`docs/fix/FIX-A4-SINGLE-POINT-SOURCE.md`）。
//
// 修复前同一条轨迹被造了两次点位：
//
// - `submit::build` 那份：`seed = start_ms ^ φ`、做过 `smooth_point_speed`、
//   带打卡点（`type=2` / `isFixed`）；
// - `flow::detail_payload_rrid` 那份（**真正进 OBS 的**）：`seed = start_ms`、
//   不平滑、不带打卡点。
//
// 于是 `id` / `count` / `radius` / `type` / `bdA` 逐点不同，`isFixed`、
// `type=2` 只有上传那份才有——自检守着一份没人会看到的报文。
//
// 这组测试拿一条 1683m / 555 秒、5 个打卡点的离线对象（不联网、不提交）
// 逐元素逐字段比对两份，白名单只允许 envelope 级字段。

/// 真机 rrid 1200000001 的起始毫秒戳（点位 `flag` 用同一个值）。
const START_MS: i64 = 1_790_913_882_164;

const DURATION_SEC: i64 = 555;

/// envelope（`save/record` body）层允许不同的字段。
///
/// 全部是「必然不同」的身份 / 派生字段：自检用占位 uid/uuid，
/// 签名与 geeToken 由它们派生，`runAreaId` 与 `geoFencesJson` 是围栏层。
/// **点位数组的字段一个都不在这里**——见 [`POINT_ALLOWED_DIFFS`]。
const ENVELOPE_ALLOWED_DIFFS: &[&str] = &[
    "uid",
    "selectedUnid",
    "uuid",
    "signature",
    "originalSign",
    "geeToken",
    "runAreaId",
    "fivePointJson",
];

/// 点位字段的允许差异白名单：**空**。逐元素逐字段必须完全相等。
const POINT_ALLOWED_DIFFS: &[&str] = &[];

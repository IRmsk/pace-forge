/// 点位对象的全部字段名（`point_json_full` 的 27 个键）。
///
/// 只用来钉住一件事：**envelope 白名单里不许混进点位字段**。
const POINT_FIELDS: &[&str] = &[
    "avgSpeed",
    "bdA",
    "bdD",
    "bdG",
    "bdS",
    "coorType",
    "count",
    "dtr",
    "flag",
    "gLat",
    "gLng",
    "gainTime",
    "id",
    "lat",
    "lng",
    "locType",
    "locationId",
    "queueNum",
    "radius",
    "speed",
    "state",
    "stepDistance",
    "totalDis",
    "totalTime",
    "type",
    "validDis",
    "validTime",
];

pub(super) struct Fixture {
    pub track: Vec<crate::track::TrackPoint>,
    pub fixed: Vec<FixedPoint>,
    pub sim: crate::track::SimResult,
    pub real_len: i64,
}

/// 离线造一条 1683m / 555s 的对象，带 5 个打卡点。
///
/// 链路与 `flow::dry_run` 的 ④⑤⑥ 完全一致（等时间采样 → compress_startup
/// → 吸附 → real_len → simulate），只是不起网络、不碰围栏与账号。
///
/// 采样那一环必须是**生产的等时间 5 秒**：下游所有断言（段表、速度三字段、
/// 点位字段、必到点与 `queueNum`）都是对着真机 114 点 / 555 秒 / 4.91 秒
/// 的节奏标定的，夹具换回等距离 5 米就变成「拿三倍密的点验真机形状」，
/// 结论再漂亮也不算数。
pub(super) fn fixture() -> Fixture {
    // 单圈 2×95 + 2π×25 ≈ 347m，4.85 圈 ≈ 1683m。
    let spec = crate::track::OvalSpec {
        straight: 95.0,
        radius: 25.0,
        heading: 0.3,
        laps: 4.723,
    };
    // 几何仍用 5m 密采样（拐角/形状靠它），上报点按 5 秒取。
    let xy = crate::track::campus_oval_track((47.3794, 103.9502), &spec, 5.0, 2026);
    let times =
        crate::track::sample_times(DURATION_SEC, START_MS, crate::track::SAMPLE_INTERVAL_SEC);
    let mut track: Vec<TrackPoint> = crate::track::sample_by_time(
        &xy,
        &times,
        // 与下方 SimParams.seed 同源：采样与仿真必须回放同一条曲线。
        2026,
        &KinParams::default(),
        1.0,
        8.0,
        &[],
        &[],
    );
    let st = crate::track::cadence_stats(&track);
    assert_eq!(
        st.points, 113,
        "夹具必须是 5 秒网格那个点数（真机 114 含一个重复时间戳）"
    );
    assert!(
        (st.mean_dt_sec - crate::track::REAL_MEAN_INTERVAL_SEC).abs() < 0.1,
        "夹具的节奏必须是真机的 4.91s/点，实际 {:.2}s",
        st.mean_dt_sec
    );
    crate::track::compress_startup(&mut track, START_MS, DURATION_SEC, None, &[]);

    // 5 个打卡点直接取轨迹顶点，保证「轨迹真的经过它们」（isPass=true）。
    let n = track.len();
    let fixed: Vec<FixedPoint> = (0..5)
        .map(|k| {
            let i = (n - 1) * (k + 1) / 6;
            let q = &track[i];
            FixedPoint {
                lat: q.lat,
                lon: q.lon,
                point_name: format!("打卡点{}", k + 1),
                // 点位接口只给 BD-09，GCJ 留 0 由 fixed_point_items 反算
                // （与 `flow::dry_run` 的映射一致）。
                glat: 0.0,
                glon: 0.0,
                // 夹具：第一个当固定打卡点，其余普通点
                is_fixed: if k == 0 { 1 } else { 0 },
            }
        })
        .collect();
    let snap_cps: Vec<(f64, f64)> = fixed.iter().map(|f| (f.lat, f.lon)).collect();
    crate::track::align_samples_to_checkpoints(&mut track, &snap_cps);
    crate::track::snap_checkpoints(&mut track, &snap_cps);

    let real_len = crate::track::geo::path_length(
        &track.iter().map(|q| (q.lat, q.lon)).collect::<Vec<_>>(),
    )
    .round() as i64;
    let timed: Vec<(f64, f64, i64)> = track.iter().map(|q| (q.lat, q.lon, q.time_ms)).collect();
    let sp = SimParams {
        total_distance_m: real_len as f64,
        total_sec: DURATION_SEC,
        start_ms: START_MS,
        target_steps: Some(1500),
        seed: 2026,
        ..Default::default()
    };
    let sim = simulate(&timed, &sp).expect("simulate");
    Fixture {
        track,
        fixed,
        sim,
        real_len,
    }
}

/// 自检那份的参数（`flow::dry_run` 里的 `probe`：身份是占位符、围栏 -1）。
pub(super) fn probe_params(f: &Fixture) -> SubmitParams {
    SubmitParams {
        uid: "10000000".into(),
        unid: "0".into(),
        uuid: "00000000-0000-4000-8000-000000000000".into(),
        sport_type: 1,
        total_distance_m: f.real_len,
        total_time_sec: DURATION_SEC,
        total_steps: f.sim.total_steps,
        start_time_ms: START_MS,
        stop_time_ms: START_MS + DURATION_SEC * 1000,
        sel_distance_m: 1500,
        sel_run_time_sec: DURATION_SEC,
        policy: "0".into(),
        run_area_id: -1,
        geo_fences_json: "[]".into(),
        total_ascent: 0,
        alt_range: None,
    }
}

/// 上传那份的参数（`flow::run_full` 里的 `params`：真实身份 + 真实围栏）。
pub(super) fn upload_params(f: &Fixture) -> SubmitParams {
    SubmitParams {
        uid: "123456".into(),
        unid: "88".into(),
        uuid: "0F8FAD5B-D9CB-469F-A165-70867728950E".into(),
        run_area_id: 1668,
        geo_fences_json: r#"[{"distance":0.0,"id":1668,"name":"学校","points":[]}]"#.into(),
        ..probe_params(f)
    }
}

/// OBS 对象里某个 gzip+base64 值解出明文。
fn unzip(v: &Value) -> String {
    let raw = v.as_str().expect("OBS 每个值都是字符串");
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(raw)
        .unwrap_or_else(|e| panic!("base64 解码失败: {e}"));
    let mut out = String::new();
    GzDecoder::new(&bytes[..])
        .read_to_string(&mut out)
        .unwrap_or_else(|e| panic!("gunzip 失败: {e}"));
    out
}

/// OBS 上传对象里**真正的点位数组**（`run_data.allLocJson`）。
fn uploaded_points(obj: &Value) -> Vec<Value> {
    let run: Value = serde_json::from_str(&unzip(&obj["run_data"])).expect("run_data 是 JSON");
    serde_json::from_str(run["allLocJson"].as_str().expect("allLocJson 是字符串"))
        .expect("allLocJson 是 JSON 数组")
}

/// `save_record.fivePointJson` 的内层点位数组（envelope → 串 → 数组）。
fn five_point_items(body: &Value) -> Vec<Value> {
    let env: Value = serde_json::from_str(
        body["fivePointJson"]
            .as_str()
            .expect("fivePointJson 是字符串"),
    )
    .expect("fivePointJson 是 JSON");
    serde_json::from_str(env["fivePointJson"].as_str().expect("内层是字符串"))
        .expect("内层是 JSON 数组")
}

/// 逐元素、逐字段比对两份点位。
fn assert_points_identical(a: &[Value], b: &[Value], label: &str) {
    assert_eq!(a.len(), b.len(), "{label}：点位数不同");
    for (i, (x, y)) in a.iter().zip(b.iter()).enumerate() {
        let (xo, yo) = (
            x.as_object()
                .unwrap_or_else(|| panic!("{label} 第 {i} 点不是对象")),
            y.as_object()
                .unwrap_or_else(|| panic!("{label} 第 {i} 点不是对象")),
        );
        let ka: Vec<&String> = xo.keys().collect();
        let kb: Vec<&String> = yo.keys().collect();
        assert_eq!(ka, kb, "{label} 第 {i} 点字段集合/顺序不同");
        for k in ka {
            if POINT_ALLOWED_DIFFS.contains(&k.as_str()) {
                continue;
            }
            assert_eq!(
                xo[k], yo[k],
                "{label} 第 {i} 点字段 `{k}` 不同：自检 {:?} vs 上传 {:?}",
                xo[k], yo[k]
            );
        }
    }
}

/// 两份 envelope 的差异只允许落在 [`ENVELOPE_ALLOWED_DIFFS`] 里。
fn assert_envelope_diff_allowlisted(a: &Value, b: &Value) {
    let (ao, bo) = (a.as_object().unwrap(), b.as_object().unwrap());
    let mut unexpected: Vec<String> = Vec::new();
    for k in ao.keys().chain(bo.keys()) {
        if ENVELOPE_ALLOWED_DIFFS.contains(&k.as_str()) {
            continue;
        }
        if ao.get(k) != bo.get(k) {
            unexpected.push(format!(
                "{k}: 自检 {:?} vs 上传 {:?}",
                ao.get(k).unwrap_or(&Value::Null),
                bo.get(k).unwrap_or(&Value::Null)
            ));
        }
    }
    assert!(
        unexpected.is_empty(),
        "envelope 出现了白名单外的差异：\n  {}",
        unexpected.join("\n  ")
    );
}

/// **A4 回归**：自检校验的点位 == 真正上传到 OBS 的点位。
///
/// 修复前这条断言必红（OBS 那份 `seed` 不同、没有平滑、没有打卡点）。
#[test]
fn selfcheck_and_upload_points_are_identical() {
    // 白名单只在 envelope 层，而且不许夹带点位字段
    assert!(
        POINT_ALLOWED_DIFFS.is_empty(),
        "点位字段的允许差异白名单必须是空的"
    );
    for f in POINT_FIELDS {
        assert!(
            !ENVELOPE_ALLOWED_DIFFS.contains(f),
            "envelope 白名单里混进了点位字段 `{f}`——点位必须逐字段相等"
        );
    }

    let f = fixture();

    // ① 自检那份：与 `flow::dry_run` 的 probe 一字不差地组装
    let probe =
        submit::build(&probe_params(&f), &f.track, &f.fixed, &f.sim).expect("自检报文应能组装");
    // ② 提交那份（真实身份 / 真实围栏）
    let up = upload_params(&f);
    let submission = submit::build(&up, &f.track, &f.fixed, &f.sim).expect("提交报文应能组装");
    // ③ 真正上传的那份：OBS 明细对象里的 run_data.allLocJson
    let five = submission.save_record["fivePointJson"]
        .as_str()
        .expect("fivePointJson")
        .to_string();
    let payload = detail_payload_rrid(
        &f.sim,
        &up.uid,
        1_328_288_734,
        START_MS,
        &up.uuid,
        &five,
        &submission.points,
    );
    let uploaded = uploaded_points(&payload);

    assert_eq!(uploaded.len(), f.track.len(), "OBS 点位数应与轨迹点数一致");
    assert_points_identical(&probe.points, &uploaded, "自检 vs OBS 上传");
    assert_points_identical(&probe.points, &submission.points, "自检 vs 提交");
    assert_points_identical(&submission.points, &uploaded, "提交 vs OBS 上传");

    // 必到点数组（id / isFixed / position / isPass）两份必须一致
    let fa = five_point_items(&probe.save_record);
    let fb = five_point_items(&submission.save_record);
    assert_eq!(fa.len(), 5, "应有 5 个必到点");
    assert_points_identical(&fa, &fb, "必到点：自检 vs 提交");
    // isFixed 默认全 0（见 submit::force_normal_point），但两个字段
    // 都必须**存在**，缺字段等于告诉服务端「这个点没有标记信息」。
    assert!(
        fa.iter().all(|p| p.get("isFixed").is_some()) && fa.iter().all(|p| p["isPass"] == true),
        "必到点必须带 isFixed/isPass 标记：{fa:?}"
    );

    // 计分跑必须撒 `type=2` 打卡标记（口径见 submit::PointTypeScheme）：
    // 撤掉它服务端会把记录判成自由跑不计成绩（issue #8）。这个夹具
    // 带 5 个必到点且全部命中，标记必须正好 5 个。
    let marked = probe
        .points
        .iter()
        .filter(|p| p["type"].as_i64() == Some(2))
        .count();
    assert_eq!(
        marked, 5,
        "计分跑的打卡标记应与必到点数一致，实际 {marked} 个"
    );

    // envelope 层：差异只允许出现在白名单里
    assert_envelope_diff_allowlisted(&probe.save_record, &submission.save_record);
}

/// 报告用：把两份点位前 6 个并排打出来（`--nocapture` 才有输出）。
#[test]
fn print_selfcheck_vs_upload_first_six_points() {
    let f = fixture();
    let probe = submit::build(&probe_params(&f), &f.track, &f.fixed, &f.sim).expect("probe");
    let up = upload_params(&f);
    let submission = submit::build(&up, &f.track, &f.fixed, &f.sim).expect("submit");
    let five = submission.save_record["fivePointJson"]
        .as_str()
        .expect("fivePointJson")
        .to_string();
    let payload = detail_payload_rrid(
        &f.sim,
        &up.uid,
        1_328_288_734,
        START_MS,
        &up.uuid,
        &five,
        &submission.points,
    );
    let uploaded = uploaded_points(&payload);

    let cell = |v: &Value| -> String {
        v.as_str()
            .map(|s| s.to_string())
            .unwrap_or_else(|| v.to_string())
    };
    println!(
        "[fixture] {} 点 / {}m / {}s / {} 步",
        f.track.len(),
        f.real_len,
        DURATION_SEC,
        f.sim.total_steps
    );
    println!("idx | 自检: id / count / radius / type / bdA | OBS 上传: 同五项");
    for (i, (a, b)) in probe.points.iter().zip(uploaded.iter()).take(6).enumerate() {
        let row = |q: &Value| {
            format!(
                "{:>14} {:>5} {:>6} {:>5} {:>8}",
                cell(&q["id"]),
                cell(&q["count"]),
                cell(&q["radius"]),
                cell(&q["type"]),
                cell(&q["bdA"])
            )
        };
        let mark = if a == b { "=" } else { "≠" };
        println!("{i:>3} | {} | {} {mark}", row(a), row(b));
    }
    println!("cp  | 自检: id / isFixed / position | OBS 上传(同一个 envelope): 同三项");
    for q in five_point_items(&submission.save_record) {
        println!(
            "{:>3} | {:>14} {:>5} {:>5} | {}",
            cell(&q["position"]),
            cell(&q["id"]),
            cell(&q["isFixed"]),
            cell(&q["position"]),
            q["pointName"].as_str().unwrap_or("")
        );
    }
    assert_points_identical(&probe.points, &uploaded, "自检 vs OBS 上传");
}

// ---- merged from former `mod issue37_tests` ----

/// issue #37：操场默认关闭，走路网/按序串点；显式开关才试。
#[test]
fn stadium_default_off() {
    assert!(!RunParams::default().prefer_stadium, "默认不试操场");
    assert!(!should_try_stadium(1, RunParams::default().prefer_stadium));
    assert!(should_try_stadium(1, true), "显式选操场才试");
}

fn circle_pts() -> Vec<(f64, f64)> {
    let lat0 = 47.386;
    let lng0 = 103.956;
    let klat = crate::track::geo::m_per_deg_lat(lat0);
    let klng = crate::track::geo::m_per_deg_lng(lat0);
    (0..360)
        .map(|d| {
            let a = f64::from(d).to_radians();
            (lat0 + 40.0 * a.sin() / klat, lng0 + 40.0 * a.cos() / klng)
        })
        .collect()
}

fn cp_at(deg: f64) -> Checkpoint {
    let lat0 = 47.386;
    let lng0 = 103.956;
    let klat = crate::track::geo::m_per_deg_lat(lat0);
    let klng = crate::track::geo::m_per_deg_lng(lat0);
    let a = deg.to_radians();
    Checkpoint {
        lat: lat0 + 40.0 * a.sin() / klat,
        lng: lng0 + 40.0 * a.cos() / klng,
        glat: lat0,
        glon: lng0,
        name: "P".into(),
    }
}

/// 造一个 major×minor 的矩形四角点位（用来喂外框判据）。
fn rounded_rect_points(major: f64, minor: f64) -> Vec<Checkpoint> {
    let (lat0, lng0) = (23.457, 113.499);
    let klat = crate::track::geo::m_per_deg_lat(lat0);
    let klng = crate::track::geo::m_per_deg_lng(lat0);
    let (dx, dy) = (major / 2.0, minor / 2.0);
    [(-dx, -dy), (dx, -dy), (dx, dy), (-dx, dy)]
        .into_iter()
        .map(|(x, y)| Checkpoint {
            lat: lat0 + y / klat,
            lng: lng0 + x / klng,
            glat: lat0,
            glon: lng0,
            name: "P".into(),
        })
        .collect()
}

#[test]
fn spatial_stadium_mode_uses_perimeter_order() {
    let base = rounded_rect_points(160.0, 75.0);
    let cps = vec![
        base[0].clone(),
        base[2].clone(),
        base[1].clone(),
        base[3].clone(),
    ];
    let mut log = |_s: &str| {};
    let track = stadium_spatial_track(&cps, &[], 2000.0, 5.0, 7, &mut log)
        .expect("spatial route should be available");
    let mut visits: Vec<_> = cps
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let first = track
                .iter()
                .position(|&p| crate::track::geo::distance(p, (c.lat, c.lng)) < 5.0)
                .expect("checkpoint on spatial route");
            (i, first)
        })
        .collect();
    visits.sort_by_key(|&(_, first)| first);
    let order: Vec<_> = visits.iter().map(|&(i, _)| i).collect();
    assert_eq!(order, vec![0, 2, 1, 3]);
}

/// issue #37：123×86 这类外框长宽比放行，但点位数组序与绕圈序不一致 → 闸拒。
#[test]
fn order_gate_rejects_out_of_order() {
    let pts = circle_pts();
    // 数组序 0,180,90,270 ≠ 绕圈首次经过序 0,90,180,270
    let cps = vec![cp_at(0.0), cp_at(180.0), cp_at(90.0), cp_at(270.0)];
    let mut log = |_s: &str| {};
    assert!(
        !stadium_point_order_ok(&pts, &cps, STADIUM_ORDER_RADIUS_OVAL_M, &mut log),
        "不同序必须回退"
    );
}

/// issue #37 补：外框「太圆」（长宽比 < 1.7）⇒ 不按跑道拟合。
///
/// 实测某校点位外框 130.8×93.5（长宽比 1.40）：短轴几乎等于标准跑道的
/// 92.5，长轴却短 26% —— 两头没有直道，不是跑道。以前会被「小场拟合」
/// 擦边命中（两个容差各自差一点），按半径 26m 生成 ⇒ 3 个打卡点落到圈外
/// 16~20m ⇒ 硬吸附出凹痕 ⇒ 里程缩水 11.6%。
///
/// 现在它也不该**退回路线规划**（那条路在图上是一团交叠的乱线），而是
/// 改走「按点位数组序穿过全部打卡点的闭合样条环」。
#[test]
fn too_round_frame_is_not_fitted_as_a_track() {
    let cps = rounded_rect_points(130.8, 93.5);
    let mut log = |_s: &str| {};
    let pts = try_stadium_track(&cps, &[], 2000.0, 5.0, 7, &mut log)
        .expect("太圆的外框不该按跑道拟合，但也不该退回路线规划，应改走样条环");
    for c in &cps {
        let best = pts
            .iter()
            .map(|q| crate::track::geo::distance(*q, (c.lat, c.lng)))
            .fold(f64::MAX, f64::min);
        // GPS 噪声（真机同款）会让点位差个 1~2m，报告层还会再吸附一次。
        assert!(best < 3.0, "点位应被命中，残距 {best:.2}m");
    }
    let mut log2 = |_s: &str| {};
    assert!(
        stadium_point_order_ok(&pts, &cps, STADIUM_ORDER_RADIUS_LOOP_M, &mut log2),
        "样条环的首次经过序必须与点位数组序一致"
    );
}

/// 标准 400m 外框（177×92.5）仍然照旧拟合 —— 新判据不许误伤真跑道。
#[test]
fn standard_400m_frame_is_still_fitted() {
    let cps = rounded_rect_points(177.0, 92.5);
    let mut log = |_s: &str| {};
    assert!(
        try_stadium_track(&cps, &[], 2000.0, 5.0, 7, &mut log).is_some(),
        "标准跑道外框不该被新判据拦掉"
    );
}

/// 真实小场（160×75，长宽比 2.13）仍然照旧拟合。
#[test]
fn small_oval_frame_is_still_fitted() {
    let cps = rounded_rect_points(160.0, 75.0);
    let mut log = |_s: &str| {};
    assert!(
        try_stadium_track(&cps, &[], 2000.0, 5.0, 7, &mut log).is_some(),
        "小场外框不该被新判据拦掉"
    );
}

/// 数组序与绕圈序一致 → 放行（真操场不被误杀）。
#[test]
fn order_gate_accepts_in_order() {
    let pts = circle_pts();
    let cps = vec![cp_at(0.0), cp_at(90.0), cp_at(180.0), cp_at(270.0)];
    let mut log = |_s: &str| {};
    assert!(
        stadium_point_order_ok(&pts, &cps, STADIUM_ORDER_RADIUS_OVAL_M, &mut log),
        "同序应放行"
    );
}

/// 两个点位落在**同一个采样点**上 ⇒ 服务端给它们算出同一个「经过位置」
/// ⇒ 经过位置序列不严格递增 ⇒ type=9 会挂；而顺序检查看不见这种形态
/// （相同下标按数组序稳定排列 ⇒ 不算逆序）⇒ 必须单报一条。
///
/// 实测踩过：起步里程压缩把窗口内几个打卡点一起压扁，相邻两个只剩
/// 5.5m < 命中半径 ⇒ 两次「首次经过」撞成同一下标 ⇒ 真机提交被判失败，
/// 而日志里点位残距全是 0.1m、看着毫无问题。
#[test]
fn point_order_flags_points_sharing_one_sample() {
    // #0 与 #1 都在下标 12 被命中（挨太近），#2/#3 在 20/30。
    let seen = vec![
        (0usize, 12i64, "A".to_string()),
        (1usize, 12i64, "B".to_string()),
        (2usize, 20i64, "C".to_string()),
        (3usize, 30i64, "D".to_string()),
    ];
    let logs: std::rc::Rc<std::cell::RefCell<Vec<String>>> = Default::default();
    let l2 = std::rc::Rc::clone(&logs);
    let mut log = move |s: &str| l2.borrow_mut().push(s.to_string());
    warn_point_order(&seen, false, &mut log);
    drop(log);
    let got = logs.borrow();
    assert!(
        got.iter().any(|l| l.contains("落在同一个采样点上")),
        "同一下标必须单独报出来：{got:?}"
    );
}

/// 各点位下标互不相同 ⇒ 不报同一下标（别制造噪声）。
#[test]
fn point_order_clean_track_reports_no_collision() {
    let seen = vec![
        (0usize, 12i64, "A".to_string()),
        (1usize, 22i64, "B".to_string()),
        (2usize, 30i64, "C".to_string()),
    ];
    let logs: std::rc::Rc<std::cell::RefCell<Vec<String>>> = Default::default();
    let l2 = std::rc::Rc::clone(&logs);
    let mut log = move |s: &str| l2.borrow_mut().push(s.to_string());
    warn_point_order(&seen, false, &mut log);
    drop(log);
    let got = logs.borrow();
    assert!(
        !got.iter().any(|l| l.contains("落在同一个采样点上")),
        "下标互不相同，不该报同一下标：{got:?}"
    );
    assert!(
        got.iter().any(|l| l.contains("顺序正确")),
        "同序应报顺序正确：{got:?}"
    );
}

#[test]
fn spatial_order_diagnostic_is_not_called_an_error() {
    let seen = vec![
        (0usize, 10i64, "A".to_string()),
        (1usize, 30i64, "B".to_string()),
        (2usize, 20i64, "C".to_string()),
    ];
    let logs: std::rc::Rc<std::cell::RefCell<Vec<String>>> = Default::default();
    let sink = std::rc::Rc::clone(&logs);
    let mut log = move |s: &str| sink.borrow_mut().push(s.to_string());
    warn_point_order(&seen, true, &mut log);
    drop(log);
    let got = logs.borrow();
    assert!(got.iter().any(|line| line.contains("显式选择")));
    assert!(!got.iter().any(|line| line.contains("顺序错误")));
}

/// 逆序提示必须带**证据等级**：上游 issue #37 的意见——别用断言语气写
/// 推断（自检全绿 ≠ 服务端会判过；没配这条规则的学校也不适用）。
#[test]
fn point_order_error_message_marks_evidence_level() {
    let seen = vec![
        (0usize, 30i64, "A".to_string()),
        (1usize, 12i64, "B".to_string()),
    ];
    let logs: std::rc::Rc<std::cell::RefCell<Vec<String>>> = Default::default();
    let l2 = std::rc::Rc::clone(&logs);
    let mut log = move |s: &str| l2.borrow_mut().push(s.to_string());
    warn_point_order(&seen, false, &mut log);
    drop(log);
    let got = logs.borrow();
    assert!(
        got.iter()
            .any(|l| l.contains("顺序") && l.contains("本地推断")),
        "逆序提示必须标出证据等级：{got:?}"
    );
}

/// 日志里的点位编号是 1-based：地图徽标、前端 `index` 字段、`#N` 同一套，
/// 对着日志在地图上找点才对得上（#193）。
#[test]
fn point_order_numbers_points_from_one() {
    let seen = vec![
        (0usize, 30i64, "A".to_string()),
        (1usize, 12i64, "B".to_string()),
    ];
    let logs: std::rc::Rc<std::cell::RefCell<Vec<String>>> = Default::default();
    let l2 = std::rc::Rc::clone(&logs);
    let mut log = move |s: &str| l2.borrow_mut().push(s.to_string());
    warn_point_order(&seen, false, &mut log);
    drop(log);
    let got = logs.borrow();
    assert!(
        got.iter().any(|l| l.contains("#2 B 先于 #1 A 被经过")),
        "逆序提示应使用 1-based 编号：{got:?}"
    );
}

/// 校园围栏路线端到端门禁：多个 seed / 距离 / 时长（含指定操场回退支路）
/// 下，路线不得出现「点位被钉到几十米外拉直线」「上报点越出围栏」或
/// 「相邻上报点间距超上限」。
///
/// 守的是 `pin_checkpoints_in_order` 的偶现问题：闭环收尾段比第一次经过
/// 更贴近靠前点位时（由 `add_wander` 的 seed 决定），旧实现把 #2 钉到
/// 收尾段，后面的点位全被拽到路线末端、横跨校园。
#[test]
fn campus_route_pipeline_has_no_pins_outside_or_jumps() {
    let fx: serde_json::Value =
        serde_json::from_str(include_str!("../../track/campus_fixture.json")).unwrap();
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
    let cps_xy = nums("checkpoints");
    let pick = crate::api::fence::FencePick {
        selected: crate::api::fence::SelectedFence {
            polygons: vec![fence.clone()],
            run_area_id: 1,
            fence_id: Some(1),
            name: "campus".into(),
            index: 0,
            pass_points: vec![],
        },
        fallback: false,
        distance_m: 0.0,
    };
    let pt = crate::api::points::PointsContext {
        points: vec![],
        coords: cps_xy.clone(),
        gcj_coords: cps_xy.clone(),
    };
    let pol = PolicyInfo {
        pace_range: Some((3.0, 9.5)),
        step_range: Some((60, 250)),
        min_distance: 1000,
        ..Default::default()
    };
    let cases = [
        (1500.0, 560i64),
        (2000.0, 720),
        (2490.0, 900),
        (3000.0, 1080),
        (4000.0, 1500),
    ];
    for k in 0..24u64 {
        let start_ms = 1_700_000_000_000i64 + (k as i64) * 997 + ((k % 7) as i64) * 12345;
        for &(d, dur) in &cases {
            for &stad in &[false, true] {
                let p = RunParams {
                    center_lat: 23.4578,
                    center_lng: 113.4994,
                    distance_m: d,
                    duration_sec: dur,
                    sport_type: 1,
                    run_mode: 1,
                    sample_step_m: 5.0,
                    sample_interval_sec: crate::track::SAMPLE_INTERVAL_SEC,
                    prefer_roads: false,
                    prefer_stadium: stad,
                    ..Default::default()
                };
                assert!(p.validate().is_ok());
                let logs: std::rc::Rc<std::cell::RefCell<Vec<String>>> = Default::default();
                let l2 = std::rc::Rc::clone(&logs);
                let mut log = move |s: &str| l2.borrow_mut().push(s.to_string());
                let st = match plan_stage(&p, &pt, Some(&pick), start_ms, &mut log) {
                    Ok(s) => s,
                    Err(e) => {
                        panic!("seed={start_ms} d={d} dur={dur} stad={stad} 规划失败: {e}")
                    }
                };
                let ss = sample_stage(
                    &p,
                    &pol,
                    &st.track,
                    &st.cps,
                    &st.blockers_used,
                    start_ms,
                    &mut log,
                )
                .unwrap_or_else(|e| {
                    panic!("seed={start_ms} d={d} dur={dur} stad={stad} 采样失败: {e}")
                });
                let borrowed = logs.borrow();
                let pin_warn: Vec<&String> = borrowed
                    .iter()
                    .filter(|l| l.contains("钉不进路线"))
                    .collect();
                assert!(
                    pin_warn.is_empty(),
                    "seed={start_ms} d={d} dur={dur} stad={stad} mode={} 有点位被钉到远处: {:?}",
                    st.track_mode,
                    pin_warn
                );
                drop(borrowed);
                let pts = &ss.track_points;
                let outside = pts
                    .iter()
                    .filter(|q| !crate::track::fence_route::contains(&fence, q.lat, q.lon))
                    .count();
                assert_eq!(
                    outside, 0,
                    "seed={start_ms} d={d} dur={dur} stad={stad} mode={} 有 {outside} 点越出围栏",
                    st.track_mode
                );
                let max_gap = pts
                    .windows(2)
                    .map(|w| {
                        crate::track::geo::distance((w[0].lat, w[0].lon), (w[1].lat, w[1].lon))
                    })
                    .fold(0.0f64, f64::max);
                assert!(
                    max_gap <= 34.0,
                    "seed={start_ms} d={d} dur={dur} stad={stad} mode={} 相邻点最大间距 {max_gap:.1}m",
                    st.track_mode
                );
                // 点位按数组序精确命中（首次经过次序不能乱）。
                let mut from = 0usize;
                for (i, &m) in cps_xy.iter().enumerate() {
                    let hit = pts
                        .iter()
                        .enumerate()
                        .skip(from)
                        // GPS 抖动后未钉住的命中点最多偏 ~1m（抖动上限 3m），
                        // 这里按服务端的 10m 命中半径里更严的 5m 判。
                        .find(|(_, q)| crate::track::geo::distance((q.lat, q.lon), m) <= 5.0)
                        .map(|(j, _)| j);
                    let Some(bi) = hit else {
                        panic!(
                            "seed={start_ms} d={d} dur={dur} stad={stad} mode={} P{} 没有按序命中",
                            st.track_mode,
                            i + 1
                        );
                    };
                    from = bi + 1;
                }
            }
        }
    }
}

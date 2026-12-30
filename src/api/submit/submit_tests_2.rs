/// 计分跑（带必到点）必须恢复 `type=2` 打卡标记。
///
/// v0.1.5 把它撤掉时，依据是一份没有 `type=2` 的真机样本——但那份是
/// 没有必到点的跑法；带必到点的记录撤掉标记后整条被判成自由跑、不计
/// 成绩（issue #8，见 `PointTypeScheme`）。这条钉住：带必到点 → 老口径。
#[test]
fn graded_run_keeps_checkpoint_marks() {
    let n = 240usize;
    let lat0 = 31.2304;
    // 一条南北向直线，每点约 6.7m
    let pts: Vec<TrackPoint> = (0..n)
        .map(|i| {
            tp(
                lat0 + i as f64 * 6.0e-5,
                101.4737,
                1_790_000_000_000 + i as i64 * 5000,
            )
        })
        .collect();
    // 5 个必到点直接落在第 40/80/120/160/200 个采样点上
    let marks = [40usize, 80, 120, 160, 200];
    let fixed: Vec<FixedPoint> = marks
        .iter()
        .enumerate()
        .map(|(k, &i)| FixedPoint {
            lat: pts[i].lat,
            lon: pts[i].lon,
            point_name: format!("P{i}"),
            glat: 0.0,
            glon: 0.0,
            is_fixed: if k == 4 { 1 } else { 0 },
        })
        .collect();
    let p0 = params_point_shape_tests();
    let sim = test_sim(&p0, &pts);
    let sub = build(&p0, &pts, &fixed, &sim).unwrap();

    // type=2 恰好 5 个：一点一个，不多不少
    let n2 = sub
        .points
        .iter()
        .filter(|q| q["type"].as_i64() == Some(2))
        .count();
    assert_eq!(
        n2, 5,
        "计分跑 5 个必到点全命中，type=2 必须正好 5 个，实际 {n2} 个"
    );
    // 老口径的其余特征也在：起点 7、第二个点 5、终点 6、起步灰段 -1
    assert_eq!(sub.points[0]["type"], 7, "计分跑起点 type=7");
    assert_eq!(sub.points[1]["type"], 5, "计分跑第二个点 type=5");
    let last = sub.points.len() - 1;
    assert_eq!(sub.points[last]["type"], 6, "终点 type=6");
    assert!(
        sub.points.iter().any(|q| q["type"].as_i64() == Some(-1)),
        "起步灰段必须有 -1"
    );
}

/// 打卡点落在起点上时，`type=2` 不能被起点抢走。
///
/// `type` 是 if-else 顺序赋值的：起点 7、终点 6、第二个点 5、起步灰点 -1
/// 都排在 `type=2` 前面。实测轨迹从第一个打卡点附近起步时，5 个必到点
/// 只标出 4 个 `type=2`，App 详情页于是少画一个点位。命中下标必须绕开
/// 这些保留下标。
#[test]
fn checkpoint_on_start_point_still_gets_type_2() {
    let n = 200usize;
    let lat0 = 31.2304;
    let pts: Vec<TrackPoint> = (0..n)
        .map(|i| {
            tp(
                lat0 + i as f64 * 6.0e-5,
                101.4737,
                1_790_000_000_000 + i as i64 * 5000,
            )
        })
        .collect();
    // 第一个必到点**正好落在起点**（idx=0），其余散布在后面
    let marks = [0usize, 50, 90, 130, 170];
    let fixed: Vec<FixedPoint> = marks
        .iter()
        .enumerate()
        .map(|(k, &i)| FixedPoint {
            lat: pts[i].lat,
            lon: pts[i].lon,
            point_name: format!("P{i}"),
            glat: 0.0,
            glon: 0.0,
            is_fixed: if k == 2 { 1 } else { 0 },
        })
        .collect();
    let p0 = params_point_shape_tests();
    let sim = test_sim(&p0, &pts);
    let sub = build(&p0, &pts, &fixed, &sim).unwrap();
    let n2 = sub
        .points
        .iter()
        .filter(|q| q["type"].as_i64() == Some(2))
        .count();
    assert_eq!(
        n2, 5,
        "起点上的打卡点也得标 type=2（绕开 idx=0），实际只有 {n2} 个"
    );
    // 起点仍然是 7
    assert_eq!(sub.points[0]["type"], 7, "起点 type 必须还是 7");
}

/// 键序锁：形状变了要红，改数值不要红。
///
/// 全量报文快照太重（时间戳、随机种子、设备 ID 都得先固定），只锁两条
/// 序列化顺序：内层每个点的键序、外层 envelope 的键序。App 少画一个点
/// 这类回归，历史上有两次就是键序/结构被动过（`lon` 开头 vs 字母序）。
#[test]
fn five_point_key_order_is_fixed() {
    let pts: Vec<TrackPoint> = (0..300)
        .map(|i| {
            tp(
                31.2304 + f64::from(i) * 6.0e-5,
                101.4737,
                1_790_000_000_000 + i64::from(i) * 5000,
            )
        })
        .collect();
    let marks = [30usize, 90, 150, 220, 290];
    let fixed: Vec<FixedPoint> = marks
        .iter()
        .enumerate()
        .map(|(k, &i)| FixedPoint {
            lat: pts[i].lat,
            lon: pts[i].lon,
            point_name: format!("P{i}"),
            glat: 0.0,
            glon: 0.0,
            is_fixed: if k == 0 { 1 } else { 0 },
        })
        .collect();
    let p0 = params_point_shape_tests();
    let sim = test_sim(&p0, &pts);
    let sub = build(&p0, &pts, &fixed, &sim).unwrap();

    let env: Value =
        serde_json::from_str(sub.save_record["fivePointJson"].as_str().unwrap()).unwrap();
    let env_keys: Vec<&String> = env.as_object().unwrap().keys().collect();
    assert_eq!(
        env_keys,
        vec![
            "fivePointJson",
            "freedomShowFence",
            "geoFencesJson",
            "runAreaId",
            "useZip"
        ],
        "fivePointJson 外层键序变了"
    );

    let inner: Vec<Value> =
        serde_json::from_str(env["fivePointJson"].as_str().unwrap()).unwrap();
    assert_eq!(inner.len(), 5, "五个点都要在");
    let keys: Vec<&String> = inner[0].as_object().unwrap().keys().collect();
    assert_eq!(
        keys,
        vec![
            "lon",
            "lat",
            "isFixed",
            "pointName",
            "glon",
            "glat",
            "position",
            "flag",
            "id",
            "isPass",
            "state"
        ],
        "内层点位键序变了（App 按位置解析时少画点）"
    );
}

// ---- merged from former `mod single_source_tests` ----

fn params_single_source_tests() -> SubmitParams {
    SubmitParams {
        uid: "1".into(),
        unid: "1".into(),
        uuid: "00000000-0000-4000-8000-000000000000".into(),
        sport_type: 1,
        total_distance_m: 2000,
        total_time_sec: 720,
        total_steps: 1800,
        start_time_ms: 1_790_000_000_000,
        stop_time_ms: 1_790_000_720_000,
        sel_distance_m: 2000,
        sel_run_time_sec: 720,
        policy: "0".into(),
        run_area_id: 0,
        geo_fences_json: "[]".into(),
        total_ascent: 0,
        alt_range: None,
    }
}

fn track() -> Vec<TrackPoint> {
    let n = 400;
    (0..n)
        .map(|i| TrackPoint {
            lat: 31.2304 + f64::from(i) * 5.0 / 111_320.0,
            lon: 101.4737,
            time_ms: 1_790_000_000_000 + i64::from(i) * 1800,
        })
        .collect()
}

/// 报文里的分桶必须和 simulate() 产出的**逐项相等**。
///
/// 这是全项目最关键的一条不变量。之前 build() 里拿 make_jitter(amp=1.0)
/// 重新生成了一套桶写进报文，而自检校验的是 sim.step_buckets、OBS 明细
/// 传的也是 sim.step_buckets——自检守 A、提交发 B、明细传 A，
/// 所有反检测设计都作用在了发不出去的那份数据上。
#[test]
fn payload_buckets_equal_sim_buckets() {
    let p = params_single_source_tests();
    let t = track();
    let sim = test_sim(&p, &t);

    let sub = build(&p, &t, &[], &sim).expect("build");
    let body = &sub.save_record;

    // 报文里是数组（不是字符串化的 JSON）
    let sent_steps = body["stepsPerTenSec"]
        .as_array()
        .expect("stepsPerTenSec 必须是数组");
    assert_eq!(
        sent_steps.len(),
        sim.step_buckets.len(),
        "桶数不一致：报文 {} vs sim {}",
        sent_steps.len(),
        sim.step_buckets.len()
    );
    for (i, (sent, want)) in sent_steps.iter().zip(sim.step_buckets.iter()).enumerate() {
        let v = sent
            .get("stepsNum")
            .or_else(|| sent.get("steps"))
            .and_then(|x| x.as_i64());
        if let Some(v) = v {
            assert_eq!(
                v,
                i64::from(want.steps_num),
                "第 {i} 桶步数不一致：报文 {v} vs sim {}",
                want.steps_num
            );
        }
    }

    // 速度桶同理
    let sent_speed = body["speedPerTenSec"]
        .as_array()
        .expect("speedPerTenSec 必须是数组");
    assert_eq!(sent_speed.len(), sim.speed_buckets.len());
}

/// 报文里不许出现 0 步的桶——10 秒 0 步等于静止，服务端判断点。
#[test]
fn payload_has_no_empty_step_bucket() {
    let p = params_single_source_tests();
    let t = track();
    let sim = test_sim(&p, &t);
    let sub = build(&p, &t, &[], &sim).expect("build");
    let sent = sub.save_record["stepsPerTenSec"].as_array().unwrap();
    for (i, b) in sent.iter().enumerate() {
        let v = b
            .get("stepsNum")
            .or_else(|| b.get("steps"))
            .and_then(|x| x.as_i64())
            .unwrap_or(-1);
        assert!(v > 0, "第 {i} 桶步数是 {v}，会出现静止断点");
    }
}

// ---- merged from former `mod verify_roundtrip_tests` ----

fn params_verify_roundtrip_tests() -> SubmitParams {
    SubmitParams {
        uid: "1".into(),
        unid: "1".into(),
        uuid: "00000000-0000-4000-8000-000000000000".into(),
        sport_type: 1,
        total_distance_m: 2000,
        total_time_sec: 720,
        total_steps: 1800,
        start_time_ms: 1_790_000_000_000,
        stop_time_ms: 1_790_000_720_000,
        sel_distance_m: 2000,
        sel_run_time_sec: 720,
        policy: "0".into(),
        run_area_id: 0,
        geo_fences_json: "[]".into(),
        total_ascent: 0,
        alt_range: None,
    }
}

fn track_verify_roundtrip_tests() -> Vec<TrackPoint> {
    (0..400)
        .map(|i| TrackPoint {
            lat: 31.2304 + f64::from(i) * 5.0 / 111_320.0,
            lon: 101.4737,
            time_ms: 1_790_000_000_000 + i64::from(i) * 1800,
        })
        .collect()
}

/// 报文 → 反解 → 视图，桶必须原样回来。
/// 这条保证 preflight 校验的对象就是发出去的那份。
#[test]
fn verify_view_roundtrips_buckets() {
    let p = params_verify_roundtrip_tests();
    let t = track_verify_roundtrip_tests();
    let sim = test_sim(&p, &t);
    let sub = build(&p, &t, &[], &sim).unwrap();
    let v = verify_view(&sub.save_record, &sub.points).unwrap();

    assert_eq!(v.step_buckets.len(), sim.step_buckets.len());
    for (a, b) in v.step_buckets.iter().zip(sim.step_buckets.iter()) {
        assert_eq!(a.steps_num, b.steps_num, "反解后步数桶变了");
    }
    assert_eq!(v.point_count, t.len());
    assert_eq!(v.total_steps, sim.total_steps);
}

/// 反解出来的坐标必须是 BD-09，并且和原轨迹对得上（±1m）。
#[test]
fn verify_view_roundtrips_coords() {
    let p = params_verify_roundtrip_tests();
    let t = track_verify_roundtrip_tests();
    let sim = test_sim(&p, &t);
    let sub = build(&p, &t, &[], &sim).unwrap();
    let v = verify_view(&sub.save_record, &sub.points).unwrap();
    assert_eq!(v.points.len(), t.len());
    for (got, want) in v.points.iter().zip(t.iter()) {
        let d = crate::track::geo::distance((got.lat, got.lon), (want.lat, want.lon));
        assert!(
            d < 1.0,
            "第 {} 点偏移 {d:.2}m（BD→GCJ→BD 往返误差过大）",
            got.lat
        );
        // 报文 totalTime 的单位是**秒**，毫秒精度在这里必然丢失。
        // 这也意味着采样间隔必须 ≥1 秒，否则反解后会出现时间戳重复的
        // 0 时长段（RunParams::validate 里有对应的下限检查）。
        assert!(
            (got.time_ms - want.time_ms).abs() < 1000,
            "时间戳反解误差超过 1 秒：got {} want {}",
            got.time_ms,
            want.time_ms
        );
    }
}

/// 时间轴端点必须精确等于报文的 startTime/stopTime。
#[test]
fn verify_view_time_matches_payload() {
    let p = params_verify_roundtrip_tests();
    let t = track_verify_roundtrip_tests();
    let sim = test_sim(&p, &t);
    let sub = build(&p, &t, &[], &sim).unwrap();
    let v = verify_view(&sub.save_record, &sub.points).unwrap();
    assert_eq!(v.start_time_ms, p.start_time_ms);
    assert!(v.stop_time_ms > v.start_time_ms);
}

// ---- merged from former `mod step_distance_tests` ----

/// `stepDistance` 必须与真机同形：**整场一个常量**、起步窗口 0。
///
/// 这条断言原来叫 `step_distance_is_local_stride`，断的是「局部步幅
/// 1.0~1.5m」——把「真机是局部量」这个**猜测**写成了法律，结果代码发的
/// 是逐点 0~3.9 跳变的锯齿，真机却是全点同值（AUDIT-round A6）。
///
/// 真机证据（`evidence/obs_real_20261002.json` 114 点）：`stepDistance`
/// 的唯一值集合 `{0.0, 3.7468809127807674}`，即起步窗口 0、其余全点同值。
/// 那个常量的语义没有证据（与 670 步 / 1683.83m / 449.4 都不构成简单
/// 关系），所以只能锁**形态 + 量级**，不锁语义。
#[test]
fn step_distance_is_run_constant() {
    let p = SubmitParams {
        uid: "1".into(),
        unid: "1".into(),
        uuid: "00000000-0000-4000-8000-000000000000".into(),
        sport_type: 1,
        total_distance_m: 2000,
        total_time_sec: 720,
        total_steps: 1800,
        start_time_ms: 1_790_000_000_000,
        stop_time_ms: 1_790_000_720_000,
        sel_distance_m: 2000,
        sel_run_time_sec: 720,
        policy: "0".into(),
        run_area_id: 0,
        geo_fences_json: "[]".into(),
        total_ascent: 0,
        alt_range: None,
    };
    let t: Vec<TrackPoint> = (0..400)
        .map(|i| TrackPoint {
            lat: 31.2304 + f64::from(i) * 5.0 / 111_320.0,
            lon: 101.4737,
            time_ms: 1_790_000_000_000 + i64::from(i) * 1800,
        })
        .collect();
    let sim = test_sim(&p, &t);
    let sub = build(&p, &t, &[], &sim).unwrap();
    let arr: Vec<serde_json::Value> = sub.points.clone();

    let vals: Vec<f64> = arr
        .iter()
        .filter_map(|q| q.get("stepDistance").and_then(|v| v.as_f64()))
        .collect();
    assert_eq!(vals.len(), arr.len(), "stepDistance 有缺失");

    // ① 唯一值集合只有两个：{0.0, 常量} —— 与真机同形
    let mut uniq: Vec<f64> = vals.iter().copied().filter(|&v| v != 0.0).collect();
    uniq.sort_by(|a, b| a.partial_cmp(b).unwrap());
    uniq.dedup();
    assert_eq!(
        uniq.len(),
        1,
        "非 0 的 stepDistance 应该只有一个值（真机全点同值），实际 {} 种",
        uniq.len()
    );
    let konst = uniq[0];

    // ② 0 只出现在**开头**（起步窗口），出去以后不再回到 0
    let su = vals.iter().take_while(|&&v| v == 0.0).count();
    assert!(su >= 2, "起步窗口至少 2 个点，实际 {su}");
    assert!(
        vals[su..].iter().all(|&v| v > 0.0),
        "出起步窗口后 stepDistance 不应再回 0（真机只有开头一段是 0）"
    );

    // ③ 量级：真机 3.7468809127807674；语义未定，只要求和真机同带 ±5%
    let real = 3.746_880_912_780_767_4_f64;
    assert!(
        (konst / real - 1.0).abs() <= 0.05,
        "stepping 常量 {konst:.4} 与真机 {real:.4} 相差超过 5%（形态照抄，量级也要同带）"
    );
    // 整场同值：真机 114 点里这个字段的跨度是 0
    let span = vals[su..].iter().cloned().fold(f64::MIN, f64::max)
        - vals[su..].iter().cloned().fold(f64::MAX, f64::min);
    assert_eq!(
        span, 0.0,
        "stepDistance 在窗口外必须是常量，实际跨度 {span}"
    );
}

// ---- 官方折算：卡路里 / 功率 ----

#[test]
fn met_follows_official_segments() {
    // 官方是三段拟合而非连续函数：阈值 10 和 12 处各有一个约 1 MET 的
    // 台阶（33/10+4.1=7.4 对 102/10−3.7=6.5）。这里固定住三段各自的
    // 取值与段内单调性，防止有人「顺手改成连续函数」。
    assert!((met_for_pace(6.0) - 9.6).abs() < 0.01, "p<10 段公式变了");
    assert!(
        (met_for_pace(10.0) - 6.5).abs() < 0.01,
        "10≤p<12 段公式变了"
    );
    assert!((met_for_pace(12.0) - 3.8).abs() < 0.01, "p≥12 段公式变了");
    // 段内单调：配速越快（p 越小）MET 越高
    assert!(met_for_pace(5.0) > met_for_pace(9.0));
    assert!(met_for_pace(10.5) > met_for_pace(11.5));
    assert!(met_for_pace(12.0) > met_for_pace(20.0));
    // 非法输入不产生 NaN/负值
    assert_eq!(met_for_pace(0.0), 0.0);
    assert_eq!(met_for_pace(-1.0), 0.0);
    assert_eq!(met_for_pace(f64::NAN), 0.0);
}

#[test]
fn calorie_uses_met_not_fixed_per_km() {
    // 同一个 3km：快跑 18min vs 慢跑 36min。固定 62 kcal/km 会给出同一个
    // 186 kcal；MET 折算下两者必须不同，且慢跑单位时间消耗更低。
    let fast = calorie_for(3000.0, 18 * 60, DEFAULT_WEIGHT_KG);
    let slow = calorie_for(3000.0, 36 * 60, DEFAULT_WEIGHT_KG);
    assert!(fast > 0 && slow > 0);
    assert_ne!(fast, slow, "快慢跑卡路里相同，说明还在用固定 kcal/km");
    let fast_per_h = fast as f64 / 0.3;
    let slow_per_h = slow as f64 / 0.6;
    assert!(fast_per_h > slow_per_h, "快跑单位时间消耗应更高");
    // 量级检查：68kg 跑 3km 大约 150~260 kcal
    assert!((140..=280).contains(&fast), "3km 卡路里 {fast} 量级异常");
}

#[test]
fn avg_power_is_nonzero_and_scales_with_speed() {
    let slow = avg_power_for(3000.0, 1200, DEFAULT_WEIGHT_KG);
    let fast = avg_power_for(3000.0, 600, DEFAULT_WEIGHT_KG);
    assert!(slow > 0, "慢跑功率不应为 0");
    assert!(fast > slow, "速度翻倍功率应更高");
    // 1.1 * 68 * 2.5 m/s = 187 W
    assert_eq!(
        avg_power_for(2500.0, 1000, DEFAULT_WEIGHT_KG),
        187,
        "1.1*68*2.5=187W，且必须整数：服务端整型会截断，发小数就是 10501"
    );
}

// ---- 圈与爬升 ----
/// 海拔按**时间**回放真机曲线（第五代）：同一时间轴、不同里程的两次跑，
/// 海拔序列逐点相同——地形来自模板本身，不再随点距变化。
///
/// 旧口径「噪声随点距缩放」（`altitude_noise_scales_with_point_spacing`）
/// 是第四代「值噪声 + 周期正弦」合成的补丁：那时海拔的每公里起伏含量
/// 随点距翻倍，才需要 `alt_scale` 折算。回放模式下形态由 2026-12-14 真机
/// 原曲线决定（600 点未平滑），16m 量程、2.4 秒间隔、模板前 720 秒：
/// 相邻点 |ΔbdA| 均值 ≈0.3m、最大 ≈1.7m，与真机同间隔取样同量级。
#[test]
fn altitude_replays_real_curve_by_time_not_distance() {
    let alt_of = |n: usize, total_m: f64| -> Vec<f64> {
        let t = rich_points(n, total_m, 720);
        build_points(&t, &[], 1_790_000_000_000, None)
            .unwrap()
            .iter()
            .map(|q| q["bdA"].as_f64().unwrap())
            .collect()
    };
    // 300 点铺 4500m（15m 点距）与铺 2000m（6.7m 点距），时间轴相同
    let sparse = alt_of(300, 4500.0);
    let dense = alt_of(300, 2000.0);
    let max_diff = sparse
        .iter()
        .zip(&dense)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0, f64::max);
    assert!(
        max_diff < 0.5,
        "海拔主体按时间回放、与里程/点距无关（只差逐点白噪 ±0.2m）：最大差 {max_diff:.2}m"
    );
    let dalt: Vec<f64> = sparse.windows(2).map(|w| (w[1] - w[0]).abs()).collect();
    let mean = dalt.iter().sum::<f64>() / dalt.len() as f64;
    assert!(
        (0.20..=0.40).contains(&mean),
        "相邻点 |ΔbdA| 均值 {mean:.2}，偏离真机模板同间隔取样量级（≈0.3m）"
    );
    let max_step = dalt.iter().copied().fold(0.0, f64::max);
    assert!(
        max_step < 3.0,
        "相邻点最大跳变 {max_step:.2}m，真机模板前 720 秒同间隔约 1.7m"
    );
}

fn rich_points(n: usize, total_m: f64, total_s: i64) -> Vec<TrackPoint> {
    let lat0 = 31.2304;
    (0..n)
        .map(|i| TrackPoint {
            lat: lat0 + (i as f64) * (total_m / (n - 1) as f64) / 111_320.0,
            lon: 101.4737,
            time_ms: 1_790_000_000_000 + (i as i64) * (total_s * 1000 / (n - 1) as i64),
        })
        .collect()
}

#[test]
fn laps_split_every_1000m() {
    let p = SubmitParams {
        uid: "1".into(),
        unid: "1".into(),
        uuid: "00000000-0000-4000-8000-000000000002".into(),
        sport_type: 1,
        total_distance_m: 2400,
        total_time_sec: 840,
        total_steps: 2400,
        start_time_ms: 1_790_000_000_000,
        stop_time_ms: 1_790_000_840_000,
        sel_distance_m: 2000,
        sel_run_time_sec: 700,
        policy: "0".into(),
        run_area_id: 0,
        geo_fences_json: "[]".into(),
        total_ascent: 0,
        alt_range: None,
    };
    let t = rich_points(400, 2400.0, 840);
    let sim = test_sim(&p, &t);
    let sub = build(&p, &t, &[], &sim).unwrap();
    let arr: Vec<serde_json::Value> = sub.points.clone();
    // 真机点位里没有 steps 字段，圈步数由总步数按里程分配
    let laps = build_laps_from_points(
        &arr,
        p.start_time_ms,
        i64::from(p.total_steps),
        crate::config::LapPaceUnit::Seconds,
    );

    assert_eq!(laps.len(), 3, "2400m 应切 3 圈，实际 {}", laps.len());
    let sum_d: f64 = laps.iter().map(|l| l["distance"].as_f64().unwrap()).sum();
    assert!((sum_d - 2400.0).abs() < 0.05, "圈里程和 {sum_d} != 2400");
    assert_eq!(laps[0]["isFullLap"], true);
    assert_eq!(laps[1]["isFullLap"], true);
    assert_eq!(laps[2]["isFullLap"], false, "末圈必须标 isFullLap=false");
    // 圈时长累加必须等于总时长（切圈点按比例 round，允许每圈 1s 误差）
    let sum_t: i64 = laps.iter().map(|l| l["duration"].as_i64().unwrap()).sum();
    assert!(
        (sum_t - 840).abs() <= laps.len() as i64,
        "圈时长和 {sum_t} 偏离总时长 840 超过切圈舍入误差"
    );
    // 圈步数累加必须等于 totalSteps（末圈正好落在终点，没有余数）
    let sum_steps: i64 = laps.iter().map(|l| l["step"].as_i64().unwrap()).sum();
    assert_eq!(sum_steps, i64::from(p.total_steps), "圈步数和应等于总步数");
    assert_eq!(laps[0]["lapIndex"], 1);
    assert_eq!(laps[2]["lapIndex"], 3);
    // 秒口径：一圈 1000m 跑 350s，avgPace 必须是 350（秒/公里），旧客户端
    // 才能格式化成 5'50"。十进制分钟口径见 `lap_pace_is_decimal_minutes...`。
    let lap_pace = laps[0]["avgPace"].as_f64().unwrap();
    assert!(
        (lap_pace - 350.0).abs() < 1.0,
        "avgPace 应为秒/公里（≈350），实际 {lap_pace}"
    );
}

/// 秒口径：`avgPace` 发秒/公里（旧客户端按秒渲染）。上面那条钉住的是整圈
/// 正好 1000m 的情形，这里用一个 436s/km 的非整圈对照。
///
/// 单位不再全局固定——调 App 版本（issue #133），见
/// `lap_pace_is_decimal_minutes_for_7_4_30`。
#[test]
fn lap_pace_is_seconds_per_km_not_minutes() {
    let pts = vec![
        json!({"totalDis": 0.0, "totalTime": 0.0, "bdA": 100.0}),
        json!({"totalDis": 1000.0, "totalTime": 436.0, "bdA": 101.0}),
        json!({"totalDis": 2000.0, "totalTime": 872.0, "bdA": 102.0}),
    ];
    let laps = build_laps_from_points(
        &pts,
        1_790_000_000_000,
        2000,
        crate::config::LapPaceUnit::Seconds,
    );
    assert_eq!(laps.len(), 2);
    for lap in &laps {
        let pace = lap["avgPace"].as_f64().unwrap();
        assert!(
            (pace - 436.0).abs() < 1.0,
            "7'16\"/km 应发 436 秒，实际 {pace}（若是 7.27 则又退回了十进制分钟）"
        );
    }
}

/// 十进制分钟口径：7.4.30 的 App 把这个字段当分钟渲染（issue #133）。
///
/// 实证换算：570s/km 应发 9.5（显示 9'30"）、436s/km 应发 7.27（7'16"）、
/// 46s/0.14km = 328.3s/km 应发 5.47。发成秒就会显示成 `570'00"`。
#[test]
fn lap_pace_is_decimal_minutes_for_7_4_30() {
    let pts = vec![
        json!({"totalDis": 0.0, "totalTime": 0.0, "bdA": 100.0}),
        json!({"totalDis": 1000.0, "totalTime": 570.0, "bdA": 101.0}),
        json!({"totalDis": 2000.0, "totalTime": 1006.0, "bdA": 102.0}),
    ];
    let laps = build_laps_from_points(
        &pts,
        1_790_000_000_000,
        2000,
        crate::config::LapPaceUnit::DecimalMinutes,
    );
    assert_eq!(laps.len(), 2);
    assert!((laps[0]["avgPace"].as_f64().unwrap() - 9.5).abs() < 0.01);
    assert!((laps[1]["avgPace"].as_f64().unwrap() - 7.27).abs() < 0.01);
    // 分钟口径下不能再出现三位数（那是秒被当分钟渲染的形态）
    for lap in &laps {
        assert!(lap["avgPace"].as_f64().unwrap() < 60.0);
    }
}

#[test]
fn total_ascent_follows_bd_a_series() {
    let p = SubmitParams {
        uid: "1".into(),
        unid: "1".into(),
        uuid: "00000000-0000-4000-8000-000000000003".into(),
        sport_type: 1,
        total_distance_m: 2000,
        total_time_sec: 720,
        total_steps: 2000,
        start_time_ms: 1_790_000_000_000,
        stop_time_ms: 1_790_000_720_000,
        sel_distance_m: 2000,
        sel_run_time_sec: 720,
        policy: "0".into(),
        run_area_id: 0,
        geo_fences_json: "[]".into(),
        total_ascent: 0,
        alt_range: None,
    };
    let t = rich_points(300, 2000.0, 720);
    let sim = test_sim(&p, &t);
    let sub = build(&p, &t, &[], &sim).unwrap();
    let arr: Vec<serde_json::Value> = sub.points.clone();

    let expect = total_ascent_from_points(&arr);
    let declared = sub.save_record["totalAscent"].as_i64().unwrap();
    assert_eq!(
        declared,
        i64::from(expect),
        "报文的 totalAscent 与点位反算值不一致"
    );
    // pace 的地点派生海拔自带缓坡，2000m 上必须有非零爬升
    assert!(expect > 0, "2000m 轨迹爬升为 0，海拔序列是平的");
    // 圈爬升是逐点累加（真机每公里 ~55m），总爬升是平滑后累加（真机
    // 17~22m）——这两个口径本来就不一致，App 那边也是分开算的。
    // 只要求前者不小于后者：平滑只会削掉噪声，不该凭空造出爬升。
    let laps = build_laps_from_points(
        &arr,
        p.start_time_ms,
        i64::from(p.total_steps),
        crate::config::LapPaceUnit::Seconds,
    );
    let lap_sum: f64 = laps
        .iter()
        .map(|l| l["elevationGain"].as_f64().unwrap())
        .sum();
    assert!(
        f64::from(expect) <= lap_sum,
        "平滑后的总爬升 {expect} 不应超过逐点累加的圈爬升和 {lap_sum}"
    );
    // 上报值也必须出现在签名参与字段里（否则服务端算签名会不一致）
    assert!(
        sub.canonical.contains(&format!("totalAscent={expect}")),
        "签名串里的 totalAscent 不是点位反算值: {}",
        sub.canonical
    );
    assert!(sub.canonical.contains("avgPower="), "签名串缺 avgPower");
}

// ---- merged from former `mod audit_tests` ----

fn params_audit_tests() -> SubmitParams {
    SubmitParams {
        uid: "1".into(),
        unid: "2".into(),
        uuid: "00000000-0000-4000-8000-000000000009".into(),
        sport_type: 1,
        total_distance_m: 2000,
        total_time_sec: 720,
        total_steps: 2000,
        start_time_ms: 1_790_000_000_000,
        stop_time_ms: 1_790_000_720_000,
        sel_distance_m: 2000,
        sel_run_time_sec: 720,
        policy: "0".into(),
        run_area_id: 0,
        geo_fences_json: "[]".into(),
        total_ascent: 0,
        alt_range: None,
    }
}

fn sim(p: &SubmitParams, pts: &[TrackPoint]) -> crate::track::SimResult {
    crate::track::SimResult {
        speeds: vec![2.8; pts.len()],
        cadences: vec![160.0; pts.len()],
        strides: vec![1.05; pts.len()],
        total_steps: p.total_steps,
        avg_cadence: 160.0,
        speed_buckets: Vec::new(),
        step_buckets: Vec::new(),
        actual_length_m: p.total_distance_m as f64,
    }
}

fn track_audit_tests() -> Vec<TrackPoint> {
    let n = 300;
    (0..n)
        .map(|i| TrackPoint {
            lat: 31.2304 + f64::from(i) * 2000.0 / f64::from(n - 1) / 111_320.0,
            lon: 101.4737,
            time_ms: 1_790_000_000_000 + i64::from(i) * 720_000 / i64::from(n - 1),
        })
        .collect()
}

/// 提交体三个字节级字段的形态，别改回去。
///
/// `segmentJson` 与 `prizeName` 的依据是 JustLikeCheese fork `3616b217` /
/// `b974617e`（7.4.20 真 dex 脱壳，被动 /proc/mem carve）：空串不是 `"[]"`，
/// `prizeName` 走 Gson serializeNulls 所以有键无值。
///
/// `more` 是 `true`，但**两份证据冲突**：Inverx FridaDump（8 dex 明文主体，
/// 见 `docs/notes/FRIDADUMP-7420-CHECK.md`）在正常运行路径上找不到写入点，
/// 字段保持 boolean 默认 `false`；该包的盲区是 2,354 个 `com/zjwh` 方法被抽成
/// native。这里保留 `true`，等一次真机报文定案——改之前先看那份笔记。
#[test]
fn submit_body_matches_unpacked_7420_shape() {
    let p = params_audit_tests();
    let t = track_audit_tests();
    let sim = sim(&p, &t);
    let sub = build(&p, &t, &[], &sim).unwrap();
    let sr = &sub.save_record;
    assert_eq!(
        sr.get("segmentJson").and_then(|v| v.as_str()),
        Some(""),
        "真机 segmentJson 是空串"
    );
    assert_eq!(
        sr.get("more").and_then(|v| v.as_bool()),
        Some(true),
        "真机 more 是 true"
    );
    assert!(
        sr.get("prizeName").map(|v| v.is_null()).unwrap_or(false),
        "prizeName 必须以 null 出现，不能缺字段"
    );
}

#[test]
fn audit_passes_on_freshly_built_body() {
    let p = params_audit_tests();
    let t = track_audit_tests();
    let sim = sim(&p, &t);
    let sub = build(&p, &t, &[], &sim).unwrap();
    let probs = audit_derived(&sub.save_record, &sub.points);
    assert!(probs.is_empty(), "新建报文不该有派生字段问题: {probs:?}");
}

#[test]
fn audit_catches_constant_fallbacks() {
    let p = params_audit_tests();
    let t = track_audit_tests();
    let sim = sim(&p, &t);
    let sub = build(&p, &t, &[], &sim).unwrap();
    let mut body = sub.save_record.clone();
    // 退回三种常量填法
    body["totalAscent"] = json!(0);
    body["calorie"] = json!(124); // 2km × 62
    body["avgPower"] = json!(0);
    let probs = audit_derived(&body, &sub.points);
    assert!(probs.iter().any(|s| s.contains("totalAscent")), "{probs:?}");
    assert!(probs.iter().any(|s| s.contains("calorie")), "{probs:?}");
    assert!(probs.iter().any(|s| s.contains("avgPower")), "{probs:?}");
}

#[test]
fn audit_catches_wrong_speed_unit() {
    let p = params_audit_tests();
    let t = track_audit_tests();
    let sim = sim(&p, &t);
    let sub = build(&p, &t, &[], &sim).unwrap();
    let mut body = sub.save_record.clone();
    // 把 m/s 当 speed 发（常见错误：速度 ×1000 而不是配速 ×1000）
    body["speed"] = json!((2000.0 / 720.0 * 1000.0) as i64);
    let probs = audit_derived(&body, &sub.points);
    assert!(probs.iter().any(|s| s.contains("speed")), "{probs:?}");
}

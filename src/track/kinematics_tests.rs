/// 慢速跑的瞬时速度不许顶到规则上限：生理上限是巡航的 2.2 倍。
/// 12:00/km（1.39 m/s）的跑者不会有 6 m/s 的采样点——那在 App 配速图
/// 上是 2'47" 的尖刺（issue #7 报的 4'14" 就是这个机制）。
#[test]
fn slow_run_speeds_capped_at_physiological_ceil() {
    let n = 120;
    let pts: Vec<(f64, f64)> = (0..n).map(|i| (i as f64 * 7.0, 0.0)).collect();
    let dts: Vec<f64> = vec![4.91; n - 1];
    let v0 = 800.0 / 589.0; // ≈1.36 m/s 巡航
    let p = KinParams::default();
    let speeds = pace_profile(&pts, v0, &dts, 800.0, 42, &p, 0.24, 6.0, 1.0);
    let max = speeds.iter().cloned().fold(-f64::INFINITY, f64::max);
    assert!(
        max <= v0 * 2.2 + 0.01,
        "慢速跑最高瞬时 {max:.2} 超过生理上限 {:.2}",
        v0 * 2.2
    );
}

/// 慢速跑的 OU 波动按巡航缩放：相对离散度与标定记录一致（约 31%）
/// 而不是绝对 σ 0.353 硬套（那在 1.4 m/s 上等于 86% 的相对抖动）。
#[test]
fn slow_run_noise_scales_with_cruise() {
    let n = 240;
    let pts: Vec<(f64, f64)> = (0..n).map(|i| (i as f64 * 7.0, 0.0)).collect();
    let dts: Vec<f64> = vec![4.91; n - 1];
    let v0 = 800.0 / 1178.0; // ≈0.68 m/s
    let p = KinParams::default();
    let speeds = pace_profile(&pts, v0, &dts, 800.0, 42, &p, 0.2, 6.0, 1.0);
    let m = speeds.iter().sum::<f64>() / speeds.len() as f64;
    let sd = (speeds.iter().map(|x| (x - m) * (x - m)).sum::<f64>() / speeds.len() as f64).sqrt();
    assert!(
        sd / m < 0.55,
        "慢速跑速度相对离散度 {}/{} = {:.0}%，比标定记录（31%）宽出一倍",
        sd,
        m,
        sd / m * 100.0
    );
}

use super::*;

/// 一个带直角弯的折线，用于验证弯道降速。
fn l_shaped(n: usize) -> Vec<(f64, f64)> {
    let mut pts = Vec::with_capacity(n);
    let half = n / 2;
    for i in 0..n {
        let d = i as f64 * 5.0; // 每点 5 米
        if i < half {
            pts.push((30.5, 104.0 + d / m_per_deg_lng(30.5)));
        } else {
            let turn = (half as f64) * 5.0;
            pts.push((
                30.5 + (d - turn) / M_PER_DEG_LAT,
                104.0 + turn / m_per_deg_lng(30.5),
            ));
        }
    }
    pts
}

#[test]
fn curvature_zero_on_straight() {
    let pts: Vec<(f64, f64)> = (0..20)
        .map(|i| (30.5, 104.0 + f64::from(i) * 1e-5))
        .collect();
    let (_, k) = arc_and_curvature(&pts);
    for (i, v) in k.iter().enumerate() {
        assert!(v.abs() < 1e-4, "直线第 {i} 点曲率 {v} 应接近 0");
    }
}

#[test]
fn curvature_high_at_corner() {
    let pts = l_shaped(40);
    let (_, k) = arc_and_curvature(&pts);
    let max_k = k.iter().cloned().fold(0.0f64, f64::max);
    assert!(max_k > 1e-3, "直角弯应有明显曲率，实测 max={max_k}");
}

#[test]
fn speed_limits_on_corner() {
    let pts = l_shaped(40);
    let (s, k) = arc_and_curvature(&pts);
    let p = KinParams::default();
    // 弯道处的限速应低于直道
    let corner_i = k
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.partial_cmp(b.1).unwrap())
        .unwrap()
        .0;
    let v_corner = turn_speed_limit(p.a_c_max, k[corner_i].abs());
    assert!(
        v_corner.is_finite() && v_corner < 20.0,
        "弯道限速 {v_corner}"
    );
    // 弯道前 40m 的点应感受到可刹停约束
    let before = s.get(corner_i.saturating_sub(6)).copied().unwrap_or(0.0);
    let lim = speed_limit_ahead(&s, &k, before, &p);
    assert!(lim.is_finite(), "弯道前应有限速约束");
}

#[test]
fn profile_hits_target_distance() {
    let pts: Vec<(f64, f64)> = (0..200)
        .map(|i| (30.5, 104.0 + f64::from(i) * 5.0 / m_per_deg_lng(30.5)))
        .collect();
    let dts = vec![2.0; 199];
    let target = 1000.0;
    let w = pace_profile(
        &pts,
        2.8,
        &dts,
        target,
        42,
        &KinParams::default(),
        1.0,
        6.0,
        1.0,
    );
    let total: f64 = w.iter().zip(&dts).map(|(v, dt)| v * dt).sum();
    assert!(
        (total - target).abs() < 1.0,
        "总里程 {total} 偏离目标 {target}"
    );
}

#[test]
fn profile_respects_envelope() {
    let pts: Vec<(f64, f64)> = (0..100)
        .map(|i| (30.5, 104.0 + f64::from(i) * 5.0 / m_per_deg_lng(30.5)))
        .collect();
    let dts = vec![2.0; 99];
    let w = pace_profile(
        &pts,
        2.5,
        &dts,
        500.0,
        1,
        &KinParams::default(),
        1.5,
        4.0,
        1.0,
    );
    // 中途停顿点是**有意的例外**：它远远低于 floor（0.06 m/s 那种），
    // 存在的意义就是把 App 配速图的纵轴撑开，别让主体波动被放大成锯齿。
    // 真机同样有这种点，所以这里只要求「绝大多数点」落在包络内。
    let stalled = w.iter().filter(|v| **v < 1.5).count();
    assert!(stalled <= 2, "{stalled} 个点低于 floor，超出停顿点上限");
    for v in &w {
        assert!(*v <= 4.0, "速度 {v} 超出上限");
    }
    for v in w.iter().filter(|v| **v >= 1.5) {
        assert!((1.5..=4.0).contains(v), "速度 {v} 越界");
    }
}

/// 速度序列必须自相关（不是白噪声），否则分桶统计会露馅。
#[test]
fn profile_is_autocorrelated() {
    let pts: Vec<(f64, f64)> = (0..300)
        .map(|i| (30.5, 104.0 + f64::from(i) * 5.0 / m_per_deg_lng(30.5)))
        .collect();
    let dts = vec![1.5; 299];
    let w = pace_profile(
        &pts,
        3.0,
        &dts,
        1200.0,
        7,
        &KinParams::default(),
        1.0,
        6.0,
        1.0,
    );

    // 真·lag-1 自相关：必须显著高于白噪声上界
    let r1 = lag1_autocorr(&w);
    let bound = noise_upper_bound(w.len());
    assert!(
        r1 > bound,
        "速度序列 lag-1 自相关 {r1:.3} 没超过白噪声上界 {bound:.3}，说明不是 OU 过程"
    );
    // 也不该接近 1（那是一条直线，没有波动）
    assert!(r1 < 0.98, "自相关 {r1:.3} 太高，序列几乎是常量");
}

/// 反向验证：白噪声的自相关必须被判为「无相关」。
///
/// 这条测试保证 `lag1_autocorr` 本身有效——如果它把白噪声也判成有相关，
/// 上面那条测试就没有意义了。
#[test]
fn white_noise_is_not_autocorrelated() {
    use rand::rngs::StdRng;
    use rand::{RngExt, SeedableRng};
    let mut rng = StdRng::seed_from_u64(42);
    let noise: Vec<f64> = (0..500).map(|_| rng.random_range(-1.0..1.0)).collect();
    let r1 = lag1_autocorr(&noise);
    let bound = noise_upper_bound(noise.len());
    assert!(
        r1.abs() < bound,
        "白噪声自相关 {r1:.3} 超出上界 {bound:.3}，说明函数把噪声当成了信号"
    );
}

/// 最后一段应该比中段快（终点冲刺）。
#[test]
fn finishes_with_a_kick() {
    let pts: Vec<(f64, f64)> = (0..400)
        .map(|i| (30.5, 104.0 + f64::from(i) * 5.0 / m_per_deg_lng(30.5)))
        .collect();
    let dts = vec![1.8; 399];
    // σ=0：这条测的是冲刺项本身。σ 拉到真机量级（1.10）之后，噪声
    // 会盖住 12% 的冲刺幅度，测的就不再是冲刺了。
    let kin = KinParams {
        sigma: 0.0,
        ..Default::default()
    };
    let w = pace_profile(&pts, 2.8, &dts, 2000.0, 11, &kin, 1.0, 8.0, 1.0);
    let n = w.len();
    let mid_avg: f64 = w[n / 3..n * 2 / 3].iter().sum::<f64>() / (n / 3) as f64;
    let tail_avg: f64 = w[n - 20..].iter().sum::<f64>() / 20.0;
    assert!(
        tail_avg > mid_avg * 1.03,
        "尾段 {tail_avg:.3} 应明显快于中段 {mid_avg:.3}"
    );
}

/// 关掉冲刺时速度应回到平稳状态。
#[test]
fn kick_can_be_disabled() {
    let pts: Vec<(f64, f64)> = (0..200)
        .map(|i| (30.5, 104.0 + f64::from(i) * 5.0 / m_per_deg_lng(30.5)))
        .collect();
    let dts = vec![1.8; 199];
    let p = KinParams {
        kick_m: 0.0,
        sigma: 0.0,
        ..Default::default()
    };
    let w = pace_profile(&pts, 2.8, &dts, 1000.0, 11, &p, 1.0, 8.0, 1.0);
    let n = w.len();
    let mid: f64 = w[n / 3..n * 2 / 3].iter().sum::<f64>() / (n / 3) as f64;
    let tail: f64 = w[n - 20..].iter().sum::<f64>() / 20.0;
    assert!(
        (tail - mid).abs() / mid < 0.06,
        "关闭冲刺后尾段 {tail:.3} 应接近中段 {mid:.3}"
    );
}

#[test]
fn deterministic_for_same_seed() {
    let pts: Vec<(f64, f64)> = (0..80)
        .map(|i| (30.5, 104.0 + f64::from(i) * 5.0 / m_per_deg_lng(30.5)))
        .collect();
    let dts = vec![2.0; 79];
    let a = pace_profile(
        &pts,
        2.8,
        &dts,
        400.0,
        99,
        &KinParams::default(),
        1.0,
        6.0,
        1.0,
    );
    let b = pace_profile(
        &pts,
        2.8,
        &dts,
        400.0,
        99,
        &KinParams::default(),
        1.0,
        6.0,
        1.0,
    );
    assert_eq!(a, b);
}

/// 步行深谷（`walk_gain > 0`，户外跑）：必须出现一段连续低配速采样，
/// 形态是「宽谷」而不是孤立单点；总里程仍精确命中目标。
#[test]
fn walk_valleys_appear_when_enabled() {
    let n = 430; // 36 分钟 / 5 秒节奏
    let pts: Vec<(f64, f64)> = (0..n)
        .map(|i| (30.5, 104.0 + i as f64 * 5.0 / m_per_deg_lng(30.5)))
        .collect();
    let dts = vec![5.0; n - 1];
    let kin = KinParams {
        walk_gain: 1.0,
        ..Default::default()
    };
    let w = pace_profile(&pts, 2.15, &dts, 4650.0, 7, &kin, 1.0, 6.0, 1.0);
    let below_body: Vec<usize> = w
        .iter()
        .enumerate()
        .filter(|(_, v)| **v < 0.9)
        .map(|(i, _)| i)
        .collect();
    // 2~3 段宽谷（谷内带碎步抖动/停步）+ 1~2 段连续站停 + 偷懒磨蹭段
    // （磨蹭 0.55~0.75×巡航 ≈ 1.2~1.6，不在 <0.9 统计内）
    assert!(
        (8..=80).contains(&below_body.len()),
        "低配速点 {} 个，应落在 8~80（宽谷 + 站停段）",
        below_body.len()
    );
    // 宽谷是连续的：至少存在 6 个相邻的低配速点
    let mut max_run = 0;
    let mut run = 0;
    for pair in below_body.windows(2) {
        if pair[1] == pair[0] + 1 {
            run += 1;
        } else {
            run = 0;
        }
        max_run = max_run.max(run);
    }
    assert!(
        max_run + 1 >= 6,
        "最长连续低配速段 {} 点，宽谷形态缺失",
        max_run + 1
    );
    // 总里程仍精确命中
    let total: f64 = w.iter().zip(&dts).map(|(v, dt)| v * dt).sum();
    assert!(
        (total - 4650.0).abs() < 5.0,
        "开深谷后总里程 {total} 偏离 4650"
    );
}

/// `默认（walk_gain` = 0）不出现宽谷，但站停仍存在——长跑下站停是
/// 2~6 点的连续段（看手机/系鞋带），低配速点总数 2~12。
#[test]
fn walk_valleys_disabled_by_default() {
    let n = 430;
    let pts: Vec<(f64, f64)> = (0..n)
        .map(|i| (30.5, 104.0 + i as f64 * 5.0 / m_per_deg_lng(30.5)))
        .collect();
    let dts = vec![5.0; n - 1];
    let w = pace_profile(
        &pts,
        2.15,
        &dts,
        4650.0,
        7,
        &KinParams::default(),
        1.0,
        6.0,
        1.0,
    );
    // walk_gain=0 时没有步行深谷（<0.5 的近停点只剩站停段 2~6 点 × 1~2 段）；
    // 微歇刺（④d）的谷底 0.45~0.65×巡航在此 ≈0.97~1.40，不会掉进 <0.5。
    let slow = w.iter().filter(|v| **v < 0.5).count();
    assert!(
        (2..=12).contains(&slow),
        "默认配置近停点 {slow} 个（应只有 1~2 段站停）"
    );
}

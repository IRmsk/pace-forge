//! 闭合 Hermite 环：按服务端下发的点位次序穿过全部打卡点。
//!
//! ## 为什么需要它
//!
//! 操场（stadium）模式原来只会画**椭圆**：绕一个「直道 + 两端半圆」跑，
//! 绕圈方向决定了「每个打卡点首次被经过」的次序。而服务端判「按顺序通过
//! 所有点位」用的是**它自己下发的点位数组序**（实测 8 条记录 type=9 全过，
//! 见 `docs/notes/TYPE9-NOTES.md`）。
//!
//! 实测某校 5 个点的数组序是 `1→4→5→2→3`，而它们在凸包上的环序是
//! `1→2→3→4→5` —— **数组序不是环序**。椭圆绕圈必然按环序经过 ⇒ 首次经过
//! 序与数组序不同序 ⇒ 顺序闸必拒 ⇒ 整个操场模式退回路线规划，而那条路
//! 是「折线 + 每段一条鼓出弧」，在图上是一团交叠的乱线。
//!
//! 这里给的是另一个解：**一条穿过全部点位、按数组序排列的光滑闭环**。
//!
//! ## 为什么是 Hermite 而不是样条
//!
//! 周期三次样条（最小弯曲能量的插值环）看着更「圆」，但**上报点尺度上**
//! 一样有 150° 的尖刺：样条把节点处的方向突变**集中在节点附近**，
//! 而上报点间距 14m，一处集中突变就正好落在两个上报点之间 ⇒ 报告成折角。
//! 实测（同一组打卡点、上报尺度 14m）：
//!
//! | 构造 | >25° | >60° | 最大转角 |
//! |---|---|---|---|
//! | 生产旧轨迹（折线 + 鼓出弧） | 38 处 | 22 处 | 163° |
//! | 周期三次样条环 | 24~32 处 | 12~22 处 | 157~178° |
//! | **本模块的 Hermite 环** | **6 处** | **0 处** | **56°** |
//!
//! ## 关键几何事实：掉头不能用有限半径倒圆
//!
//! 相邻两点的「进出方向夹角」φ 接近 180°（掉头）时，倒圆的最近距离是
//! `R/sin(θ/2) - R`（θ = 180° − φ），φ→180° 时它发散 —— **掉头没法用
//! 有限半径圆滑掉**。要平滑，路径必须「冲过头再绕回来」（发夹），
//! 而发夹的转弯必须发生在**段中间**，不能发生在打卡点上。
//!
//! 于是每个节点的**切向方向是自由参数**：
//!
//! - 普通节点：取进出方向的**角平分线** ⇒ 节点处切向连续，不是折角；
//! - 掉头节点：取「入射方向左转 [`LOOP_ALPHA_DEG`]」——左转之后，进出
//!   方向不再对冲，转而各自往两侧分开，转弯被摊到相邻两段里。
//!
//! 实测这把上报尺度上的 >60° 急转从 22 处降到 **0 处**。

use super::geo::{distance, m_per_deg_lat, m_per_deg_lng};

/// 掉头节点的切向相对入射方向的转角（度，正 = 左转）。
///
/// 参数是**在真实上报链上扫出来的**（`sweep_loop_params_on_reporting_scale`）：
/// 几何 → 采样 → 起步压缩 → 打卡点对齐 → 吸附 → 限距 → 拐角补位 → 再限距，
/// 然后量**上报点**的转角。
///
/// ⚠️ 早先那版扫描只量了「几何等距采样」的转角，那个量具测不到上报尺度
/// 的真实尖角（见 `nudge_to_corners` 的位移上限说明），所以结论是错的。
///
/// 换成真链、并且**与门禁共用同一批判据函数**之后（`pick_best_loop_params`）：
/// | 参数 | 上报 max | 上报 >60° | 几何 >60° | 几何 max | 接缝 max | 结果 |
/// |---|---|---|---|---|---|---|
/// | **80 / 1.8 / 1.4（本档）** | 90.3° | 89 处 | 0 | 51.7° | 73.1° | **✓ 保留** |
/// | 100 / 2.2 / 1.6 | 96.0° | 65 处 | 0 | 57.9° | 69.5° | ✗ 见下 |
/// | 100 / 2.4 / 1.6 | 94.0° | 65 处 | 0 | 56.1° | 70.5° | ✗ 见下 |
///
/// ⚠️ 后两档在**本地门禁里全过**，但部署到生产后立刻翻车：
/// 切向变长 ⇒ 环变胖 ⇒「样条环有 2 个点落在围栏外」⇒ 退回路线规划 ⇒
/// 上报首过序变成 `#4 先于 #1` ⇒ 服务端判「按顺序通过所有点位」失败。
///
/// ⇒ **本地门禁缺一条判据：「环在围栏内」**。围栏是学校下发的，本地夹具
/// 里没有，所以门禁量不到它。这条只能靠生产验证 ⇒ 教训：门禁覆盖不到的
/// 约束（外部数据），改参数时必须先在生产跑一次规划看日志。
///
/// ⇒ 所以**保留 80 / 1.8 / 1.4**：「上报 >60° 少 27%」的收益不值得拿
/// 「环出围栏 + 首过序乱」去换。真正的大头是 `nudge_to_corners` 的位移上限
/// （那个从 170° 降到 90°，且不动环的形状）。
///
/// ⚠️ 扫描量具本身踩过**三次**「判据自己会错」，每次都改变了结论：
/// ① 只量几何等距采样 ⇒ 漏掉上报尺度的真尖角；
/// ② 只量上报层首过序 ⇒ 漏掉**几何层**塌掉的档；
/// ③ 扫描与门禁的步长/半径口径不同 ⇒ 结论不可复现。
/// ⇒ 现在的做法：扫描与门禁**共用同一批函数**（见测试模块里的
/// `geom_first_pass` / `geom_turns` / `junction_turns` /
/// `reported_first_pass_broken` / `reported_turns_stats`），
/// 「扫描说行」⇒「门禁必过」。
pub const LOOP_ALPHA_DEG: f64 = 80.0;

/// 普通节点的切向长度系数（乘以「到较近邻点的距离」）。
///
/// 切向越长 ⇒ 节点处的弯摊得越开 ⇒ 上报尺度的转角越小。1.6 是在真链上
/// 扫出来的（见 [`LOOP_ALPHA_DEG`] 的扫描说明）。
pub const LOOP_H_SCALE: f64 = 1.4;

/// 掉头节点的切向长度系数。
///
/// 掉头处切向越长，绕回来的发夹越大 ⇒ 转弯摊得越开 ⇒ 上报尺度上的
/// 转角越小。2.0 是在真链上扫出来的（见 [`LOOP_ALPHA_DEG`] 的扫描说明）。
pub const LOOP_H_REV: f64 = 1.8;

/// 每圈换道的横向位移（米）。
///
/// 真机跑者会在不同道上跑（第 n 道比第 1 道外移 1.22m）。多圈轨迹要看起来
/// 像「一簇环」而不是「同一条线画 N 遍」，就得让圈与圈之间错开一点。
///
/// **这里取 0**：横向偏移会让圈与圈的**接缝**处横跳一段（实测接缝处多出
/// 一处 86° 的折角），而多圈的「带」由 [`add_gps_noise`] 的 OU 噪声给出
/// （真机同款：多圈不会完全重合，而是像真机那样一簇）。
pub const LANE_SHIFT_M: f64 = 0.0;

/// 进出方向近乎对冲的判定阈值（`d_in + d_out` 的模长）。
///
/// 小于它 ⇒ 该节点是掉头，切向改用「入射方向左转 [`LOOP_ALPHA_DEG`]」。
pub(crate) const REVERSAL_EPS: f64 = 0.35;

/// 穿过给定点的闭合 Hermite 环，按弧长近似等距采样。
///
/// - `points`：环上的节点，**顺序即经过次序**。
/// - `step_m`：输出点的近似间距（米）。
///
/// 返回的最后一个点与第一个点相同（环是闭合的）。
#[must_use]
pub fn loop_through(points: &[(f64, f64)], step_m: f64) -> Vec<(f64, f64)> {
    loop_through_with(
        points,
        step_m,
        LOOP_ALPHA_DEG,
        LOOP_H_SCALE,
        LOOP_H_REV,
        REVERSAL_EPS,
    )
}

/// [`loop_through`] 的可调参数版本：掉头转角、切向长度系数、掉头判定阈值。
///
/// 抽出来是为了能**在真实上报链上**扫参数 —— 急转是**上报尺度**的现象
/// （几何上很缓的弯，采样点一稀就变成尖角），只看几何等距采样会量错。
/// 参数默认值就是上面那几个常量，生产路径仍走 `loop_through`。
#[must_use]
pub fn loop_through_with(
    points: &[(f64, f64)],
    step_m: f64,
    alpha_deg: f64,
    h_scale: f64,
    h_rev: f64,
    reversal_eps: f64,
) -> Vec<(f64, f64)> {
    let n = points.len();
    if n < 3 {
        return points.to_vec();
    }
    let step = if step_m > 0.0 { step_m } else { 5.0 };

    // 局部平面坐标（米）：切向长度、角度都在米制下算。
    let lat0 = points[0].0;
    let mlat = m_per_deg_lat(lat0).max(1.0);
    let mlng = m_per_deg_lng(lat0).max(1.0);
    let xy: Vec<(f64, f64)> = points
        .iter()
        .map(|p| ((p.1 - points[0].1) * mlng, (p.0 - lat0) * mlat))
        .collect();

    // 每个节点的切向方向与切向长度。
    let mut tang: Vec<(f64, f64)> = Vec::with_capacity(n);
    let mut hlen: Vec<f64> = Vec::with_capacity(n);
    for i in 0..n {
        let prev = (i + n - 1) % n;
        let next = (i + 1) % n;
        let d_in = unit((xy[i].0 - xy[prev].0, xy[i].1 - xy[prev].1));
        let d_out = unit((xy[next].0 - xy[i].0, xy[next].1 - xy[i].1));
        let sum = (d_in.0 + d_out.0, d_in.1 + d_out.1);
        let reversal = sum.0.hypot(sum.1) < reversal_eps;
        let t = if reversal {
            // 掉头：入射方向左转 alpha_deg。
            let a = alpha_deg.to_radians();
            let (c, s) = (a.cos(), a.sin());
            unit((d_in.0 * c - d_in.1 * s, d_in.0 * s + d_in.1 * c))
        } else {
            unit(sum)
        };
        tang.push(t);
        let near = dist_xy(xy[i], xy[prev]).min(dist_xy(xy[i], xy[next]));
        hlen.push(near * if reversal { h_rev } else { h_scale });
    }

    let mut out: Vec<(f64, f64)> = Vec::with_capacity(n * 64);
    let mut last_seg_start = 0usize;
    for i in 0..n {
        let j = (i + 1) % n;
        let seg = dist_xy(xy[i], xy[j]);
        if seg < 1e-6 {
            continue;
        }
        let steps = ((seg / step).ceil() as usize).clamp(4, 400);
        last_seg_start = out.len();
        let (p0, p1) = (xy[i], xy[j]);
        let (t0, t1) = (tang[i], tang[j]);
        let (h0, h1) = (hlen[i], hlen[j]);
        for k in 0..steps {
            let u = k as f64 / steps as f64;
            let (u2, u3) = (u * u, u * u * u);
            let (h00, h10, h01, h11) = (
                2.0 * u3 - 3.0 * u2 + 1.0,
                u3 - 2.0 * u2 + u,
                -2.0 * u3 + 3.0 * u2,
                u3 - u2,
            );
            let x = h00 * p0.0 + h10 * h0 * t0.0 + h01 * p1.0 + h11 * h1 * t1.0;
            let y = h00 * p0.1 + h10 * h0 * t0.1 + h01 * p1.1 + h11 * h1 * t1.1;
            out.push((lat0 + y / mlat, points[0].1 + x / mlng));
        }
    }
    if out.len() < 4 {
        return points.to_vec();
    }
    if let Some(first) = out.first().copied() {
        out.push(first);
    }
    rotate_to_last_leg_mid(&out, last_seg_start)
}

/// 把环的起点挪到「最后一段（末点 → 首点）」的中点。
///
/// 两个理由：
///
/// 1. **首次经过的点位次序不变**——起点落在「末点→首点」这一段里，往前
///    走先到的是**首点**（= 数组序的第一个点位）✓。
/// 2. **圈与圈的接缝落在低曲率处**——曲率在打卡点处最集中（那里的方向
///    变化有 140~164°）。接缝落在打卡点上时，实测接缝处多出一处 86° 的
///    折角；挪到段中点后那一处降到 60° 以下。
fn rotate_to_last_leg_mid(loop_pts: &[(f64, f64)], seg_start: usize) -> Vec<(f64, f64)> {
    let last = loop_pts.len() - 1;
    let start = seg_start.min(last.saturating_sub(1));
    let mut leg = 0.0f64;
    for i in start..last {
        leg += distance(loop_pts[i], loop_pts[i + 1]);
    }
    if leg <= 1e-6 {
        return loop_pts.to_vec();
    }
    let mut acc = 0.0f64;
    let mut idx = last - 1;
    for i in (start..last).rev() {
        acc += distance(loop_pts[i], loop_pts[i + 1]);
        if acc >= leg / 2.0 {
            idx = i;
            break;
        }
    }
    let mut out = Vec::with_capacity(loop_pts.len());
    out.extend_from_slice(&loop_pts[idx..]);
    out.extend_from_slice(&loop_pts[..=idx]);
    out
}

/// 按数组序穿过给定点的多圈轨迹。
///
/// - 环由 [`loop_through`] 生成（穿过全部点位，次序 = 数组序）。
/// - 圈与圈之间沿**环的起点切向**平移 [`LANE_SHIFT_M`]：真机跑者换道，
///   多圈因此是一「簇」而不是同一条线画 N 遍。
/// - 平移量沿圈**渐进**（螺旋）：第 k 圈从 `k−1` 个车道量渐变到 `k` 个，
///   于是圈接缝处位置连续 ⇒ 不会横跳出一处 180° 的折角。第一圈偏移恒为 0
///   ⇒ 打卡点在第一圈被**精确**命中。
/// - 叠加真机同款的 GPS 噪声（OU 过程）：相邻点有惯性，多圈自然成带。
///
/// `distance_m` 是目标里程；实际长度会略超（最后一圈截到目标为止）。
#[must_use]
pub fn lap_track_through(
    points: &[(f64, f64)],
    distance_m: f64,
    step_m: f64,
    seed: u64,
) -> Vec<(f64, f64)> {
    lap_track_through_with(
        points,
        distance_m,
        step_m,
        seed,
        LOOP_ALPHA_DEG,
        LOOP_H_SCALE,
        LOOP_H_REV,
        REVERSAL_EPS,
    )
}

/// [`lap_track_through`] 的可调参数版本（见 [`loop_through_with`]）。
#[expect(
    clippy::too_many_arguments,
    reason = "参数扫描要同时驱动三个形状参数 + 两个判据阈值"
)]
#[must_use]
pub fn lap_track_through_with(
    points: &[(f64, f64)],
    distance_m: f64,
    step_m: f64,
    seed: u64,
    alpha_deg: f64,
    h_scale: f64,
    h_rev: f64,
    reversal_eps: f64,
) -> Vec<(f64, f64)> {
    let loop_pts = loop_through_with(points, step_m, alpha_deg, h_scale, h_rev, reversal_eps);
    if loop_pts.len() < 4 {
        return loop_pts;
    }
    let lap_len = super::geo::path_length(&loop_pts);
    if lap_len <= 1.0 {
        return loop_pts;
    }
    let laps = (distance_m / lap_len).ceil().max(1.0) as usize;

    // 环起点的切向：车道偏移沿它走，圈接缝才连续。
    let dir = {
        let a = loop_pts[0];
        let b = loop_pts[1];
        let mlat = m_per_deg_lat(a.0).max(1.0);
        let mlng = m_per_deg_lng(a.0).max(1.0);
        let dx = (b.1 - a.1) * mlng;
        let dy = (b.0 - a.0) * mlat;
        let n = (dx * dx + dy * dy).sqrt();
        if n > 1e-9 {
            (dx / n, dy / n)
        } else {
            (1.0, 0.0)
        }
    };

    let seg_n = loop_pts.len() - 1;
    let mut out: Vec<(f64, f64)> = Vec::with_capacity(laps * loop_pts.len());
    for lap in 0..laps {
        for (j, p) in loop_pts.iter().enumerate().take(seg_n + 1) {
            // 上一圈的末点与本圈的首点是**同一个点**（环是闭合的）。留着它
            // 就多出一段零长线段，GPS 噪声会把它变成一段 0.5m 的随机方向
            // 小线段 ⇒ 那一处的转角变成随机的（实测接缝处多出 72°）。
            if lap > 0 && j == 0 {
                continue;
            }
            // 螺旋偏移：第 k 圈从 (k−1) 个车道量渐变到 k 个。
            let frac = j as f64 / seg_n as f64;
            let off = (lap as f64 - 1.0 + frac).max(0.0) * LANE_SHIFT_M;
            let mlat = m_per_deg_lat(p.0).max(1.0);
            let mlng = m_per_deg_lng(p.0).max(1.0);
            out.push((p.0 + dir.1 * off / mlat, p.1 + dir.0 * off / mlng));
        }
    }

    // 截到目标里程。
    //
    // 有意从 `out[1]` 开始：环是闭合的，`out[0]` 与上一段末点重合，保留会多出
    // 一段零长线段；代价是整条轨迹少一个起点（闭环场景可忽略）。
    let mut acc = 0.0f64;
    let mut cut: Vec<(f64, f64)> = Vec::with_capacity(out.len());
    for i in 1..out.len() {
        acc += distance(out[i - 1], out[i]);
        cut.push(out[i]);
        if acc >= distance_m {
            break;
        }
    }

    add_gps_noise(&mut cut, step_m, seed);
    cut
}

/// 给轨迹叠一层真机同款的 GPS 噪声（OU 过程）。
///
/// 相邻点有惯性 ⇒ 多圈不会完全重合，而是像真机那样一簇椭圆。
///
/// θ 和 σ 都按采样间距缩放，基准是真机样本的 14.9m 间距（θ=0.15、σ=1.1
/// 的原值就是在那个间距下标定的）：θ ∝ spacing/14.9（相关长度按米恒定
/// ≈100m）、σ ∝ √(spacing/14.9)（慢速漂移的带宽按米恒定 ≈2m）。
fn add_gps_noise(pts: &mut [(f64, f64)], step_m: f64, seed: u64) {
    use rand::{RngExt, SeedableRng};
    let mut rng = rand::rngs::StdRng::seed_from_u64(seed);
    let theta = 0.15 * (step_m / 14.9);
    let sigma = 1.1 * (step_m / 14.9).sqrt();
    let gauss = |rng: &mut rand::rngs::StdRng| {
        let u1: f64 = rng.random::<f64>().max(1e-12);
        let u2: f64 = rng.random();
        (-2.0 * u1.ln()).sqrt() * (std::f64::consts::TAU * u2).cos()
    };
    let mut jx = 0.0f64;
    let mut jy = 0.0f64;
    for p in pts.iter_mut() {
        jx += -theta * jx + sigma * gauss(&mut rng);
        jy += -theta * jy + sigma * gauss(&mut rng);
        let mlat = m_per_deg_lat(p.0).max(1.0);
        let mlng = m_per_deg_lng(p.0).max(1.0);
        p.0 += jy / mlat;
        p.1 += jx / mlng;
    }
}

fn unit(v: (f64, f64)) -> (f64, f64) {
    let n = v.0.hypot(v.1);
    if n > 1e-12 {
        (v.0 / n, v.1 / n)
    } else {
        (0.0, 0.0)
    }
}

fn dist_xy(a: (f64, f64), b: (f64, f64)) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

#[cfg(test)]
mod tests {
    include!("spline_tests_1.rs");
    include!("spline_tests_2.rs");
}

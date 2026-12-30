#![allow(
    clippy::assert_is_empty,
    reason = "断言统一写成 assert_eq! 形态，与相邻的长度断言保持一致"
)]
#![allow(
    clippy::cast_possible_truncation,
    reason = "浮点取整与窄化发生在坐标、像素和桶下标上，输入已由 1e4 级尺寸与 ±180° 坐标界定"
)]
#![allow(
    clippy::cast_possible_wrap,
    reason = "i64/usize 互转只发生在时间戳与下标，值域小于 2^31"
)]
#![allow(
    clippy::cast_precision_loss,
    reason = "整数转浮点是距离、像素与计数口径，值域远小于 2^53"
)]
#![allow(
    clippy::cast_sign_loss,
    reason = "先转无符号的都是长度、计数与时间差，负数在此前已过滤"
)]
#![allow(
    clippy::many_single_char_names,
    reason = "这里就是数学公式，单字母是行内记号"
)]
#![allow(
    clippy::map_unwrap_or,
    reason = "unwrap_or 与 map_or 的求值时机在这里有语义差别"
)]
#![allow(
    clippy::missing_errors_doc,
    reason = "这个入口的错误类别已在返回值与调用方注释里说明"
)]
#![allow(
    clippy::missing_panics_doc,
    reason = "panic 只发生在内部不变量被破坏时，公开入口正常输入走不到"
)]
#![allow(
    clippy::similar_names,
    reason = "几何公式里 lat/lng/x/y 是通用记号，改名反而看不清式子"
)]
#![allow(
    clippy::too_many_lines,
    reason = "这些是平铺的数据表、注册表或测试夹具，按行数切开反而看不出全貌"
)]
#![allow(
    clippy::uninlined_format_args,
    reason = "格式串单独写是为了与相邻日志模板对齐"
)]

//! 在围栏内规划路线。
//!
//! 之前的做法是「以围栏顶点均值为圆心，按目标里程反推半径画圈」——完全不管
//! 围栏形状。围栏是长条形或不规则多边形时，圆会有一大半落在围栏外，服务端
//! 判定轨迹越界，整条记录作废（表现为距离 0.00km）。
//!
//! 这里改成真正的围栏内填充：多边形内缩出安全区，用蛇形（boustrophedon）
//! 扫描铺满，实际长度对不上目标就调扫描间距重来。

use super::geo::{distance, m_per_deg_lat, m_per_deg_lng};
use crate::error::{Error, ErrorKind};

/// 离围栏边界至少留这么多米。贴边容易被判越界。
pub const EDGE_MARGIN_M: f64 = 20.0;

/// 蛇形扫描结果。
#[derive(Debug, Clone)]
pub struct FenceRoute {
    /// 路线点（BD-09，与围栏同坐标系）。
    pub points: Vec<(f64, f64)>,
    /// 实际长度（米）。
    pub length_m: f64,
    /// 用的扫描线数。
    pub lines: usize,
}

/// 多边形面积（鞋带公式，度²）。
fn polygon_area(poly: &[(f64, f64)]) -> f64 {
    if poly.len() < 3 {
        return 0.0;
    }
    let mut a = 0.0;
    for i in 0..poly.len() {
        let j = (i + 1) % poly.len();
        a += poly[i].0 * poly[j].1 - poly[j].0 * poly[i].1;
    }
    (a / 2.0).abs()
}

/// 把多边形往内缩（沿质心方向按比例缩放）。
///
/// 不是严格的 Minkowski 内缩，但对凸/近似凸的操场围栏足够用；不规则的凹多边形
/// 会缩得偏多，保守方向是对的——宁可小一点也不越界。
#[must_use]
pub fn shrink(poly: &[(f64, f64)], margin_m: f64) -> Vec<(f64, f64)> {
    if poly.len() < 3 {
        return poly.to_vec();
    }
    let n = poly.len() as f64;
    let cy = poly.iter().map(|p| p.0).sum::<f64>() / n;
    let cx = poly.iter().map(|p| p.1).sum::<f64>() / n;
    let mlat = m_per_deg_lat(cy).max(1.0);
    let mlng = m_per_deg_lng(cy).max(1.0);

    poly.iter()
        .map(|&(lat, lng)| {
            let dy = (lat - cy) * mlat;
            let dx = (lng - cx) * mlng;
            let d = (dy * dy + dx * dx).sqrt();
            if d <= margin_m || d < 1e-9 {
                // 太小的多边形缩完就没了，原地保留
                return (lat, lng);
            }
            let k = (d - margin_m) / d;
            (cy + dy * k / mlat, cx + dx * k / mlng)
        })
        .collect()
}

/// 点是否在多边形内（射线法）。
#[must_use]
pub fn contains(poly: &[(f64, f64)], lat: f64, lng: f64) -> bool {
    if poly.len() < 3 {
        return false;
    }
    let mut inside = false;
    let mut j = poly.len() - 1;
    for i in 0..poly.len() {
        let (yi, xi) = poly[i];
        let (yj, xj) = poly[j];
        if ((yi > lat) != (yj > lat)) && (lng < (xj - xi) * (lat - yi) / (yj - yi) + xi) {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// 求多边形与水平线的交点（用于扫描填充）。
fn scan_intersections(poly: &[(f64, f64)], lat: f64) -> Vec<f64> {
    let mut xs = Vec::new();
    let mut j = poly.len() - 1;
    for i in 0..poly.len() {
        let (yi, xi) = poly[i];
        let (yj, xj) = poly[j];
        if (yi > lat) != (yj > lat) {
            let t = (lat - yi) / (yj - yi);
            xs.push(xi + t * (xj - xi));
        }
        j = i;
    }
    xs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    xs
}

// ============ 障碍避让（建筑、水体） ============
//
// 几何规划是把打卡点按顺序用弧线串起来，纯几何，不看地面有什么。校区里
// 打卡点分属不同楼群，弧线直接从楼中间穿过去，地图上一眼假。
//
// 做法分两层：
//   1. 逐点：落在多边形内部的点，沿最近边推到边界外 margin
//   2. 逐段：线段横穿多边形（两端都在外面）时，插一段贴边绕行
// 第二层是必须的——采样间隔 8m，30m 宽的楼可能两端都在外面而中间穿墙。

/// 点是否严格落在多边形内部（射线法）。
#[must_use]
pub fn point_in_poly(poly: &[(f64, f64)], p: (f64, f64)) -> bool {
    if poly.len() < 3 {
        return false;
    }
    let mut inside = false;
    let mut j = poly.len() - 1;
    for i in 0..poly.len() {
        let (yi, xi) = poly[i];
        let (yj, xj) = poly[j];
        if (yi > p.0) != (yj > p.0) {
            let t = (p.0 - yi) / (yj - yi);
            if p.1 < xi + t * (xj - xi) {
                inside = !inside;
            }
        }
        j = i;
    }
    inside
}

/// 点到线段的最近点及其距离（米）。
fn closest_on_seg(a: (f64, f64), b: (f64, f64), p: (f64, f64)) -> ((f64, f64), f64) {
    let mlat = m_per_deg_lat(p.0).max(1.0);
    let mlng = m_per_deg_lng(p.0).max(1.0);
    let ay = a.0 * mlat;
    let ax = a.1 * mlng;
    let by = b.0 * mlat;
    let bx = b.1 * mlng;
    let py = p.0 * mlat;
    let px = p.1 * mlng;
    let dy = by - ay;
    let dx = bx - ax;
    let len2 = dy * dy + dx * dx;
    let t = if len2 < 1e-9 {
        0.0
    } else {
        (((py - ay) * dy + (px - ax) * dx) / len2).clamp(0.0, 1.0)
    };
    let qy = ay + t * dy;
    let qx = ax + t * dx;
    (
        ((qy / mlat), (qx / mlng)),
        ((py - qy).powi(2) + (px - qx).powi(2)).sqrt(),
    )
}

/// 把落在多边形内的点推到边界外 `margin_m`。
fn push_out(poly: &[(f64, f64)], p: (f64, f64), margin_m: f64) -> Option<(f64, f64)> {
    if !point_in_poly(poly, p) {
        return None;
    }
    // 找最近的一条边，从最近点沿「远离多边形」的方向推出去
    let mut best = f64::MAX;
    let mut nearest = p;
    for i in 0..poly.len() {
        let a = poly[i];
        let b = poly[(i + 1) % poly.len()];
        let (q, d) = closest_on_seg(a, b, p);
        if d < best {
            best = d;
            nearest = q;
        }
    }
    let mlat = m_per_deg_lat(p.0).max(1.0);
    let mlng = m_per_deg_lng(p.0).max(1.0);
    // 方向必须是「从 p 指向最近边点」再延伸出去。
    // 原来写成 nearest + (p - nearest) * k，那是往楼里推，越推越深。
    if best < 1e-6 {
        // 正好压在边上：用「远离多边形质心」当外法向
        let (cy, cx) = poly
            .iter()
            .fold((0.0, 0.0), |acc, q| (acc.0 + q.0, acc.1 + q.1));
        let cy = cy / poly.len() as f64;
        let cx = cx / poly.len() as f64;
        let (ny, nx) = (p.0 - cy, p.1 - cx);
        let nl = (ny * ny + nx * nx).sqrt().max(1e-12);
        return Some((
            p.0 + ny / nl * margin_m / mlat,
            p.1 + nx / nl * margin_m / mlng,
        ));
    }
    let dy = nearest.0 - p.0;
    let dx = nearest.1 - p.1;
    let k = (best + margin_m) / best;
    Some((p.0 + dy * k, p.1 + dx * k))
}

/// 线段是否与多边形某条边严格相交（端点重合不算）。
fn seg_crosses_poly(a: (f64, f64), b: (f64, f64), poly: &[(f64, f64)]) -> bool {
    for i in 0..poly.len() {
        let c = poly[i];
        let d = poly[(i + 1) % poly.len()];
        if seg_intersect(a, b, c, d) {
            return true;
        }
    }
    false
}

fn seg_intersect(a: (f64, f64), b: (f64, f64), c: (f64, f64), d: (f64, f64)) -> bool {
    let orient = |p: (f64, f64), q: (f64, f64), r: (f64, f64)| -> f64 {
        (q.0 - p.0) * (r.1 - p.1) - (q.1 - p.1) * (r.0 - p.0)
    };
    let o1 = orient(a, b, c);
    let o2 = orient(a, b, d);
    let o3 = orient(c, d, a);
    let o4 = orient(c, d, b);
    let eps = 1e-15;
    o1 * o2 < -eps && o3 * o4 < -eps
}

/// 线段的绕行方案：a → 贴边顶点序列 → b。
///
/// 只处理「两端都在多边形外」的情况。把顶点按在 a→b 的哪一侧分组，
/// 各组沿 a→b 投影排序，得到左右两条候选，取不穿墙且较短的那条。
fn detour_around(
    a: (f64, f64),
    b: (f64, f64),
    poly: &[(f64, f64)],
    margin_m: f64,
) -> Option<Vec<(f64, f64)>> {
    if poly.len() < 3 {
        return None;
    }
    let mlat = m_per_deg_lat(a.0).max(1.0);
    let mlng = m_per_deg_lng(a.0).max(1.0);
    // 外扩：顶点沿质心方向外推 margin
    let (cy, cx) = poly
        .iter()
        .fold((0.0, 0.0), |acc, p| (acc.0 + p.0, acc.1 + p.1));
    let cy = cy / poly.len() as f64;
    let cx = cx / poly.len() as f64;
    let grown: Vec<(f64, f64)> = poly
        .iter()
        .map(|p| {
            let dy = (p.0 - cy) * mlat;
            let dx = (p.1 - cx) * mlng;
            let dl = (dy * dy + dx * dx).sqrt().max(1e-9);
            (
                p.0 + dy / dl * margin_m / mlat,
                p.1 + dx / dl * margin_m / mlng,
            )
        })
        .collect();

    let diry = (b.0 - a.0) * mlat;
    let dirx = (b.1 - a.1) * mlng;
    let proj = |p: (f64, f64)| -> f64 { (p.0 - a.0) * mlat * diry + (p.1 - a.1) * mlng * dirx };
    let side = |p: (f64, f64)| -> f64 { diry * (p.1 - a.1) * mlng - dirx * (p.0 - a.0) * mlat };

    let mut cands: Vec<Vec<(f64, f64)>> = Vec::new();
    for want_left in [true, false] {
        let mut vs: Vec<(f64, f64)> = grown
            .iter()
            .copied()
            .filter(|p| {
                let sd = side(*p);
                if want_left { sd > 0.0 } else { sd < 0.0 }
            })
            .collect();
        if vs.is_empty() {
            continue;
        }
        vs.sort_by(|p, q| {
            proj(*p)
                .partial_cmp(&proj(*q))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let mut path = vec![a];
        path.extend(vs);
        path.push(b);
        // 每一段都不能再穿墙
        let clean = path
            .windows(2)
            .all(|w| !seg_crosses_poly(w[0], w[1], &grown));
        if clean {
            cands.push(path);
        }
    }
    cands.into_iter().min_by(|p, q| {
        path_len(p)
            .partial_cmp(&path_len(q))
            .unwrap_or(std::cmp::Ordering::Equal)
    })
}

/// 整条折线避让障碍：逐点推出 + 逐段绕行。
///
/// 返回新点列。避不开的部分保持原样（宁可穿一次也不要整条轨迹断掉）。
#[expect(
    clippy::unwrap_used,
    reason = "non-empty is guaranteed by the guard above"
)]
#[must_use]
pub fn avoid_blockers(
    points: &[(f64, f64)],
    blockers: &[Vec<(f64, f64)>],
    margin_m: f64,
) -> Vec<(f64, f64)> {
    if points.len() < 2 || blockers.is_empty() {
        return points.to_vec();
    }
    // 只留下真正有面积的局部障碍：
    // - 退化成一个点或一条线的 way 丢掉；
    // - 比轨迹自身尺度大得多的多边形丢掉——典型是跨区河道被错闭合成几十公里
    //   的巨大多边形：`detour_around` 会把它的顶点按投影全串进绕行路线，地图上
    //   就是一个横跨全区的大环（与路网/围栏/打卡点都无关）；`push_out` 也会把
    //   点甩到远处边界；
    //    （整条路线都在巨面里的情形同样由尺寸护栏拦住：巨面跨度远大于轨迹尺度。）
    let route_span_m = point_span_m(points);
    let polys: Vec<&Vec<(f64, f64)>> = blockers
        .iter()
        .filter(|p| p.len() >= 3 && point_span_m(p) > 4.0)
        .filter(|p| plausible_blocker(p, route_span_m))
        .collect();
    if polys.is_empty() {
        return points.to_vec();
    }

    // 第一步：把所有落在楼里的点推出去。
    //
    // 顺序很关键。先推再查段——否则「进入楼体」那一段的终点在楼里、
    // 「离开楼体」那一段的起点在楼里，两段都会被跳过，结果一个绕行点
    // 都不插，整条线照样穿墙（实测 400 点进去 400 点出来，什么都没变）。
    let mut pre: Vec<(f64, f64)> = points.to_vec();
    for p in &mut pre {
        for poly in &polys {
            if let Some(q) = push_out(poly, *p, margin_m) {
                *p = q;
            }
        }
    }

    // 第二步：两端都在外面的段，若仍横穿楼体就插一段贴边绕行
    let mut out: Vec<(f64, f64)> = Vec::with_capacity(pre.len());
    out.push(pre[0]);
    for i in 1..pre.len() {
        let (a, b) = (pre[i - 1], pre[i]);
        let mut cur = a;
        let mut hits: Vec<&Vec<(f64, f64)>> = polys
            .iter()
            .copied()
            .filter(|poly| {
                !point_in_poly(poly, cur)
                    && !point_in_poly(poly, b)
                    && seg_crosses_poly(cur, b, poly)
            })
            .collect();
        hits.sort_by(|p, q| {
            let dp = closest_on_seg(cur, b, p[0]).1;
            let dq = closest_on_seg(cur, b, q[0]).1;
            dp.partial_cmp(&dq).unwrap_or(std::cmp::Ordering::Equal)
        });
        for poly in hits {
            if !point_in_poly(poly, cur)
                && seg_crosses_poly(cur, b, poly)
                && let Some(path) = detour_around(cur, b, poly, margin_m)
            {
                for p in path.into_iter().skip(1) {
                    if p != b {
                        out.push(p);
                    }
                }
                cur = *out.last().unwrap();
            }
        }
        out.push(b);
    }

    // 第三步：绕行点可能又贴到别的楼，再推一次
    for p in &mut out {
        for poly in &polys {
            if let Some(q) = push_out(poly, *p, margin_m) {
                *p = q;
            }
        }
    }
    out
}

/// 只把落在多边形内的点推出去，**不插点、不动点数、不改时间戳**。
///
/// 给「折线避让 → 沿弧长重新取点」之后的兜底用：重新取的点落在原折线的
/// 弦上，两条弦的交点会切进多边形角部（实测修好坐标系和预览之后，158 个
/// 上报点里仍有 2 个在禁区里，最近边界 0.6 m——视觉上就是线还擦着楼角）。
/// 这里逐点做一次最小位移推出，点数不变，所以后面按索引对时间戳的映射
/// 依然成立。
///
/// 返回被推动的点数。
pub fn nudge_outside(
    points: &mut [(f64, f64)],
    blockers: &[Vec<(f64, f64)>],
    margin_m: f64,
) -> usize {
    if points.is_empty() || blockers.is_empty() {
        return 0;
    }
    let route_span_m = point_span_m(points);
    let polys: Vec<&Vec<(f64, f64)>> = blockers
        .iter()
        .filter(|p| p.len() >= 3 && point_span_m(p) > 4.0)
        .filter(|p| plausible_blocker(p, route_span_m))
        .collect();
    if polys.is_empty() {
        return 0;
    }
    let mut moved = 0usize;
    for p in points.iter_mut() {
        let before = *p;
        for poly in &polys {
            if let Some(q) = push_out(poly, *p, margin_m) {
                *p = q;
            }
        }
        if *p != before {
            moved += 1;
        }
    }
    moved
}

/// `spacing_m` 是相邻扫描线的间距（米）。越小线越密、总长越长。
// route_along_fence 已接管，保留作算法参考；现在只有测试在用。
/// 带障碍的蛇形扫描。障碍（湖、河、楼）内部不铺线。
fn boustrophedon_avoiding(
    poly: &[(f64, f64)],
    spacing_m: f64,
    blockers: &[Vec<(f64, f64)>],
) -> (Vec<(f64, f64)>, usize) {
    if poly.len() < 3 || spacing_m <= 0.0 {
        return (Vec::new(), 0);
    }
    let lat_min = poly.iter().map(|p| p.0).fold(f64::MAX, f64::min);
    let lat_max = poly.iter().map(|p| p.0).fold(f64::MIN, f64::max);
    let mlat = m_per_deg_lat(f64::midpoint(lat_min, lat_max)).max(1.0);
    let dlat = spacing_m / mlat;

    let mut pts = Vec::new();
    let mut line_idx = 0usize;
    let mut lat = lat_min + dlat / 2.0;
    let mut forward = true;

    while lat < lat_max {
        let xs = scan_intersections(poly, lat);
        // 交点成对出现，逐段填充（支持凹多边形）
        for pair in xs.chunks(2) {
            if pair.len() < 2 {
                break;
            }
            let (mut x0, mut x1) = (pair[0], pair[1]);
            // 被障碍盖住的区间直接跳过——不然轨迹从湖面上划过去
            let mid = f64::midpoint(x0, x1);
            if blockers.iter().any(|b| contains(b, lat, mid)) {
                continue;
            }
            if !forward {
                std::mem::swap(&mut x0, &mut x1);
            }
            // 换线时必须补本行起点：只比较经度会漏判——换行时经度本来就相同
            // （都在同一侧），纬度却变了，跳过后会从上一行末端斜穿到本行起点。
            pts.push((lat, x0));
            pts.push((lat, x1));
        }
        forward = !forward;
        line_idx += 1;
        lat += dlat;
    }
    (pts, line_idx)
}

/// 点集的南北跨度（米），用来定外扩量。
fn point_span_m(pts: &[(f64, f64)]) -> f64 {
    if pts.len() < 2 {
        return 0.0;
    }
    let mlat = m_per_deg_lat(pts[0].0).max(1.0);
    let mlng = m_per_deg_lng(pts[0].0).max(1.0);
    let dlat = pts.iter().map(|p| p.0).fold(f64::MIN, f64::max)
        - pts.iter().map(|p| p.0).fold(f64::MAX, f64::min);
    let dlng = pts.iter().map(|p| p.1).fold(f64::MIN, f64::max)
        - pts.iter().map(|p| p.1).fold(f64::MAX, f64::min);
    ((dlat * mlat).powi(2) + (dlng * mlng).powi(2)).sqrt()
}

/// 障碍多边形是否在「局部障碍」的合理尺寸内。
///
/// 跨区河道被错闭合成巨大多边形时，`detour_around` 会把它的全部顶点按投影
/// 串进绕行路线（几十公里的大环），`push_out` 也会把点甩到远处边界。超过
/// 轨迹自身尺度的 4 倍 + 300m 的多边形不再当作局部障碍（正常楼/湖/施工区
/// 都在这个范围内）。数据入口处另有一道 `roadnet::sanitize_polygons`。
fn plausible_blocker(poly: &[(f64, f64)], route_span_m: f64) -> bool {
    point_span_m(poly) <= route_span_m * 4.0 + 300.0
}

/// 折线总长（米）。
#[must_use]
pub fn path_len(pts: &[(f64, f64)]) -> f64 {
    pts.windows(2).map(|w| distance(w[0], w[1])).sum()
}

/// 在围栏内规划一条长度接近 `want_m` 的路线。
///
/// 不靠调扫描间距——间距只能取「几条线」，总长是跳变的（800m 的目标只能拿到
/// 850m 或 1284m，中间没有解）。改成先铺一条足够密的蛇形路径，再沿路径走到
/// 目标长度为止。这样长度是连续可控的。
///
/// # Errors
///
/// 失败时返回 [`Error`]：`ErrorKind` 区分登录态、限频、网络、厂商拒绝、围栏几何
/// 与本机 IO，调用方按类别决定提示与是否重试。
pub fn route_in_fence(fence: &[(f64, f64)], want_m: f64) -> Result<FenceRoute, Error> {
    route_in_fence_with(fence, want_m, &[])
}

/// 带必经点的版本。
///
/// 打卡点必须被轨迹经过（服务端按「轨迹点离打卡点多近」判定命中），所以
/// 蛇形不能从围栏一头漫无目的地铺——2000m 的里程在 1km 高的围栏里只够铺两三行，
/// 铺在最南边就离北边的打卡点 700 多米远，五个点全部 MISS。
///
/// 做法：先用必经点算出包围盒，在盒内（再和围栏求交）铺蛇形，最后把路径
/// 整体平移到覆盖所有必经点。
///
/// # Errors
///
/// 失败时返回 [`Error`]：`ErrorKind` 区分登录态、限频、网络、厂商拒绝、围栏几何
/// 与本机 IO，调用方按类别决定提示与是否重试。
pub fn route_in_fence_with(
    fence: &[(f64, f64)],
    want_m: f64,
    must: &[(f64, f64)],
) -> Result<FenceRoute, Error> {
    route_in_fence_avoiding(fence, want_m, must, &[])
}

/// 带障碍的版本：湖、河、池塘等区域不铺线。
///
/// # Errors
///
/// 失败时返回 [`Error`]：`ErrorKind` 区分登录态、限频、网络、厂商拒绝、围栏几何
/// 与本机 IO，调用方按类别决定提示与是否重试。
pub fn route_in_fence_avoiding(
    fence: &[(f64, f64)],
    want_m: f64,
    must: &[(f64, f64)],
    blockers: &[Vec<(f64, f64)>],
) -> Result<FenceRoute, Error> {
    if fence.len() < 3 {
        return Err(ErrorKind::fence("围栏点数不足，无法规划".into()));
    }
    if want_m <= 0.0 {
        return Err(ErrorKind::fence("目标里程必须为正".into()));
    }

    // 只保留真正落在围栏内的必经点
    let must_inside: Vec<(f64, f64)> = must
        .iter()
        .copied()
        .filter(|p| contains(fence, p.0, p.1))
        .collect();

    // 有必经点时，蛇形范围收缩到「必经点包围盒」与「围栏」的交集，
    // 这样里程才会花在打卡点附近，而不是花在没人去的角落。
    let work_area: Vec<(f64, f64)> = if must_inside.len() >= 2 {
        // 外扩要够：钉点必须落在扫描线覆盖的区域内，否则会撕出几百米的直线跳跃
        let pad_m = 15.0_f64.max(point_span_m(&must_inside) * 0.35);
        let mlat = m_per_deg_lat(must_inside[0].0).max(1.0);
        let mlng = m_per_deg_lng(must_inside[0].0).max(1.0);
        let lat_min = must_inside.iter().map(|p| p.0).fold(f64::MAX, f64::min) - pad_m / mlat;
        let lat_max = must_inside.iter().map(|p| p.0).fold(f64::MIN, f64::max) + pad_m / mlat;
        let lng_min = must_inside.iter().map(|p| p.1).fold(f64::MAX, f64::min) - pad_m / mlng;
        let lng_max = must_inside.iter().map(|p| p.1).fold(f64::MIN, f64::max) + pad_m / mlng;
        let box_poly = vec![
            (lat_min, lng_min),
            (lat_min, lng_max),
            (lat_max, lng_max),
            (lat_max, lng_min),
        ];
        // 这里**不做**围栏求交：直接拿包围盒当扫描范围，越界的采样点由后面
        // 的围栏过滤掉。早先注释写着「用围栏裁掉盒子的越界部分」，但那段裁剪
        // 并不存在（`box_poly` 只算出来就被丢弃），别按注释去找那段逻辑。
        let _ = &box_poly;
        box_poly
    } else {
        shrink(fence, EDGE_MARGIN_M)
    };

    let inner = work_area;
    let lat_min = inner.iter().map(|p| p.0).fold(f64::MAX, f64::min);
    let lat_max = inner.iter().map(|p| p.0).fold(f64::MIN, f64::max);
    let heat_m = (lat_max - lat_min) * m_per_deg_lat(f64::midpoint(lat_min, lat_max));
    if heat_m < 10.0 {
        return Err(ErrorKind::fence(format!(
            "围栏太窄（南北 {heat_m:.0}m），放不下轨迹"
        )));
    }

    let mlat = m_per_deg_lat(f64::midpoint(lat_min, lat_max)).max(1.0);
    let mlng = m_per_deg_lng(f64::midpoint(lat_min, lat_max)).max(1.0);
    let area_m2 = polygon_area(&inner) * mlat * mlng;

    // 铺密一点：间距取「15m」和「能塞下的最密」二者较大值
    let spacing = 15.0f64.max(heat_m / 400.0);
    let (dense, lines) = boustrophedon_avoiding(&inner, spacing, blockers);
    if dense.len() < 2 {
        return Err(ErrorKind::fence("围栏内没能生成扫描线".into()));
    }
    let dense_len = path_len(&dense);
    if dense_len < want_m {
        return Err(ErrorKind::fence(format!(
            "围栏面积不够：内缩后约 {area_m2:.0} m²，铺满只有 {dense_len:.0} m 轨迹（目标 {want_m:.0} m）\n\
             换个更小的目标里程，或者确认围栏是否正确"
        )));
    }

    // 沿密路径走 `walk` 米，返回折线和实际长度
    let walk_to = |walk: f64| -> (Vec<(f64, f64)>, f64) {
        let mut pts: Vec<(f64, f64)> = vec![dense[0]];
        let mut acc = 0.0;
        for w in dense.windows(2) {
            let d = distance(w[0], w[1]);
            if acc + d >= walk {
                let t = ((walk - acc) / d).clamp(0.0, 1.0);
                pts.push((
                    w[0].0 + (w[1].0 - w[0].0) * t,
                    w[0].1 + (w[1].1 - w[0].1) * t,
                ));
                acc = walk;
                break;
            }
            pts.push(w[1]);
            acc += d;
        }
        (pts, acc)
    };

    // 闭合要占里程，但「回起点的距离」取决于走到哪里，是个不动点问题：
    // 走 want-back 得到新终点 → 新 back 又变了。迭代几次就收敛得差不多了。
    // 不预留会超（2000 跑成 2320），只迭代一次又会欠（2000 跑成 1803）。
    let mut target = want_m;
    let mut best: Option<(Vec<(f64, f64)>, f64)> = None;
    for _ in 0..6 {
        let (mut pts, acc) = walk_to(target.max(1.0));
        let total = match (pts.first(), pts.last()) {
            (Some(&a), Some(&b)) => {
                let back = distance(b, a);
                // 绕回起点的距离占比太小时才闭合。小围栏上这段能占到 40%，
                // 硬闭合会把目标里程压得对不上，不如留个开环——
                // 服务端按累计里程判定，开环不会因此变无效。
                if back > 1.0 && back <= want_m * 0.12 {
                    pts.push(a);
                    acc + back
                } else {
                    acc
                }
            }
            _ => acc,
        };
        let err = (total - want_m).abs();
        if best.as_ref().is_none_or(|b| err < b.1) {
            best = Some((pts, total));
        }
        if err < want_m * 0.01 {
            break;
        }
        // 按误差修正：跑长了就少走，跑短了多走。
        // 上限给到 want_m * 1.15：不闭合时 target 就是真实里程，不受闭合距离挤压。
        target = (target - (total - want_m)).clamp(want_m * 0.3, want_m * 1.15);
    }

    let (points, _length_m) = best.ok_or_else(|| ErrorKind::fence("围栏内规划失败".into()))?;

    // 把必经点钉进折线，保证轨迹真的穿过打卡点。
    //
    // 钉点会把折线拐出去再拐回来，长度随之变长（实测 2000m 能涨到 2551m）。
    // 所以先量一次钉点带来的增量，按缺口重新规划，再钉一次。
    // 钉点的增量取决于点位相对路径的位置，第一次估不准——缩短后重规划，
    // 路径变了，增量也跟着变。迭代几次取最接近目标的那个。
    let points = if must_inside.is_empty() {
        points
    } else {
        let mut best_pin: Option<(Vec<(f64, f64)>, f64)> = None;
        let mut target = want_m;
        for _ in 0..5 {
            let base = if (target - want_m).abs() < 1.0 {
                points.clone()
            } else {
                match route_in_fence_with(fence, target.max(want_m * 0.3), &[]) {
                    Ok(r) => r.points,
                    Err(_) => break,
                }
            };
            let pinned = pin_checkpoints(&base, &must_inside);
            let len = path_len(&pinned);
            let err = (len - want_m).abs();
            if best_pin.as_ref().is_none_or(|b| err < b.1) {
                best_pin = Some((pinned, err));
            }
            if err < want_m * 0.03 {
                break;
            }
            target = (target - (len - want_m)).clamp(want_m * 0.3, want_m * 1.5);
        }
        best_pin.map(|b| b.0).unwrap_or(points)
    };
    let length_m = path_len(&points);

    Ok(FenceRoute {
        points,
        length_m,
        lines,
    })
}

/// 转角倒圆：把折线的尖角换成圆弧。
///
/// 蛇形扫描出来是 `_|_|_|_|` 这种直角折线，在地图上一眼就是机器画的。
/// 人跑步拐弯是弧线，哪怕原地折返也有个半径。
///
/// `radius_m` 是倒圆半径，超过半边长就自动收敛。
///
/// # Panics
///
/// 只在内部不变量被破坏时 panic（下标依赖调用方已校验的长度）；
/// 通过公开入口的正常输入不会走到。
#[must_use]
pub fn round_corners(path: &[(f64, f64)], radius_m: f64, seg_per_corner: usize) -> Vec<(f64, f64)> {
    if path.len() < 3 || radius_m <= 0.0 || seg_per_corner == 0 {
        return path.to_vec();
    }
    let mut out = vec![path[0]];
    for i in 1..path.len() - 1 {
        let (a, b, c) = (path[i - 1], path[i], path[i + 1]);
        let ab = distance(a, b);
        let bc = distance(b, c);
        if ab < 1e-6 || bc < 1e-6 {
            out.push(b);
            continue;
        }
        // 倒圆半径不能超过任一边的一半
        let r = radius_m.min(ab / 2.0).min(bc / 2.0);
        if r < 0.5 {
            out.push(b);
            continue;
        }
        // 从 b 沿两边各退 r 米，得到切点
        let ka = r / ab;
        let kc = r / bc;
        let p1 = (b.0 + (a.0 - b.0) * ka, b.1 + (a.1 - b.1) * ka);
        let p2 = (b.0 + (c.0 - b.0) * kc, b.1 + (c.1 - b.1) * kc);
        // 用二次贝塞尔近似圆弧，控制点就是顶点 b
        for k in 0..=seg_per_corner {
            let t = k as f64 / seg_per_corner as f64;
            let u = 1.0 - t;
            out.push((
                u * u * p1.0 + 2.0 * u * t * b.0 + t * t * p2.0,
                u * u * p1.1 + 2.0 * u * t * b.1 + t * t * p2.1,
            ));
        }
    }
    #[expect(
        clippy::unwrap_used,
        reason = "non-empty is guaranteed by the guard above"
    )]
    out.push(*path.last().unwrap());
    out
}

/// 给路径叠一层低频摆动。
///
/// 人跑步不会精确贴线，会有横向漂移（避让行人、贴着路边）。用几段不同频率
/// 的正弦叠加，平均值为零，不改变起终点和总长度太多。
#[must_use]
pub fn add_wander(
    path: &[(f64, f64)],
    amp_m: f64,
    wavelength_m: f64,
    seed: u64,
) -> Vec<(f64, f64)> {
    if path.len() < 3 || amp_m <= 0.0 || wavelength_m <= 1.0 {
        return path.to_vec();
    }
    // 先算累计弧长，摆动按弧长走，不按点数
    let mut acc = vec![0.0f64; path.len()];
    for i in 1..path.len() {
        acc[i] = acc[i - 1] + distance(path[i - 1], path[i]);
    }
    let total = acc[path.len() - 1];
    if total < 1.0 {
        return path.to_vec();
    }
    // 三个不成整数比的频率，避免周期性太明显
    let ph1 = (seed % 1000) as f64 / 1000.0 * std::f64::consts::TAU;
    let ph2 = (seed % 997) as f64 / 997.0 * std::f64::consts::TAU;

    let mut out = Vec::with_capacity(path.len());
    for i in 0..path.len() {
        // 切线方向。必须先把度换算成米——纬度和经度的度长差了 1.65 倍，
        // 直接拿度当向量算，法向会歪到天涯海角（实测把点推到 108km 外）。
        let (dlat, dlng) = if i + 1 < path.len() {
            (path[i + 1].0 - path[i].0, path[i + 1].1 - path[i].1)
        } else {
            (path[i].0 - path[i - 1].0, path[i].1 - path[i - 1].1)
        };
        let mlat = m_per_deg_lat(path[i].0).max(1.0);
        let mlng = m_per_deg_lng(path[i].0).max(1.0);
        let (dy_m, dx_m) = (dlat * mlat, dlng * mlng);
        let len_m = (dy_m * dy_m + dx_m * dx_m).sqrt().max(1e-9);
        // 法向（左转 90 度），仍是米
        let (ny_m, nx_m) = (-dx_m / len_m, dy_m / len_m);

        let s = acc[i];
        let w = amp_m
            * (0.6 * (s / wavelength_m * std::f64::consts::TAU + ph1).sin()
                + 0.3 * (s / (wavelength_m * 2.7) * std::f64::consts::TAU + ph2).sin()
                + 0.1 * (s / (wavelength_m * 7.3) * std::f64::consts::TAU).sin());

        // 首尾不摆动，保证起终点精确
        let fade = if i == 0 || i + 1 == path.len() {
            0.0
        } else {
            let head = (s / 20.0).min(1.0);
            let tail = ((total - s) / 20.0).min(1.0);
            head.min(tail)
        };

        // 米的偏移再换算回度
        out.push((
            path[i].0 + ny_m * w * fade / mlat,
            path[i].1 + nx_m * w * fade / mlng,
        ));
    }
    out
}

/// 沿边界绕圈最多几圈：再多就明显是机器绕圈了。
pub const MAX_FENCE_LAPS: f64 = 3.0;

/// 沿边界内缩跑的一圈长度与可生成上限（米）。
///
/// 圈数被 [`MAX_FENCE_LAPS`] 卡住，所以目标里程超过 `3 × 周长` 时无论怎么
/// 生成都到不了。规划前把这个数说出来，用户才知道该把目标调到多少，
/// 而不是只看到「偏差 -29.9%」以为生成器坏了（#21）。
#[must_use]
pub fn along_fence_capacity(fence: &[(f64, f64)], inset_m: f64) -> (f64, f64) {
    let one_lap = path_len(&shrink(fence, inset_m));
    (one_lap, one_lap * MAX_FENCE_LAPS)
}

/// 沿围栏边界内缩跑。
///
/// OSM 在多数校园里几乎是空的（实测某个校区整片只有 1 个 landuse 标签），
/// 拿不到道路和水域，就没法判断哪里能走哪里是湖。但**围栏边界一定是可走的**
/// ——学校圈地时边界就是围墙或道路。
///
/// 所以最稳的路线是贴着围栏内缩若干米跑圈：不会穿水、不会穿楼，形状也像
/// 人绕着校园跑。里程不够就再来一圈。
///
/// # Errors
///
/// 失败时返回 [`Error`]：`ErrorKind` 区分登录态、限频、网络、厂商拒绝、围栏几何
/// 与本机 IO，调用方按类别决定提示与是否重试。
pub fn route_along_fence(
    fence: &[(f64, f64)],
    want_m: f64,
    inset_m: f64,
    must: &[(f64, f64)],
) -> Result<FenceRoute, Error> {
    if fence.len() < 3 {
        return Err(ErrorKind::fence("围栏点数不足".into()));
    }
    if want_m <= 0.0 {
        return Err(ErrorKind::fence("目标里程必须为正".into()));
    }
    let ring = shrink(fence, inset_m);
    let one_lap = path_len(&ring);
    if one_lap < 20.0 {
        return Err(ErrorKind::fence(format!(
            "内缩后周长只有 {one_lap:.0}m，太短"
        )));
    }

    // 圈数：想跑够里程，但不要超过 3 圈（再多就明显是机器绕圈了）
    let laps = (want_m / one_lap).ceil().clamp(1.0, MAX_FENCE_LAPS);
    let mut points: Vec<(f64, f64)> = Vec::new();
    let mut acc = 0.0;
    for lap in 0..laps as usize {
        let mut step = ring.clone();
        // 偶数圈反向走，避免和上一圈完全重合
        if lap % 2 == 1 {
            step.reverse();
        }
        // 第一圈也要按目标截断——不然跑 1500m 的目标会走满整圈 3300m
        let skip = usize::from(!points.is_empty());
        for &p in step.iter().skip(skip) {
            if acc >= want_m {
                break;
            }
            if let Some(&last) = points.last() {
                acc += distance(last, p);
            }
            points.push(p);
        }
        if acc >= want_m {
            break;
        }
    }

    // 打卡点：环形路径上找最近的顶点插进去
    if !must.is_empty() {
        for &m in must {
            let mut best_i = 0;
            let mut bd = f64::MAX;
            for (i, &p) in points.iter().enumerate() {
                let d = distance(p, m);
                if d < bd {
                    bd = d;
                    best_i = i;
                }
            }
            // 只在内缩环附近生成支线，不硬跳过去
            if bd < 150.0 {
                points.insert(best_i + 1, m);
            }
        }
    }

    let length_m = path_len(&points);
    Ok(FenceRoute {
        points,
        length_m,
        lines: laps as usize,
    })
}

/// 按给定顺序穿过所有必经点，凑够里程。
///
/// 服务端判「按顺序通过所有点位」用的是点位数组顺序，而数组顺序不一定
/// 是地理上的环形顺序——实测某校的 5 个点是「东→西→更西→东→中间」的
/// 锯齿，绕圈永远对不上。所以骨架必须按顺序串。
///
/// 走法：每两个点之间走一条绕行弧（不是直线），弧朝围栏内侧鼓出，这样
/// 既按顺序经过，又不会横穿整个校区。里程不够就在最后两个点之间多绕。
#[expect(
    clippy::unwrap_used,
    reason = "non-empty is guaranteed by the guard above"
)]
pub fn route_through_in_order(
    fence: &[(f64, f64)],
    want_m: f64,
    must: &[(f64, f64)],
    seed: u64,
) -> Result<FenceRoute, Error> {
    if must.len() < 2 {
        return Err(ErrorKind::fence("至少两个必经点".into()));
    }
    if want_m <= 0.0 {
        return Err(ErrorKind::fence("目标里程必须为正".into()));
    }
    // 硬防护：必经点必须落在这个围栏附近。
    //
    // 踩过：CLI 没传中心点，锚点是 (0,0)，围栏兜底选了 2677 公里外的学校，
    // 这里照样往下算，鼓出量按段长放大，最后生成 7640 公里、152 万个点。
    for m in must {
        if !contains(fence, m.0, m.1) {
            let d = crate::track::geo::distance(*m, fence[0]);
            if d > 5000.0 {
                return Err(ErrorKind::fence(format!(
                    "必经点 ({:.5},{:.5}) 距围栏起点 {d:.0}m，不在同一个校区，拒绝规划",
                    m.0, m.1
                )));
            }
        }
    }
    // 目标里程上限：42 公里是项目硬上限
    if want_m > 42_000.0 {
        return Err(ErrorKind::fence(format!(
            "目标里程 {want_m:.0}m 超过 42000m 上限"
        )));
    }

    let mut rng = seed | 1;
    let mut next = || {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        rng
    };

    let mut points: Vec<(f64, f64)> = vec![must[0]];
    // 必经点按顺序串成**一个闭环**（末点回到首点）：补里程时绕这个圈跑，
    // 每圈都按同样的顺序再过一遍这些点（顺序闸只看首次经过）。
    let mut closed: Vec<(f64, f64)> = must.to_vec();
    closed.push(must[0]);
    let legs = closed.len() - 1;

    // 先按顺序把点串起来，每段用一条鼓出的弧
    for i in 0..legs {
        let (a, b) = (closed[i], closed[i + 1]);
        let d = distance(a, b);
        if d < 1.0 {
            points.push(b);
            continue;
        }
        // 弧的鼓出量。
        //
        // 原来是段长的 35%、夹在 30~180m。实测打卡点全是「某栋楼的某方位」
        // （秋实城东南、2 号楼西、杏林3栋北…），彼此隔着一两栋楼，
        // 180m 的鼓出量会让弧从校园正中兜过去，横穿整片建筑群。
        //
        // 压到段长的 18%、上限 60m：弧只做轻微避让，主体贴近两点连线，
        // 看起来像绕开一个花坛而不是从教学楼中间穿过去。
        // 想更直就设 PACE_BULGE_MAX=0（配置 run.bulge_max）；范围在加载时校验。
        let bulge_max = crate::config::global().run.bulge_max;
        let bulge = (d * 0.18).clamp(8.0, bulge_max.max(8.0));
        // 鼓向：朝围栏中心那一侧，别跑到围栏外面
        let cx = fence.iter().map(|p| p.0).sum::<f64>() / fence.len() as f64;
        let cy = fence.iter().map(|p| p.1).sum::<f64>() / fence.len() as f64;
        let mid = (f64::midpoint(a.0, b.0), f64::midpoint(a.1, b.1));
        let to_center = (cx - mid.0, cy - mid.1);
        let seg = (b.0 - a.0, b.1 - a.1);
        let mlat = m_per_deg_lat(a.0).max(1.0);
        let mlng = m_per_deg_lng(a.0).max(1.0);
        let cross = seg.0 * to_center.1 - seg.1 * to_center.0;
        let sign = if cross > 0.0 { 1.0 } else { -1.0 };
        // 段法向（米制），再乘上鼓出量和方向
        let (sy, sx) = (seg.0 * mlat, seg.1 * mlng);
        let slen = (sy * sy + sx * sx).sqrt().max(1e-9);
        let (ny, nx) = (-sx / slen * sign, sy / slen * sign);

        // 二次贝塞尔：控制点在弧顶
        let ctrl = (mid.0 + ny * bulge / mlat, mid.1 + nx * bulge / mlng);
        // 避让：这一段弧不能从「还没轮到」的点位旁边擦过去。
        //
        // 真实打卡点里 P1 和 P4 只隔 106m，第一段弧鼓出来就会从 P4 边上过，
        // 服务端按「按顺序通过所有点位」判定时会认为 P4 提前通过了，
        // 后面的顺序全乱。检测到就反向弯曲（换另一侧），仍冲突就压平。
        // 「后续点位」= 闭环里排在它后面的点；末尾那个重复的起点不算
        // （否则第一段弧会被迫绕开起点自己）。
        let later: Vec<(f64, f64)> = if i + 2 < closed.len() - 1 {
            closed[i + 2..closed.len() - 1].to_vec()
        } else {
            Vec::new()
        };
        let grazes = |c: (f64, f64)| -> bool {
            // 沿曲线采样看有没有蹭到后续点位
            for k in 1..12 {
                let t = f64::from(k) / 12.0;
                let u = 1.0 - t;
                let q = (
                    u * u * a.0 + 2.0 * u * t * c.0 + t * t * b.0,
                    u * u * a.1 + 2.0 * u * t * c.1 + t * t * b.1,
                );
                if later.iter().any(|m| distance(q, *m) < 30.0) {
                    return true;
                }
            }
            false
        };
        let mut ctrl = ctrl;
        if grazes(ctrl) {
            // 换到另一侧
            let alt = (mid.0 - ny * bulge / mlat, mid.1 - nx * bulge / mlng);
            ctrl = if grazes(alt) {
                // 两侧都蹭到，压平成直线
                mid
            } else {
                alt
            };
        }
        let steps = ((d / 8.0) as usize).clamp(8, 400);
        // 随机偏摆：调制的是**控制点相对中点的偏移量**，不是绝对坐标。
        //
        // 原来写成 `u²a + 2ut·wob·ctrl + t²b`——wob 乘在绝对坐标上，
        // 三个系数之和变成 u² + 2ut·wob + t²，t=0.5、wob=1.25 时是 1.1245，
        // 整个点被放大 12%。对 47.386° 的纬度就是 +5.9°，一步飘到 53°N。
        // 实测最终生成 7216 公里、49°N/129°E 的鬼轨迹。
        //
        // 正确做法：wob 只作用于 ctrl - mid，系数和恒为 1。
        let wob = 0.75 + (next() % 500) as f64 / 1000.0;
        let ctrl_lat = mid.0 + (ctrl.0 - mid.0) * wob;
        let ctrl_lng = mid.1 + (ctrl.1 - mid.1) * wob;
        for k in 1..=steps {
            let t = k as f64 / steps as f64;
            let u = 1.0 - t;
            let mut p = (
                u * u * a.0 + 2.0 * u * t * ctrl_lat + t * t * b.0,
                u * u * a.1 + 2.0 * u * t * ctrl_lng + t * t * b.1,
            );
            // 逐点避让后续打卡点。
            //
            // 上面那个 grazes() 只看 11 个采样点上的**未调制**控制点，而
            // 实际曲线被 wob 乘过（0.75~1.25），两者不是同一条线；压平
            // 成直线的兜底路径更是完全不查。结果就是某些段擦着后续点位
            // 过去，服务端按「按顺序通过所有点位」判定时认为那个点位提前
            // 通过了，顺序全乱——而日志里点位距离全是 0.1m、detect 满分区
            // 100%，看上去毫无问题。
            //
            // 改成逐点处理：每个生成出来的点，只要落在任一后续点位的
            // 安全半径内就沿径向推出去。形状会多出一处绕行，但那是真实
            // 跑者也会做的避让，比顺序判错好。
            for m in &later {
                let dd = distance(p, *m);
                if dd < 28.0 && dd > 1e-6 {
                    let scale = 28.0 / dd;
                    p.0 = m.0 + (p.0 - m.0) * scale;
                    p.1 = m.1 + (p.1 - m.1) * scale;
                }
            }
            points.push(p);
        }
        // 末端精确落在点位上
        if let Some(last) = points.last_mut() {
            *last = b;
        }
    }

    // 里程还不够：**绕这个闭环跑圈**补足。
    //
    // 原来是「在最后一点附近绕半径 45~85m 的小圈」。实测（2026-11-27，3km 目标、
    // 学校围栏 497×472m）：串完 5 个打卡点只有约 0.5km，剩下的 2.5km 全是小圈
    // 补的 —— 地图上是一团乱圈，绕行倍率 15.8×、转角 >25° 有 27 处。
    //
    // 真人跑完打卡点之后是**继续绕场地跑圈**：这里就绕着闭环跑，每圈按同样的
    // 顺序再过一遍这些点（顺序闸只看首次经过）。
    let mut total = path_len(&points);
    let mut guard = 0;
    // 总长一旦超过目标的 3 倍就停，防止补里程循环失控
    let hard_cap = want_m * 3.0 + 1000.0;
    // 补到「目标 - 容差」就收工。服务端只看点位顺序和最低里程，差 300 m 照收。
    let stop_at = (want_m - super::geo::length_tolerance(want_m)).max(want_m * 0.7);
    let lap_pts = points.clone();
    let lap_len = path_len(&lap_pts);
    if lap_len >= 20.0 {
        let cx = lap_pts.iter().map(|p| p.0).sum::<f64>() / lap_pts.len() as f64;
        let cy = lap_pts.iter().map(|p| p.1).sum::<f64>() / lap_pts.len() as f64;
        let mlat = m_per_deg_lat(cx).max(1.0);
        let mlng = m_per_deg_lng(cy).max(1.0);
        let mut lap = 0usize;
        while total < stop_at && guard < 200 && total < hard_cap {
            guard += 1;
            // 圈与圈之间横向挪几米（真人换道），免得完全重合。
            let off = (lap % 2) as f64 * 3.0;
            for &q in &lap_pts {
                let p = if off > 0.0 {
                    let dx = (q.0 - cx) / mlat;
                    let dy = (q.1 - cy) / mlng;
                    let d = (dx * dx + dy * dy).sqrt().max(1e-9);
                    (q.0 + (dx / d) * off / mlat, q.1 + (dy / d) * off / mlng)
                } else {
                    q
                };
                if !contains(fence, p.0, p.1) {
                    continue;
                }
                total += distance(*points.last().unwrap(), p);
                points.push(p);
                if total >= stop_at {
                    break;
                }
            }
            lap += 1;
        }
    }

    let length_m = path_len(&points);
    if crate::config::global().run.debug_order {
        eprintln!("[debug] 路线点数 {} 长 {:.0}m", points.len(), length_m);
        for (i, m) in must.iter().enumerate() {
            let hits: Vec<usize> = points
                .iter()
                .enumerate()
                .filter(|(_, p)| distance(**p, *m) < 5.0)
                .map(|(j, _)| j)
                .collect();
            eprintln!(
                "[debug] 打卡点{}: 命中下标 {:?}",
                i,
                &hits[..hits.len().min(8)]
            );
        }
    }
    Ok(FenceRoute {
        points,
        length_m,
        lines: must.len(),
    })
}

/// 把必经点「钉」进折线：找路径上离它最近的一段，用 A → m → B 替换 A → B。
///
/// 光靠重采样后吸附不行——吸附只能在已有采样点里挑一个最近的，采样间距 5m
/// 时最大偏差 2.5m，而服务端判定是「轨迹点离打卡点 ≤0.5m」。必须让路径真的
/// 从点位上穿过去。
#[must_use]
pub fn pin_checkpoints(path: &[(f64, f64)], must: &[(f64, f64)]) -> Vec<(f64, f64)> {
    if path.len() < 2 || must.is_empty() {
        return path.to_vec();
    }
    let mut out = path.to_vec();

    for &m in must {
        // 找最近的线段
        let (best_i, _) = nearest_segment(&out, 0, m);
        // 插在最近的段中间
        out.insert(best_i + 1, m);
    }
    out
}

/// 首个「自然命中」半径（米）。
///
/// 路线本来就是逐段穿过 `must` 串出来的，摆动（±6m）加重采样网格（半个
/// 步长 ≈2.5m）之后，真正的第一次经过仍落在点位 ~10m 内。按序回钉要找的
/// 是这次经过，而不是整条路线里离点位最近的那个顶点。
///
/// 踩过的坑：闭环路线（起点 → 各点 → 回起点）的收尾段偶尔会从靠前点位
/// 旁边擦过，加上摆动后比真正的第一次经过更近一两米（由 seed 决定）。
/// 旧实现按「全局最近」挑顶点，把 #2 钉到了收尾段（下标 396/404），
/// 之后 #3~#5 只能在剩余 7 个顶点里找，被 `nudge_to` 拽出 36~86m 的
/// 直线——地图上就是偶现的几条横跨校园的尖刺。
pub const PIN_FIRST_PASS_M: f64 = 12.0;

/// 有序回钉：按 `must` 的数组次序，依次只在上一个钉子的**之后**找最近段。
///
/// 无序遍历是所有点位各自找全程最近的那一段，于是「去 #2 的路上擦过 #4」
/// 会被优先钉在擦过的地方，#4 的首过索引就跑到 #2 前面——服务端按数组
/// 顺序判「按顺序通过所有点位」，直接失败（实测 5 个点位首过 1→4→3→2）。
///
/// 找的是 `from` 之后**第一次进入** [`PIN_FIRST_PASS_M`] 的顶点；没有自然
/// 命中才退回全程最近顶点并把距离报给调用方（距离过大说明这条路线在该
/// 次序下压根走不到那个点，调用方应当报警，而不是偷偷拉一条长直线）。
///
/// 返回 (路径, 每个点位钉上去时距路径的距离)。
#[must_use]
pub fn pin_checkpoints_in_order(
    path: &[(f64, f64)],
    must: &[(f64, f64)],
    snap_m: Option<f64>,
) -> (Vec<(f64, f64)>, Vec<f64>) {
    if path.len() < 2 || must.is_empty() {
        return (path.to_vec(), Vec::new());
    }
    let mut out = path.to_vec();
    let mut from = 0usize;
    let mut dists = Vec::with_capacity(must.len());
    for &m in must {
        // 找**顶点**里离它最近的那个（只找 `from` 之后的，保证次序单调）。
        //
        // 原来这里是「找最近的线段 → 把点位插进去」。路径本来就从点位上
        // 穿过时，插入等于**复制一个顶点**：相邻两点重合 ⇒ 那一处的转角
        // 算出来是 180°。实测 5 个打卡点处各有一处 >130° 的尖刺
        // （最大 152°），地图上就是几个尖刺。
        //
        // 现在改成「把最近的顶点挪到点位上，邻域按 1/(k+1) 跟着挪」：
        // 路径照样精确经过点位，但没有重复顶点，位移摊在 5 个点上就是
        // 一段平缓的弯。
        let start = from.min(out.len().saturating_sub(1));
        // 先找「第一次自然经过」：从 `start` 起第一段连续落在自然命中半径内的
        // 顶点里**最接近点位**的那个。收尾段可能更贴近靠前的点位，不能拿全局
        // 最近来定次序；也不能只取刚跨进半径的第一个顶点——那比点位早 10m
        // （实测 #0 就在路上却被记成 10m 并把前一个顶点拖过去，还多出 10m 位移）。
        let mut first_pass: Option<(usize, f64)> = None;
        let mut in_run = false;
        for (i, p) in out.iter().enumerate().skip(start) {
            let d = crate::track::geo::distance(*p, m);
            if d <= PIN_FIRST_PASS_M {
                in_run = true;
                if first_pass.is_none_or(|(_, bd)| d < bd) {
                    first_pass = Some((i, d));
                }
            } else if in_run {
                break;
            }
        }
        let (bi, bd) = if let Some(hit) = first_pass {
            hit
        } else {
            let mut bi = start;
            let mut bd = f64::MAX;
            for (i, p) in out.iter().enumerate().skip(start) {
                let d = crate::track::geo::distance(*p, m);
                if d < bd {
                    bd = d;
                    bi = i;
                }
            }
            (bi, bd)
        };
        // 只有「点离路线足够近」才拽：`snap_m` 是调用方给的吸附上限
        // （实测口径 15m，容差到 30m 才报警）。超过上限还硬拽，等于在
        // 200m 外拉一条长直线把点位「钉」进去——地图上一眼假，服务端的
        // 「相邻点跳变」也拦。钉不上就保留原样，距离由 `dists` 交调用方
        // 如实报出来。
        let within_snap = snap_m.is_none_or(|limit| bd <= limit);
        if bd > 1e-3 && within_snap {
            crate::track::geo::nudge_to(&mut out, bi, m, 2);
        }
        // 下一段从刚钉进去的点开始找：这样后面的点只可能钉得更晚
        from = bi.saturating_add(1);
        dists.push(bd);
    }
    (out, dists)
}

/// `from` 之后（含）最近的线段的 (下标, 距离)。
fn nearest_segment(path: &[(f64, f64)], from: usize, m: (f64, f64)) -> (usize, f64) {
    let mut best_i = from;
    let mut best_d = f64::MAX;
    for i in from..path.len().saturating_sub(1) {
        let (a, b) = (path[i], path[i + 1]);
        // 点到线段的距离
        let ay = (a.0 - m.0) * m_per_deg_lat(m.0);
        let ax = (a.1 - m.1) * m_per_deg_lng(m.0);
        let by = (b.0 - m.0) * m_per_deg_lat(m.0);
        let bx = (b.1 - m.1) * m_per_deg_lng(m.0);
        let (vy, vx) = (by - ay, bx - ax);
        let len2 = vy * vy + vx * vx;
        let t = if len2 < 1e-12 {
            0.0
        } else {
            (-(ay * vy + ax * vx) / len2).clamp(0.0, 1.0)
        };
        let py = ay + vy * t;
        let px = ax + vx * t;
        let d = (py * py + px * px).sqrt();
        if d < best_d {
            best_d = d;
            best_i = i;
        }
    }
    (best_i, best_d)
}

/// 把路径重采样成等间距点，并把必经打卡点插进去。
///
/// 打卡点不在路径上时，就近找路径上最近的位置替换——服务端只认「轨迹经过点位
/// 附近」，不要求精确重合。
#[must_use]
pub fn resample_with_checkpoints(
    path: &[(f64, f64)],
    step_m: f64,
    must: &[(f64, f64)],
    snap_m: f64,
) -> Vec<(f64, f64)> {
    let mut out = resample_plain(path, step_m);
    // 打卡点最后钉一次：前面的倒圆和摆动会把它们推走，
    // 光靠 snap 只要超过 snap_m 就吸附不上。
    if !must.is_empty() {
        // 无序版本不报距离；吸附上限靠标记点的「点是否真在路上」保证，
        // 这里只在明显过远时不动（由有序版本负责上报）。
        let (pinned, _) = pin_checkpoints_in_order(&out, must, Some(snap_m));
        out = pinned;
    }
    out
}

/// 同 `resample_with_checkpoints`，但打卡点按数组次序回钉（服务端下发点位用这个）。
///
/// 返回 (重采样结果, 每个点位回钉时距路径的距离)。
#[must_use]
pub fn resample_with_checkpoints_in_order(
    path: &[(f64, f64)],
    step_m: f64,
    must: &[(f64, f64)],
    snap_m: f64,
) -> (Vec<(f64, f64)>, Vec<f64>) {
    let out = resample_plain(path, step_m);
    if must.is_empty() {
        return (out, Vec::new());
    }
    pin_checkpoints_in_order(&out, must, Some(snap_m))
}

/// 只做等距重采样，不钉打卡点。
fn resample_plain(path: &[(f64, f64)], step_m: f64) -> Vec<(f64, f64)> {
    if path.len() < 2 || step_m <= 0.0 {
        return path.to_vec();
    }

    // 沿路径等距采样。
    //
    // 之前的写法用 `t = step_m - carry` 做段内偏移，但 carry 会累积成
    // 「整段长度」而不是「不到一步的余量」，下一段起步就变成负数，
    // while 循环把整段反复插点——一条 2km 的路径能采样出 73 万个点。
    let mut out = vec![path[0]];
    let mut carry = 0.0; // 距离下一个采样点还差多少
    for w in path.windows(2) {
        let d = distance(w[0], w[1]);
        if d < 1e-9 {
            continue;
        }
        // 段起点已经在上一次（或初始点）压进去了，本段第一个采样位置是
        // 「还差多少凑够一步」之后的那个点。写成 pos = carry 会在 carry == 0
        // 时把段起点再插一遍，产生 0 间距的重复点。
        let mut pos = step_m - carry;
        while pos <= d {
            let t = pos / d;
            out.push((
                w[0].0 + (w[1].0 - w[0].0) * t,
                w[0].1 + (w[1].1 - w[0].1) * t,
            ));
            pos += step_m;
        }
        // 本段走完后离下一个采样点还差多少（落在 [0, step_m)）
        carry = d - (pos - step_m);
    }
    out
}

#[cfg(test)]
#[path = "fence_route_tests.rs"]
mod tests;

use super::*;
use crate::test_support::{TestDir, assert_isolated};

/// 瓦片冷却窗口：四个域名全挂后 10 分钟内直接快速失败。

#[test]
fn tile_cooldown_window() {
    let t = 1_790_000_000_000u64;
    assert!(!tile_cooling_at(t, 0));
    assert!(tile_cooling_at(t, t - 1_000));
    assert!(tile_cooling_at(t, t - (TILE_DOWN_COOLDOWN_MS - 1)));
    assert!(!tile_cooling_at(t, t - TILE_DOWN_COOLDOWN_MS));
}

/// 护栏：瓦片缓存目录的注入版**绝不能**落到真实 `$HOME/.pace-forge/tiles`。
///
/// 模式与 `session::tests::test_data_dir_is_isolated_from_real_home` 一致。
/// 谁哪天把 `tile_path_in` 改回 `cache_dir()`，这条立刻炸。
#[test]
fn tile_cache_dir_is_isolated_from_real_home() {
    let t = TestDir::new("tiles-isolated");
    let injected = cache_dir_in(t.home());
    assert_isolated(&injected, "瓦片缓存目录");
    assert_ne!(
        injected,
        cache_dir_in(&crate::test_support::real_home()),
        "注入路径不能等于生产路径"
    );
    assert_eq!(injected.file_name().unwrap(), "tiles");
    assert_eq!(
        injected.parent().unwrap().file_name().unwrap(),
        ".pace-forge"
    );
}

/// 瓦片文件名布局不能变（`<base>/.pace-forge/tiles/<z>_<x>_<y>.png`），
/// 否则老机器上的缓存全部失效、整片区域要重新拉一遍瓦片。
#[test]
fn tile_path_layout_is_stable_and_injected() {
    let t = TestDir::new("tiles-path");
    let p = tile_path_in(t.home(), 123, 456);
    assert!(p.starts_with(t.data()), "瓦片必须落在注入的数据目录下");
    assert_eq!(
        p.file_name().unwrap().to_string_lossy(),
        format!("{ZOOM}_123_456.png")
    );
    assert!(!t.data().exists(), "只算路径不该创建目录");
}

/// 空白瓦片是合法结果：高德在没有道路渲染的区域回 ~179B 的纯色 PNG。
/// 「长度小 = 失败」的判据会把整片区域判失败并进冷却（#2 实测），
/// 所以判据必须是「能不能解码」。
#[test]
fn tiny_blank_png_is_a_valid_tile() {
    // 1×1 白色 PNG（比阈值 512B 小得多）
    const BLANK: &[u8] = &[
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90,
        0x77, 0x53, 0xDE, 0x00, 0x00, 0x00, 0x0C, 0x49, 0x44, 0x41, 0x54, 0x08, 0xD7, 0x63, 0xF8,
        0xCF, 0xC0, 0x00, 0x00, 0x03, 0x01, 0x01, 0x00, 0x18, 0xDD, 0x8D, 0xB0, 0x00, 0x00, 0x00,
        0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
    ];
    assert!(BLANK.len() < 512, "样例本身要小于旧阈值");
    assert!(
        image::load_from_memory(BLANK).is_ok(),
        "空白图必须能被解码，否则新判据会把正常响应判成失败"
    );
    // 反过来：同样小的垃圾字节不能当成功
    assert!(image::load_from_memory(&[0u8; 179]).is_err());
}

/// 缓存里那份超过 512B 但解码失败的坏瓦片，必须删掉而不是留下毒化缓存：
/// 旧实现解码报错后原样保留文件，下次请求还会读到同一份坏字节。
#[test]
fn corrupt_cached_tile_is_deleted() {
    let t = TestDir::new("tile-corrupt");
    let path = tile_path_in(t.home(), 7, 9);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, vec![0xab_u8; 1024]).unwrap();
    assert!(path.exists());

    let err = fetch_tile_in(t.home(), 7, 9).expect_err("坏瓦片必须解码失败");
    assert!(err.to_string().contains("解码失败"), "错误信息: {err}");
    assert!(!path.exists(), "解码失败的坏文件应被删除，不能留在缓存里");
}

#[test]
fn mercator_roundtrip() {
    // 已知点：天安门 GCJ-02
    let (lat, lng) = (39.9087, 116.3975);
    let (tx, ty) = lnglat_to_tile(lat, lng);
    let n = f64::from(1u32 << ZOOM);
    let back_lng = tx / n * 360.0 - 180.0;
    let back_lat = (std::f64::consts::PI * (1.0 - 2.0 * ty / n))
        .sinh()
        .atan()
        .to_degrees();
    assert!((back_lat - lat).abs() < 1e-9, "纬度回环误差过大");
    assert!((back_lng - lng).abs() < 1e-9, "经度回环误差过大");
}

#[test]
fn road_pixel_detection() {
    // 纯白 = 路
    assert!(is_road(&[255, 255, 255]));
    assert!(is_road(&[250, 250, 250]));
    // 高德浅灰底 (240) 不是路——这一条是整条链能不能用的关键
    assert!(!is_road(&[240, 240, 240]));
    assert!(!is_road(&[239, 239, 239]));
    // 有色偏的不是路（绿地、水面、黄色主干道）
    assert!(!is_road(&[252, 250, 240]));
}

#[test]
fn thinning_keeps_skeleton_thin() {
    // 3px 宽的横条，细化后应只剩 1px 高
    let (w, h) = (40usize, 10usize);
    let mut bits = vec![false; w * h];
    for y in 4..7 {
        for x in 5..35 {
            bits[y * w + x] = true;
        }
    }
    let m = Mask {
        w,
        h,
        bits,
        geo: GeoRef { tx0: 0, ty0: 0 },
    };
    let sk = thin(&m);
    for x in 8..32 {
        let col: Vec<bool> = (0..h).map(|y| sk[y * w + x]).collect();
        let n = col.iter().filter(|v| **v).count();
        assert!(n <= 1, "第 {x} 列还有 {n} 个像素，没细化干净");
    }
}

#[test]
fn close_gaps_bridges_small_holes() {
    // 一条被 2px 缺口断开的线，闭运算后应连上
    let (w, h) = (30usize, 3usize);
    let mut bits = vec![false; w * h];
    for x in 2..12 {
        bits[w + x] = true;
    }
    for x in 15..28 {
        bits[w + x] = true;
    }
    let mut m = Mask {
        w,
        h,
        bits,
        geo: GeoRef { tx0: 0, ty0: 0 },
    };
    close_gaps(&mut m, 2);
    let covered = (12..15).any(|x| m.at(x, 1));
    assert!(covered, "缺口没被闭运算接上");
}

// ---- merged from former `mod live_tests` ----

/// 闭环段不能原路折返，也不能提前穿过后面的打卡点。
/// 用固定坐标离线跑，不依赖打卡点接口（那个 5 分钟限 3 次）。
///   cargo test --lib closing_leg -- --ignored --nocapture
#[test]
#[ignore]
fn live_closing_leg_not_backtracking() {
    let must = vec![
        (47.385_626, 103.955_836),
        (47.385_718, 103.956_956),
        (47.386_375, 103.958_661),
        (47.386_792, 103.959_479),
        (47.387_745, 103.959_490),
    ];
    let net = fetch_roadnet((47.379, 103.950, 47.390, 103.964)).expect("瓦片路网");
    let g = build_graph(&net, 25.0);
    let path = route_through(&g, &must, 2000.0).expect("规划");
    // route_through 返回的就是坐标序列
    let pts: Vec<(f64, f64)> = path;
    let len: f64 = pts
        .windows(2)
        .map(|w| crate::track::geo::distance(w[0], w[1]))
        .sum();

    // 穿墙检查：轨迹上每个点周围 6px 内必须能找到路面。
    let m = net.mask.as_ref().expect("瓦片来源应该有掩膜");
    let off = pts.iter().filter(|q| !m.near_road(q.0, q.1, 6)).count();
    println!("[closing] 不在路面上的点 {off}/{}", pts.len());
    assert!(
        off as f64 / (pts.len() as f64) < 0.05,
        "轨迹有 {off} 个点不在路面上，可能穿墙"
    );

    let mut idx = Vec::new();
    for p in &must {
        idx.push(
            pts.iter()
                .position(|q| crate::track::geo::distance(*q, *p) < 12.0)
                .unwrap_or(usize::MAX),
        );
    }
    println!("[closing] 里程 {len:.0}m / {} 点", pts.len());
    println!("[closing] 首次经过 {idx:?}");
    assert!(idx.windows(2).all(|w| w[0] < w[1]), "点位顺序错乱：{idx:?}");

    let s = 10.0 / 111_320.0;
    let mut hit = std::collections::HashMap::new();
    for p in &pts {
        let so = 10.0 / (111_320.0 * p.0.to_radians().cos());
        let k = ((p.0 / s).round() as i64, (p.1 / so).round() as i64);
        *hit.entry(k).or_insert(0) += 1;
    }
    let vis: i64 = hit.values().sum();
    let rep: i64 = hit.values().map(|v| (v - 1).max(0)).sum();
    println!(
        "[closing] 格子 {} / 重复 {:.1}%",
        hit.len(),
        rep as f64 / vis as f64 * 100.0
    );
    // 50% 是这套坐标系下的现实上限：5 个点跨度 500m、路网从终点算最远
    // 1055m，跑 2000m 必然有一段折返。改造前这里是 65%。
    // 加了「段间连边必须贴着路面」的校验后路网收窄（覆盖格子 232→203），
    // 重复率从 37.8% 回到 45.1%——这是拿一点点重复换不穿墙，划算。
    assert!(rep as f64 / (vis as f64) < 0.50, "重复率过高");
}

/// 死胡同折返那段路也要计里程：返回路径的几何长度不能明显超过目标。
///
/// 构造一个邻居全指向同一条边的节点（等价于并行边/自环出现时的「无路可出」），
/// 强制走到折返分支。修复前折返距离恒为 0，`total` 只算去程，同样 50m 的目标
/// 会走出 ~105m。
#[test]
fn dead_end_backtrack_counts_return_distance() {
    use crate::track::geo::distance;
    let a = (31.2304, 101.4737);
    let b = (31.2304, 101.4737 + 0.0001);
    let w = distance(a, b);
    let mut g = RoadGraph {
        nodes: vec![a, b],
        adj: vec![vec![(1, w, 0)], vec![(0, w, 0), (0, w, 0)]],
        edge_used: vec![false],
    };
    let path = walk_graph(&mut g, a, &[], 50.0, 1).unwrap();
    let geo: f64 = path.windows(2).map(|p| distance(p[0], p[1])).sum();
    assert!(
        geo <= 50.0 + w + 0.5,
        "折返里程没计入：目标 50m，轨迹 {geo:.1}m"
    );
}

/// 真实拉取 + 图游走。跑法：
///   cargo test --lib tileroad::live -- --ignored --nocapture
#[test]
#[ignore]
fn live_campus_roadnet() {
    // 某校园围栏范围（合成）（BD-09）
    let bbox = (47.3796, 103.9514, 47.3888, 103.9631);
    let t0 = std::time::Instant::now();
    let net = fetch_roadnet(bbox).expect("拉取失败");
    println!("{}  ({:.1}s)", net.source, t0.elapsed().as_secs_f64());
    assert!(net.segments.len() > 20, "线段太少，路网没提出来");

    // 服务端真实下发的 5 个打卡点（BD-09）
    let cps = [
        (47.385_626, 103.955_836),
        (47.385_718, 103.956_956),
        (47.386_375, 103.958_661),
        (47.386_792, 103.959_479),
        (47.387_745, 103.959_490),
    ];

    // 每个点都得离路网够近，否则图上根本走不到
    for (i, cp) in cps.iter().enumerate() {
        let mut best = f64::INFINITY;
        for sg in &net.segments {
            for p in &sg.points {
                let d = crate::track::geo::distance(*cp, *p);
                if d < best {
                    best = d;
                }
            }
        }
        println!("  打卡点 #{} 距路网 {:.1} m", i + 1, best);
        assert!(best < 40.0, "打卡点 #{} 离路网 {best:.0}m，走不到", i + 1);
    }

    let mut g = build_graph(&net, 25.0);
    println!("图：{} 节点 / {} 边", g.nodes.len(), g.edge_used.len());
    let path = walk_graph(&mut g, cps[0], &cps, 2000.0, 20_261_112).expect("图游走失败");
    let len: f64 = path
        .windows(2)
        .map(|w| crate::track::geo::distance(w[0], w[1]))
        .sum();
    println!("游走 {} 点 / {:.0} m", path.len(), len);

    let mut hit = 0;
    for (i, cp) in cps.iter().enumerate() {
        let d = path
            .iter()
            .map(|p| crate::track::geo::distance(*p, *cp))
            .fold(f64::INFINITY, f64::min);
        let ok = d < 15.0;
        println!(
            "  打卡点 #{} 最近 {:.1} m {}",
            i + 1,
            d,
            if ok { "✓" } else { "✗" }
        );
        if ok {
            hit += 1;
        }
    }
    assert_eq!(hit, 5, "只跑到 {hit}/5 个打卡点");
}

/// 磨圆前后的转角分布对比，并导出图像供人工核对。
#[test]
#[ignore]
fn live_soften_shape() {
    let bbox = (47.3796, 103.9514, 47.3888, 103.9631);
    let net = fetch_roadnet(bbox).expect("拉取失败");
    let cps = [
        (47.385_626, 103.955_836),
        (47.385_718, 103.956_956),
        (47.386_375, 103.958_661),
        (47.386_792, 103.959_479),
        (47.387_745, 103.959_490),
    ];
    let g = build_graph(&net, 25.0);
    let raw = route_through(&g, &cps, 2000.0).expect("连点失败");

    let stat = |name: &str, pts: &[(f64, f64)]| {
        let mut t: Vec<f64> = Vec::new();
        for i in 1..pts.len() - 1 {
            let b = |a: (f64, f64), c: (f64, f64)| {
                let ml = 111_320.0;
                let mlng = ml * a.0.to_radians().cos();
                ((c.0 - a.0) * ml).atan2((c.1 - a.1) * mlng).to_degrees()
            };
            let mut d = b(pts[i], pts[i + 1]) - b(pts[i - 1], pts[i]);
            while d > 180.0 {
                d -= 360.0;
            }
            while d < -180.0 {
                d += 360.0;
            }
            t.push(d.abs());
        }
        t.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let pct = |q: f64| t[((t.len() as f64 - 1.0) * q) as usize];
        let len: f64 = pts
            .windows(2)
            .map(|w| crate::track::geo::distance(w[0], w[1]))
            .sum();
        println!(
            "{name}: {} 点 / {:.0}m | 中位 {:.1}° p90 {:.1}° p99 {:.1}° 最大 {:.1}°",
            pts.len(),
            len,
            pct(0.5),
            pct(0.9),
            pct(0.99),
            t[t.len() - 1]
        );
    };
    stat("原始骨架 ", &raw);
    let soft = soften(&raw, 3, 1.2, 20_261_112);
    stat("磨圆+摆动", &soft);

    // 打卡点必须还在附近
    for (i, cp) in cps.iter().enumerate() {
        let d = soft
            .iter()
            .map(|p| crate::track::geo::distance(*p, *cp))
            .fold(f64::INFINITY, f64::min);
        println!("  打卡点 #{} 最近 {:.1} m", i + 1, d);
    }

    // 导出坐标给外部画图
    let dump = |pts: &[(f64, f64)]| -> String {
        pts.iter()
            .map(|p| format!("{:.7},{:.7}", p.0, p.1))
            .collect::<Vec<_>>()
            .join(";")
    };
    let _ = std::fs::write("/tmp/shape_raw.txt", dump(&raw));
    let _ = std::fs::write("/tmp/shape_soft.txt", dump(&soft));
    println!("已导出 /tmp/shape_raw.txt 与 /tmp/shape_soft.txt");
}

impl Mask {
    #[inline]
    fn at(&self, x: usize, y: usize) -> bool {
        self.bits[y * self.w + x]
    }
}

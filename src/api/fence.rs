#![allow(
    clippy::assert_is_empty,
    reason = "断言统一写成 assert_eq! 形态，与相邻的长度断言保持一致"
)]
#![allow(
    clippy::cast_precision_loss,
    reason = "整数转浮点是距离、像素与计数口径，值域远小于 2^53"
)]
#![allow(
    clippy::doc_markdown,
    reason = "文档里这些是专有名词和路径，加反引号会把正文切碎"
)]
#![allow(
    clippy::map_unwrap_or,
    reason = "unwrap_or 与 map_or 的求值时机在这里有语义差别"
)]
#![allow(
    clippy::redundant_closure_for_method_calls,
    reason = "闭包写法与相邻的 map 链一致，换成方法引用会让类型推断更绕"
)]

//! 电子围栏：`POST /api/v1/getGeoFenceForRun`。
//!
//! 返回 `data.geoFences[]`，每个围栏是一圈 BD-09 坐标点。学校通常返回多个
//! 围栏（多校区 / 校内分区）。
//!
//! **踩过的坑**：早期实现把所有围栏取并集去裁剪路网，却拿第一个围栏的 id 当
//! `runAreaId`。结果路网横跨两个校区，提交的区域 id 又不是锚点所在的那个，
//! 规划出来的路线整体落在错误校区——打卡点全都 miss。
//!
//! 正确做法：先判断锚点落在哪个围栏里，只用命中的围栏。

use serde_json::{Value, json};

use super::client::{Client, expect_ok};
use super::coord::bd09_to_gcj02;
use super::policy::point_xy;
use crate::crypto::consts::hosts;
use crate::error::{Error, ErrorKind};

/// 围栏接口路径。
pub const FENCE_PATH: &str = "/api/v1/getGeoFenceForRun";

/// 围栏里下发的必经打卡点。
///
/// 有的学校**只**在围栏响应里下发必经点，点位接口返回空数组——这时如果
/// 只看点位接口，就会得到「这个学校没有打卡点」的错误结论。字段与服务端
/// 原始 `passPoints[]` 对齐，提交时要原样回显。
#[derive(Debug, Clone, PartialEq)]
pub struct PassPoint {
    /// BD-09。
    pub lat: f64,
    /// BD-09 经度。
    pub lon: f64,
    /// GCJ-02（有的响应只给这一套）。
    pub glat: f64,
    /// GCJ-02 经度。
    pub glon: f64,
    /// 服务端下发的是否固定点标记：`1` 是。
    pub is_fixed: i64,
    /// 点名，仅展示。
    pub point_name: String,
}

/// 单个围栏。
#[derive(Debug, Clone)]
pub struct Fence {
    /// 服务端 id，`runAreaId` 通常取这个值。
    pub id: Option<i64>,
    /// 围栏名（通常是校区名）。
    pub name: String,
    /// 闭合环，(lat, lon)，BD-09。
    pub ring: Vec<(f64, f64)>,
    /// 围栏下发的必经点（可能为空）。
    pub pass_points: Vec<PassPoint>,
}

/// 解析 `passPoints[]`。
///
/// 宽容处理：坐标可能在 `lat/lon`（BD-09）或 `glat/glon`（GCJ-02），也可能
/// 两者都有但其中一套是 0。只有两套都拿不到的条目才丢弃。
#[must_use]
pub fn parse_pass_points(v: &Value) -> Vec<PassPoint> {
    let arr = match v.get("passPoints") {
        Some(Value::Array(a)) => a.clone(),
        Some(Value::String(text)) => serde_json::from_str(text).unwrap_or_default(),
        _ => return Vec::new(),
    };
    arr.iter()
        .filter_map(|p| {
            let num = |k: &str| p.get(k).and_then(serde_json::Value::as_f64);
            let (mut lat, mut lon) = (num("lat").unwrap_or(0.0), num("lon").unwrap_or(0.0));
            let (glat, glon) = (num("glat").unwrap_or(0.0), num("glon").unwrap_or(0.0));
            // 只有 GCJ 坐标时反推 BD-09，交给 coord 统一处理
            if (lat == 0.0 || lon == 0.0) && glat != 0.0 && glon != 0.0 {
                let (a, b) = super::coord::gcj02_to_bd09(glat, glon);
                lat = a;
                lon = b;
            }
            if lat == 0.0 && lon == 0.0 {
                return None;
            }
            Some(PassPoint {
                lat,
                lon,
                glat,
                glon,
                // 缺失按 0（普通点）：与 `flow::dry_run` 那份同源同默认值，
                // 否则同一次规划里「Web 点位列表」和「提交报文」会对同一批点
                // 给出不同的 isFixed。
                is_fixed: p.get("isFixed").and_then(value_as_i64).unwrap_or(0),
                point_name: p
                    .get("pointName")
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .to_string(),
            })
        })
        .collect()
}

/// `pass_point_items` 的返回：原始对象 + BD-09 坐标 + GCJ-02 坐标。
pub type PassPointItems = (Vec<Value>, Vec<(f64, f64)>, Vec<(f64, f64)>);

/// 把必经点转成点位接口同形状的原始对象 + 两套坐标。
///
/// 返回 `(items, bd_coords, gcj_coords)`：`items` 可直接进 `fixed_point_json`，
/// 两套坐标给规划器用（路网是 WGS84→BD09，展示层是 GCJ-02）。
#[must_use]
pub fn pass_point_items(points: &[PassPoint]) -> PassPointItems {
    let mut items = Vec::with_capacity(points.len());
    let mut bd = Vec::with_capacity(points.len());
    let mut gcj = Vec::with_capacity(points.len());
    for p in points {
        let (glat, glon) = if p.glat != 0.0 && p.glon != 0.0 {
            (p.glat, p.glon)
        } else {
            super::coord::bd09_to_gcj02(p.lat, p.lon)
        };
        items.push(json!({
            "lat": p.lat,
            "lon": p.lon,
            "glat": glat,
            "glon": glon,
            "isFixed": p.is_fixed,
            "pointName": p.point_name,
            "position": -1,
        }));
        bd.push((p.lat, p.lon));
        gcj.push((glat, glon));
    }
    (items, bd, gcj)
}

/// 按锚点选中校区后的结果。
#[derive(Debug, Clone)]
pub struct SelectedFence {
    /// 裁剪路网用的多边形（重叠围栏合并，避免把路网裁成互不相连的碎片）。
    pub polygons: Vec<Vec<(f64, f64)>>,
    /// 用于 `fixed_point_json` / OBS 的 `runAreaId`。
    pub run_area_id: i64,
    /// 选中围栏的服务端 id（取第一个）；服务端没给则为 `None`。
    pub fence_id: Option<i64>,
    /// 围栏名。
    pub name: String,
    /// 命中的围栏在原始列表里的下标。
    pub index: usize,
    /// 选中围栏下发的必经点（点位接口为空时的唯一来源）。
    pub pass_points: Vec<PassPoint>,
}

/// 选择结果 + 兜底信息。
#[derive(Debug, Clone)]
pub struct FencePick {
    /// 最终选中的围栏。
    pub selected: SelectedFence,
    /// 锚点不在任何围栏内，按最近围栏兜底。
    pub fallback: bool,
    /// 锚点到所选围栏的距离（米），仅 `fallback` 时有意义。
    pub distance_m: f64,
}

/// 拉取围栏列表。
///
/// 返回的每个 `Fence` 都已成环（ring >= 3 点）。服务端返回了围栏但解析不出
/// 边界时，这里返回 `Err` 并在消息里带上诊断——「没返回围栏」和「返回了
/// 但不成环」对用户是两种完全不同的处境，而前者那句提示只会让人反复重试。
///
/// **可能返回空数组**：`geoFences` 显式为 null（学校没配围栏）。调用方取
/// 中心点走 [`center_from_fences`] / [`fetch_center`]，别直接索引 `[0]`。
///
/// # Errors
///
/// 失败时返回 [`Error`]：`ErrorKind` 区分登录态、限频、网络、厂商拒绝、围栏几何
/// 与本机 IO，调用方按类别决定提示与是否重试。
pub fn fetch_fences(client: &Client) -> Result<Vec<Fence>, Error> {
    let raw = client.request(
        "POST",
        &format!("{}{}", hosts::RUN, FENCE_PATH),
        Some(&json!({ "geoFenceUpdateTime": 0 })),
    )?;
    let v = expect_ok(&raw)?;
    // `geoFences` 显式为 null：服务端**没有配置围栏**，不是解析失败。
    //
    // 这是一次真实的降级：service 端判定项里没有「围栏」这一条（reasonList
    // 只有点位/距离/时长/配速/步频），所以没围栏的学校照样能提交计分跑。
    // 早先把它和「解析不出边界」混成一类 Err，计分跑直接被拦在原地——
    // issue #34（ChenYuXinALL，v0.1.11）就是撞的这个。
    //
    // 返回空数组让上游走「未配置围栏」分支（日志会写明），而不是报错。
    if geo_fences_unconfigured(&v) {
        return Ok(Vec::new());
    }
    let fences = parse_fences(&v)?;
    if fences.is_empty() {
        return Err(ErrorKind::fence(format!(
            "服务端下发的围栏不成边界（{}）",
            fence_diag(&v)
        )));
    }
    Ok(fences)
}

/// 围栏质心。空列表返回可诊断的 `Err`，不再索引 `fs[0]`。
///
/// `fetch_fences` 在 `geoFences=null` 时返回空数组（issue #34），调用方
/// 直接取 `[0]` 会 panic（issue #36）。
///
/// # Errors
///
/// 失败时返回 [`Error`]：`ErrorKind` 区分登录态、限频、网络、厂商拒绝、围栏几何
/// 与本机 IO，调用方按类别决定提示与是否重试。
pub fn center_from_fences(fences: &[Fence]) -> Result<(f64, f64), Error> {
    let ring = match fences.first() {
        Some(f) if f.ring.len() >= 3 => &f.ring,
        _ => {
            return Err(ErrorKind::fence(
                "服务端未配置围栏（geoFences=null）：请同时设置 PACE_CENTER_LAT 和 PACE_CENTER_LNG 指定校区锚点"
                    .to_string(),
            ))
        }
    };
    let n = ring.len() as f64;
    let s = ring.iter().fold((0.0, 0.0), |a, q| (a.0 + q.0, a.1 + q.1));
    Ok((s.0 / n, s.1 / n))
}

/// 围栏锚点：配置 `run.center_lat` / `run.center_lng`（env
/// `PACE_CENTER_LAT` / `PACE_CENTER_LNG`）。成对校验在配置加载时完成，
/// 这里只负责照搬。
#[must_use]
pub fn env_anchor() -> Option<(f64, f64)> {
    let cfg = crate::config::global();
    Some((cfg.run.center_lat?, cfg.run.center_lng?))
}

/// 锚点优先，否则取围栏质心。
///
/// # Errors
///
/// 失败时返回 [`Error`]：`ErrorKind` 区分登录态、限频、网络、厂商拒绝、围栏几何
/// 与本机 IO，调用方按类别决定提示与是否重试。
pub fn choose_center(anchor: Option<(f64, f64)>, fences: &[Fence]) -> Result<(f64, f64), Error> {
    match anchor {
        Some(a) => Ok(a),
        None => center_from_fences(fences),
    }
}

/// CLI 的中心点来源：有锚点不发请求，否则拉围栏取质心。
///
/// # Errors
///
/// 失败时返回 [`Error`]：`ErrorKind` 区分登录态、限频、网络、厂商拒绝、围栏几何
/// 与本机 IO，调用方按类别决定提示与是否重试。
pub fn fetch_center(client: &Client) -> Result<(f64, f64), Error> {
    match env_anchor() {
        Some(a) => Ok(a),
        None => center_from_fences(&fetch_fences(client)?),
    }
}

/// 从响应里定位 `geoFences` 字段本身（不解引用、不判空）。
///
/// 四种信封都见过：
/// - `data.geoFences`——围栏接口的常规形态；
/// - `data.geoFence.geoFences`——策略响应里的嵌套形态（issue #76 南华实测，
///   多包一层 `geoFence` 对象，里面还有 `updateTime`）；
/// - 顶层的 `geoFences` / `geoFence.geoFences`——没有 `data` 包装的兼容形态。
///
/// `data: null` 当没有包装处理，回落到顶层。
fn geo_fences_raw(v: &Value) -> Option<&Value> {
    let data = v.get("data").filter(|d| !d.is_null()).unwrap_or(v);
    data.get("geoFences")
        .or_else(|| data.get("geoFence").and_then(|g| g.get("geoFences")))
        .or_else(|| v.get("geoFences"))
        .or_else(|| v.get("geoFence").and_then(|g| g.get("geoFences")))
}

/// 响应里 `geoFences` 是否表示「服务端没配置围栏」。
///
/// 和「有内容但解析不出边界」要分开：前者是学校真没配，后者是形状不认识。
/// 混成一类会让没配围栏的学校跑不了计分跑（issue #34）。
///
/// 「没配」不止 `null` 一种写法，实测过这些（#76 南华、#77 另一校）：
/// - `geoFences: null`——issue #34；
/// - `geoFences: []`——有字段没内容（#76 的策略响应里就是这个）；
/// - `geoFences: [null]`——数组里占了个位、内容是空的（#77 日志里 `[null]`）；
/// - 字段整个缺失 / `data: null`——服务端这个校区没有围栏数据。
/// - 序列化的字符串 `"[]"` / `"null"`——老客户端口径。
///
/// 这些都是「学校没配」，不是「解析失败」：报错只会让用户反复重试。
#[must_use]
pub fn geo_fences_unconfigured(v: &Value) -> bool {
    match geo_fences_raw(v) {
        None | Some(Value::Null) => true,
        Some(Value::Array(a)) => a.is_empty() || a.iter().all(Value::is_null),
        Some(Value::String(t)) => {
            let t = t.trim();
            t.is_empty() || t == "[]" || t == "null"
        }
        _ => false,
    }
}

/// 从 `geoFences` 的取值里抠出围栏条目，解析不出的形状一律返回空，
/// 具体是什么由 [`fence_diag`] 报告。
///
/// 见过的形状：数组（多数学校）、序列化成字符串的数组。issue #8 又
/// 冒出来既不是这两种的——geoFences 直接是对象或 null。这里统一兜住：
///
/// - **数组**：元素原样收下；元素本身是字符串（序列化的单个围栏）就地反序列化。
/// - **字符串**：整体反序列化后递归。
/// - **对象**：带 `points` 的当**单个围栏**收下（服务端只配了一个围栏时有的
///   返回形状）；没有 `points` 的当**信封或 id→围栏的映射**，逐个字段值递归。
/// - **null / 数字 / 布尔**：收不进来。
///
/// 递归深度 4 层封顶，和点位解析的深度上限一个用意：畸形嵌套不该把
/// 解析线程带崩，报出形状让人修才是正路。
fn fence_items_from(raw: &Value, depth: u8) -> Vec<Value> {
    if depth > 4 {
        return Vec::new();
    }
    match raw {
        Value::Array(items) => items
            .iter()
            .map(|it| match it {
                Value::String(t) => serde_json::from_str::<Value>(t).unwrap_or_else(|_| it.clone()),
                other => other.clone(),
            })
            .collect(),
        Value::String(t) => serde_json::from_str::<Value>(t)
            .map(|v| fence_items_from(&v, depth + 1))
            .unwrap_or_default(),
        Value::Object(o) => {
            if o.get("points").is_some() {
                return vec![raw.clone()];
            }
            o.values()
                .flat_map(|v| fence_items_from(v, depth + 1))
                .collect()
        }
        _ => Vec::new(),
    }
}

/// 诊断用：截断长文本，尾巴换成省略号，不让一条日志刷满整个控制台。
fn truncate_str(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let cut: String = s.chars().take(max).collect();
    format!("{cut}…")
}

/// 围栏响应诊断：说明到底返回了什么、为什么解析不出环。
///
/// 只用于错误信息，不参与业务逻辑。字段名一并列出——服务端若把
/// `points` 改名成别的，光看「点数为 0」是查不出来的。
fn fence_diag(v: &Value) -> String {
    let Some(raw) = geo_fences_raw(v) else {
        return "响应里没有 geoFences 字段".into();
    };
    let items = fence_items_from(raw, 0);
    if items.is_empty() {
        // 空数组是「配了围栏接口、这个校区没配围栏」，和「形状没见过」
        // 是两种处境，老消息保留
        if let Value::Array(a) = raw
            && a.is_empty()
        {
            return "geoFences 是空数组".into();
        }
        // 什么条目都抠不出来：把实际形状报出来，别让人对着
        // 「既不是数组也不是 JSON 字符串」猜谜。原始内容截一段，
        // 下次用户把日志贴回来就能直接对着形状修。
        let shape = match raw {
            Value::Null => "null（服务端没下发围栏内容）".to_string(),
            Value::Bool(b) => format!("布尔 {b}"),
            Value::Number(n) => format!("数字 {n}"),
            Value::Array(a) => {
                format!("数组（{} 个元素，但没抠出任何围栏）", a.len())
            }
            Value::String(t) => format!("字符串，内容开头=[{}]", truncate_str(t, 160)),
            Value::Object(o) => format!(
                "对象，字段=[{}]",
                o.keys()
                    .take(12)
                    .cloned()
                    .collect::<Vec<String>>()
                    .join(",")
            ),
        };
        return format!(
            "geoFences 解析不出围栏（实际是{shape}，序列化后开头=[{}]）",
            truncate_str(&raw.to_string(), 160)
        );
    }

    let counts: Vec<String> = items
        .iter()
        .map(|f| {
            f.get("points")
                .and_then(|p| p.as_array())
                .map_or(0, std::vec::Vec::len)
                .to_string()
        })
        .collect();
    let keys: Vec<String> = items[0]
        .as_object()
        .map(|o| o.keys().cloned().collect())
        .unwrap_or_default();

    format!(
        "geoFences={}，各围栏点数=[{}]，首个围栏字段=[{}]",
        items.len(),
        counts.join(","),
        keys.join(",")
    )
}

/// 解析围栏响应。
///
/// # Errors
///
/// 失败时返回 [`Error`]：`ErrorKind` 区分登录态、限频、网络、厂商拒绝、围栏几何
/// 与本机 IO，调用方按类别决定提示与是否重试。
pub fn parse_fences(v: &Value) -> Result<Vec<Fence>, Error> {
    let fences = geo_fences_raw(v)
        .map(|value| fence_items_from(value, 0))
        .unwrap_or_default();

    let mut out = Vec::new();
    for f in &fences {
        // points 多数是数组；有的学校把整个环序列化成字符串下发，
        // 和 passPoints 的字符串口径同一个道理
        let pts: Vec<Value> = match f.get("points") {
            Some(Value::Array(a)) => a.clone(),
            Some(Value::String(t)) => serde_json::from_str(t).unwrap_or_default(),
            _ => Vec::new(),
        };
        if pts.is_empty() {
            continue;
        }
        let ring: Vec<(f64, f64)> = pts
            .iter()
            .filter_map(point_xy)
            .filter(|(lat, lon)| !(*lat == 0.0 && *lon == 0.0))
            .collect();
        if ring.len() >= 3 {
            out.push(Fence {
                id: f
                    .get("id")
                    .and_then(value_as_i64)
                    .or_else(|| f.get("runAreaId").and_then(value_as_i64))
                    .or_else(|| f.get("areaId").and_then(value_as_i64)),
                name: f
                    .get("name")
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .to_string(),
                ring,
                pass_points: parse_pass_points(f),
            });
        }
    }
    Ok(out)
}

fn value_as_i64(value: &Value) -> Option<i64> {
    value
        .as_i64()
        .or_else(|| value.as_u64().and_then(|n| i64::try_from(n).ok()))
        .or_else(|| value.as_str().and_then(|s| s.trim().parse().ok()))
}

/// 按锚点选中校区。
///
/// - 锚点落在围栏内 → 用命中的围栏（多个重叠时合并几何），`runAreaId` 取第一个有 id 的
/// - 锚点不在任何围栏内 → 取最近的，`fallback = true`，调用方应提示核对定位
///
/// # Errors
///
/// 失败时返回 [`Error`]：`ErrorKind` 区分登录态、限频、网络、厂商拒绝、围栏几何
/// 与本机 IO，调用方按类别决定提示与是否重试。
pub fn select_by_anchor(
    fences: &[Fence],
    anchor: (f64, f64),
    service_area_id: i64,
) -> Result<FencePick, Error> {
    if fences.is_empty() {
        return Err(ErrorKind::fence("没有可用围栏".into()));
    }
    let containing: Vec<usize> = fences
        .iter()
        .enumerate()
        .filter(|(_, f)| ring_contains(&f.ring, anchor))
        .map(|(i, _)| i)
        .collect();

    if let Some(&first) = containing.first() {
        let polygons = containing.iter().map(|&i| fences[i].ring.clone()).collect();
        let run_area_id = containing
            .iter()
            .find_map(|&i| fences[i].id)
            .unwrap_or(service_area_id);
        return Ok(FencePick {
            selected: SelectedFence {
                polygons,
                run_area_id,
                fence_id: fences[first].id,
                name: fences[first].name.clone(),
                index: first,
                // 重叠围栏合并时取所有命中围栏的必经点（去重后按名字稳定排序）
                pass_points: {
                    let mut all: Vec<PassPoint> = containing
                        .iter()
                        .flat_map(|&i| fences[i].pass_points.clone())
                        .collect();
                    all.sort_by(|a, b| {
                        a.point_name
                            .cmp(&b.point_name)
                            .then(a.lat.total_cmp(&b.lat))
                    });
                    all.dedup();
                    all
                },
            },
            fallback: false,
            distance_m: 0.0,
        });
    }

    let (index, distance_m) = fences
        .iter()
        .enumerate()
        .map(|(i, f)| (i, ring_min_distance(&f.ring, anchor)))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .ok_or_else(|| ErrorKind::fence("没有可用围栏".into()))?;
    let fence = &fences[index];
    Ok(FencePick {
        selected: SelectedFence {
            polygons: vec![fence.ring.clone()],
            run_area_id: fence.id.unwrap_or(service_area_id),
            fence_id: fence.id,
            name: fence.name.clone(),
            index,
            pass_points: fence.pass_points.clone(),
        },
        fallback: true,
        distance_m,
    })
}

/// 从裸多边形（无 id）里按锚点挑校区。锚点不在任何围栏内时返回 `None`。
#[must_use]
pub fn pick_from_polygons(
    polygons: &[Vec<(f64, f64)>],
    anchor: (f64, f64),
) -> Option<SelectedFence> {
    let fences: Vec<Fence> = polygons
        .iter()
        .map(|ring| Fence {
            id: None,
            name: String::new(),
            ring: ring.clone(),
            pass_points: Vec::new(),
        })
        .collect();
    let pick = select_by_anchor(&fences, anchor, -1).ok()?;
    (!pick.fallback).then_some(pick.selected)
}

/// 围栏 → `geoFencesJson` 形状（提交报文里回显这次跑的是哪个围栏）。
///
/// 逐字段对齐真机 rrid 1200000001（`evidence/obs_real_20261002.json`）：
///
/// ```text
/// [{"distance":0.0,"id":1668,"name":"学校",
///   "points":[{"glat":47.382098,"glng":103.952159,"lat":47.388433,"lng":103.958514}, …]}]
/// ```
///
/// 早先只发 `[{"points":[…]}]`，少了 `id` / `name` / `distance` 三个字段。
/// 这三处里 `id` 最要紧：真机报文里 `runAreaId` 是 `-1`，围栏 id **只**
/// 出现在这里——缺了它，服务端就没有「这条记录属于哪个围栏」的凭据。
///
/// `id` 取围栏响应里的原始 id；围栏响应不带 id 时退回 `run_area_id`
/// （`select_by_anchor` 在没有围栏 id 时会用 `service_area_id` 兜底）。
/// 坐标按真机那样保留 6 位小数（≈0.1m 精度）：BD-09 原样带出，
/// GCJ-02 由 BD-09 现算，两套都是真值——真机的 `points[]` 里没有 0 或 -1。
#[must_use]
pub fn geo_fence_json(
    run_area_id: i64,
    fence_id: Option<i64>,
    name: &str,
    ring: &[(f64, f64)],
) -> String {
    let round6 = |v: f64| (v * 1e6).round() / 1e6;
    let points: Vec<Value> = ring
        .iter()
        .map(|&(lat, lon)| {
            let (glat, glon) = bd09_to_gcj02(lat, lon);
            // 键序照真机（字母序）：glat / glng / lat / lng
            json!({
                "glat": round6(glat),
                "glng": round6(glon),
                "lat": round6(lat),
                "lng": round6(lon),
            })
        })
        .collect();
    // 围栏对象只发 `points`，与 `runAreaId` 发真实围栏 id 配套。
    //
    // 早先发 `[{"points":[…]}]`，后来照 10-02 那份真机样本（rrid 1200000001）
    // 补上了 `distance` / `id` / `name`，同时把 `runAreaId` 改成 -1。理由是
    // 「真机 runAreaId 是 -1，围栏 id 只出现在这里」——可那份样本**从来没配过
    // App 截图**，没人验证过它显示几个点。
    //
    // 而有截图的那条（样本A 11-11，App 显示 5 个点）发的是：
    //   runAreaId = 1668        ← 真实围栏 id
    //   geoFencesJson[0] = {points: [...]}   ← 只有 points
    // 改完整结构之后（11-16 起）App 只剩 4 个点。以有截图的那条为准。
    //
    // `run_area_id` / `fence_id` / `name` 三个参数留着不动签名，将来要回到
    // 完整结构时，把下面这行换回注释里那版即可（配置 run.fence_full /
    // `PACE_FENCE_FULL=1` 也能切）。
    let full = crate::config::global().run.fence_full;
    if full {
        return json!([{
            "distance": 0.0,
            "id": fence_id.unwrap_or(run_area_id),
            "name": name,
            "points": points,
        }])
        .to_string();
    }
    json!([{ "points": points }]).to_string()
}

/// 点是否在环内（射线法）。
fn ring_contains(ring: &[(f64, f64)], p: (f64, f64)) -> bool {
    if ring.len() < 3 {
        return false;
    }
    let (mut inside, mut j) = (false, ring.len() - 1);
    for i in 0..ring.len() {
        let (yi, xi) = ring[i];
        let (yj, xj) = ring[j];
        // 注意：环里存的是 (lat, lon)，射线法按 (x=lon, y=lat)
        if ((yi > p.0) != (yj > p.0)) && (p.1 < (xj - xi) * (p.0 - yi) / (yj - yi) + xi) {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// 点到环的最小距离（米，局部平面近似）。
fn ring_min_distance(ring: &[(f64, f64)], p: (f64, f64)) -> f64 {
    const LAT_M: f64 = 111_132.0;
    let lng_m = LAT_M * p.0.to_radians().cos();
    let pt = [p.1 * lng_m, p.0 * LAT_M];
    let mut best = f64::INFINITY;
    for pair in ring.iter().zip(ring.iter().cycle().skip(1)) {
        let a = [pair.0.1 * lng_m, pair.0.0 * LAT_M];
        let b = [pair.1.1 * lng_m, pair.1.0 * LAT_M];
        // 点到线段距离
        let ab = [b[0] - a[0], b[1] - a[1]];
        let ap = [pt[0] - a[0], pt[1] - a[1]];
        let len2 = ab[0] * ab[0] + ab[1] * ab[1];
        let t = if len2 > 1e-12 {
            ((ap[0] * ab[0] + ap[1] * ab[1]) / len2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let foot = [a[0] + ab[0] * t, a[1] + ab[1] * t];
        best = best.min((pt[0] - foot[0]).hypot(pt[1] - foot[1]));
    }
    best
}

#[cfg(test)]
#[path = "fence_tests.rs"]
mod tests;

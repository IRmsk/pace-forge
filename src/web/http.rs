#![allow(
    clippy::format_push_string,
    reason = "逐段拼接是为了与真机报文逐字节对齐，换行和分隔由后续片段决定"
)]
#![allow(
    clippy::needless_pass_by_value,
    reason = "参数按值收是接口约定（axum 提取器 / marker 语义），改引用会引入不必要的生命周期"
)]

//! HTTP 小工具：URL 解码、读请求体、查询参数、JSON 与静态资源响应。

use crate::error::{Error, ErrorKind};
use serde_json::{Value, json};
use tiny_http::{Header, Response};

pub(super) fn url_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'%' if i + 2 < b.len() => {
                let hex = |c: u8| -> Option<u8> {
                    match c {
                        b'0'..=b'9' => Some(c - b'0'),
                        b'a'..=b'f' => Some(c - b'a' + 10),
                        b'A'..=b'F' => Some(c - b'A' + 10),
                        _ => None,
                    }
                };
                if let (Some(a), Some(c)) = (hex(b[i + 1]), hex(b[i + 2])) {
                    out.push(a * 16 + c);
                    i += 3;
                } else {
                    out.push(b[i]);
                    i += 1;
                }
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).to_string()
}

/// 请求体上限。控制台最长的报文是轨迹 JSON，实测 2 MB 的请求体对应约
/// 40 万个点，远超任何真实用例；给 8 MB 是留足余量又不至于让一次误发
/// 就把进程内存打满。
pub(super) const MAX_BODY_BYTES: u64 = 8 * 1024 * 1024;

pub(super) fn read_json(request: &mut tiny_http::Request) -> Result<Value, Error> {
    // `read_to_string` 原来不带上限：客户端声明 `Content-Length: 1000000000`
    // 却只发一个字节，这行会一直读下去把线程钉住；真发满就直接吃光内存。
    // 用 `take` 卡住上限，超出的明确报错而不是硬读。
    use std::io::Read as _;
    let mut s = String::new();
    let mut r = std::io::Read::take(request.as_reader(), MAX_BODY_BYTES + 1);
    r.read_to_string(&mut s)?;
    if s.len() as u64 > MAX_BODY_BYTES {
        return Err(ErrorKind::client(format!(
            "请求体超过 {MAX_BODY_BYTES} 字节上限"
        )));
    }
    serde_json::from_str(&s).map_err(|e| ErrorKind::client(format!("请求体不是 JSON: {e}")))
}

pub(super) fn query_param(query: &str, key: &str) -> Option<String> {
    query.split('&').find_map(|pair| {
        let mut it = pair.splitn(2, '=');
        let k = it.next()?;
        if k == key {
            it.next().map(url_decode)
        } else {
            None
        }
    })
}

// Every caller passes a constant header name and a MIME type from the asset table.
#[expect(clippy::expect_used, reason = "arguments are compile-time constants")]
pub(super) fn header(k: &str, v: &str) -> Header {
    Header::from_bytes(k.as_bytes(), v.as_bytes()).expect("header 构造失败")
}

pub(super) fn respond_json(
    request: tiny_http::Request,
    status: u16,
    body: Value,
) -> Result<(), Error> {
    let s = serde_json::to_string(&body).unwrap_or_else(|_| "{}".into());
    let resp = Response::from_string(s)
        .with_status_code(status)
        .with_header(header("Content-Type", "application/json; charset=utf-8"))
        .with_header(header("X-Content-Type-Options", "nosniff"))
        .with_header(header("X-Frame-Options", "DENY"))
        .with_header(header("Referrer-Policy", "no-referrer"));
    request.respond(resp).map_err(ErrorKind::Storage)
}

/// `application/x-www-form-urlencoded` 的最小百分号编码（只用于自检查询串）。
pub(super) fn percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// 是否为本地控制台自身的 URL：只认 `http://`，host 只有 `127.0.0.1` /
/// `localhost`，并且端口必须与本次实际监听的端口完全一致。
///
/// 桌面窗口的导航白名单用它。原先写成 `url.starts_with("http://127.0.0.1")`，
/// `http://127.0.0.1.evil.com/` 这类独立域名也能混进 WebView（虽然拿不到
/// 凭据/token，但窗口会被外部页面接管）；`http://127.0.0.1:port@evil.com`
/// 这种 userinfo 写法也要一并拒掉。
#[cfg_attr(
    not(all(windows, feature = "desktop")),
    allow(
        dead_code,
        reason = "only called by the Windows desktop navigation handler"
    )
)]
pub(crate) fn is_local_console_url(url: &str, local_addr: &str) -> bool {
    let Some(rest) = url.strip_prefix("http://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return false;
    }
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) => (h, p),
        None => (authority, ""),
    };
    let (_, local_port) = local_addr.rsplit_once(':').unwrap_or((local_addr, ""));
    if local_port.is_empty() || port != local_port {
        return false;
    }
    host == "127.0.0.1" || host.eq_ignore_ascii_case("localhost")
}

pub(super) fn host_short(host: &str) -> String {
    host.trim_start_matches("https://")
        .trim_start_matches("http://")
        .split('/')
        .next()
        .unwrap_or(host)
        .to_string()
}

pub(super) fn json_ok(request: tiny_http::Request, body: Value) -> Result<(), Error> {
    respond_json(request, 200, json!({"ok": true, "data": body}))
}

pub(super) fn json_err(request: tiny_http::Request, msg: &str) -> Result<(), Error> {
    respond_json(request, 200, json!({"ok": false, "error": msg}))
}

/// 类型化错误 → HTTP 响应(#62):状态码按 `ErrorKind`,不再一律 400;
/// 响应体带 `kind` 字段与厂商业务码 `vendor_code`,脚本按结构分流。
pub(super) fn json_err_kind(
    request: tiny_http::Request,
    e: &crate::error::Error,
) -> Result<(), Error> {
    let mut body = serde_json::json!({
        "ok": false,
        "error": e.to_string(),
        "kind": e.kind_name(),
    });
    if let crate::error::ErrorKind::Protocol { code: Some(c), .. } = e {
        body["vendor_code"] = serde_json::json!(c);
    }
    respond_json(request, e.http_status(), body)
}

/// 类型化错误 + 附带的流程日志：状态码、`kind`、`vendor_code` 与
/// [`json_err_kind`] 一致，`error` 字段在原文后接 `---` 与逐行日志。
///
/// 提交失败以前走 `json_err`，把 `kind` 和厂商码一起丢了：前端只能显示
/// 一段长文本，没法按「限频 / 未登录 / 围栏不符 / 厂商驳回」给不同的下一步。
pub(super) fn json_err_kind_with_logs(
    request: tiny_http::Request,
    e: &crate::error::Error,
    logs: &[String],
) -> Result<(), Error> {
    let mut body = serde_json::json!({
        "ok": false,
        "error": format!("{e}\n---\n{}", logs.join("\n")),
        "kind": e.kind_name(),
    });
    if let crate::error::ErrorKind::Protocol { code: Some(c), .. } = e {
        body["vendor_code"] = serde_json::json!(c);
    }
    respond_json(request, e.http_status(), body)
}

pub(super) fn json_err_code(
    request: tiny_http::Request,
    code: u16,
    msg: &str,
) -> Result<(), Error> {
    respond_json(request, code, json!({"ok": false, "error": msg}))
}

pub(super) fn respond_static(
    request: tiny_http::Request,
    body: &[u8],
    content_type: &str,
) -> Result<(), Error> {
    // 按字节回：前端资源里有 png（Leaflet 默认图标），&str 装不下。
    let resp = Response::from_data(body.to_vec())
        .with_header(header("Content-Type", content_type))
        .with_header(header("Referrer-Policy", "no-referrer"))
        // 三类头都不额外依赖：nosniff 挡「把 txt 当脚本解析」，DENY 挡被
        // 第三方页面 iframe 套起来点按钮，CSP 把脚本/样式/连接限制在本机
        // ——唯一放行的是地图瓦片（高德）与 data: 图片。
        .with_header(header("X-Content-Type-Options", "nosniff"))
        .with_header(header("X-Frame-Options", "DENY"))
        .with_header(header(
            "Content-Security-Policy",
            "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; \
             img-src 'self' data: blob: https://*.is.autonavi.com; connect-src 'self'; \
             font-src 'self' data:; object-src 'none'; base-uri 'self'; frame-ancestors 'none'",
        ))
        // 不设这个头，浏览器会一直用缓存的旧页面：改了按钮逻辑用户也看不到，
        // 点了还是旧行为（表现为「退出键没反应」）。
        .with_header(header(
            "Cache-Control",
            "no-store, no-cache, must-revalidate, max-age=0",
        ))
        .with_header(header("Pragma", "no-cache"))
        .with_header(header("Expires", "0"));
    request.respond(resp).map_err(ErrorKind::Storage)
}

#[cfg(test)]
mod tests {
    use super::{is_local_console_url, url_decode};

    #[test]
    fn decodes_space_plus_and_percent() {
        assert_eq!(url_decode("xiaomi%2013"), "xiaomi 13");
        assert_eq!(url_decode("xiaomi+13"), "xiaomi 13");
        assert_eq!(url_decode("2211133C"), "2211133C");
        // 中文（UTF-8 多字节）
        assert_eq!(url_decode("%E5%B0%8F%E7%B1%B3"), "小米");
        // 坏的转义原样留着，不 panic
        assert_eq!(url_decode("100%"), "100%");
        assert_eq!(url_decode("%zz"), "%zz");
    }

    /// 桌面导航白名单：前缀匹配会被 127.0.0.1.evil.com 绕过，必须精确比对 host+端口。
    #[test]
    fn local_console_url_requires_exact_host_and_port() {
        let local = "127.0.0.1:43210";
        assert!(is_local_console_url("http://127.0.0.1:43210/", local));
        assert!(is_local_console_url(
            "http://127.0.0.1:43210/run?x=1#y",
            local
        ));
        assert!(is_local_console_url("http://localhost:43210/", local));
        assert!(!is_local_console_url(
            "http://127.0.0.1.evil.com:43210/",
            local
        ));
        assert!(!is_local_console_url(
            "http://127.0.0.1:43210.evil.com/",
            local
        ));
        assert!(!is_local_console_url(
            "http://localhost.evil.com:43210/",
            local
        ));
        assert!(
            !is_local_console_url("http://127.0.0.1:43211/", local),
            "端口不同不能放行"
        );
        assert!(
            !is_local_console_url("http://127.0.0.1/", local),
            "缺端口不能放行"
        );
        assert!(!is_local_console_url("https://127.0.0.1:43210/", local));
        assert!(!is_local_console_url(
            "http://127.0.0.1:43210@evil.com/",
            local
        ));
        assert!(!is_local_console_url(
            "http://evil.com/?u=http://127.0.0.1:43210",
            local
        ));
    }
}

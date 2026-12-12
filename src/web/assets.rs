#![allow(
    clippy::case_sensitive_file_extension_comparisons,
    reason = "只认小写扩展名是故意的：大写不是本工具导出的格式"
)]
#![allow(
    clippy::doc_markdown,
    reason = "文档里这些是专有名词和路径，加反引号会把正文切碎"
)]

//! 控制台前端静态资源：`web/dist` 的文件树经 `rust-embed` 按目录嵌入。
//!
//! 产物由 pnpm + vite 构建、随仓库提交：本地没装 pnpm 也能 `cargo build`。
//! CI 重新构建并 diff `web/dist`，保证嵌入的产物与源一致。产物名不带 hash，
//! 目录遍历顺序稳定，两次构建逐字节相同。

use std::borrow::Cow;

use rust_embed::RustEmbed;

/// `web/dist` 的完整文件树。路径相对 Cargo.toml。
#[derive(RustEmbed)]
#[folder = "web/dist"]
pub(super) struct Dist;

/// Web 控制台首页骨架。样式与脚本经 `<link>` / `<script src>` 引用同一棵树里的
/// 文件，引用与文件的双向一致性由 `skeleton_asset_references_and_routes_agree`
/// 钉住。
///
/// 所有资源都随二进制走，**没有外链**：早先 Leaflet 从 unpkg 拉，校园网或
/// 浏览器策略一旦拦掉，地图脚本不执行、整页交互跟着静默失效（#86 的现场）。
pub(super) fn index_html() -> Cow<'static, [u8]> {
    // 文件缺失是构建期问题（dist 随仓库提交），测试里单独断言存在；
    // 运行时给空页而不是 panic，避免把编译期约束变成线上崩溃。
    Dist::get("index.html")
        .map(|file| file.data)
        .unwrap_or_default()
}

/// 按扩展名给 Content-Type。只覆盖控制台实际产出的类型。
fn content_type(path: &str) -> &'static str {
    match path.rsplit('.').next() {
        Some("html") => "text/html; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("js") => "application/javascript; charset=utf-8",
        Some("png") => "image/png",
        Some("svg") => "image/svg+xml",
        Some("json") => "application/json; charset=utf-8",
        _ => "application/octet-stream",
    }
}

/// 取一个静态文件（路径不带前导 `/`）。
pub(super) fn get(path: &str) -> Option<(Cow<'static, [u8]>, &'static str)> {
    let file = Dist::get(path)?;
    Some((file.data, content_type(path)))
}

#[cfg(test)]
mod tests {
    use super::{Dist, get, index_html};

    /// 骨架里的本地静态引用（href="/…"、src="/…"）必须与嵌入的文件树双向
    /// 一致：加文件忘接线 → 页面静默 404；留死文件 → 永远不会被拉取。
    #[test]
    fn skeleton_asset_references_and_routes_agree() {
        assert!(
            Dist::get("index.html").is_some(),
            "web/dist/index.html 必须存在"
        );
        let html = String::from_utf8_lossy(&index_html()).into_owned();
        let mut referenced = Vec::new();
        for needle in ["href=\"/", "src=\"/"] {
            let mut rest: &str = &html;
            while let Some(i) = rest.find(needle) {
                let start = i + needle.len();
                let end = rest[start..].find('"').expect("本地静态引用缺闭合引号");
                referenced.push(format!("/{}", &rest[start..start + end]));
                rest = &rest[start + end..];
            }
        }
        assert!(!referenced.is_empty(), "骨架里没扫到任何本地静态引用");

        for p in &referenced {
            assert!(
                get(p.trim_start_matches('/')).is_some(),
                "骨架引用 {p} 没有对应静态文件，浏览器会拿到 404"
            );
        }
        // index.html 自身是入口，其余文件必须被骨架引用。
        for name in Dist::iter() {
            if name == "index.html" {
                continue;
            }
            let route = format!("/{name}");
            assert!(
                referenced.contains(&route),
                "静态文件 {name} 骨架里没有引用，是永远不会被拉取的死文件"
            );
        }
    }

    /// 骨架里不能再出现外链。前端资源全部随二进制走。
    #[test]
    fn skeleton_has_no_external_references() {
        let html = String::from_utf8_lossy(&index_html()).into_owned();
        for needle in ["src=\"http", "href=\"http", "url(http"] {
            assert!(!html.contains(needle), "骨架里还有外链: {needle}");
        }
    }

    /// 骨架里不能有内联脚本：CSP 是 `script-src 'self'`，内联 `<script>` 会
    /// 被浏览器拦掉——不报错、不执行，只留一条 console 违规记录，最难发现。
    #[test]
    fn skeleton_has_no_inline_script() {
        let html = String::from_utf8_lossy(&index_html()).into_owned();
        assert!(
            !html.contains("<script>"),
            "骨架里有内联 <script>，会被 CSP 拦掉"
        );
    }

    /// 骨架里的 `<div>` / `</div>` 必须配平。
    #[test]
    fn skeleton_div_tags_are_balanced() {
        let html = String::from_utf8_lossy(&index_html()).into_owned();
        let opens = html.matches("<div").count();
        let closes = html.matches("</div>").count();
        assert_eq!(
            opens, closes,
            "骨架里 <div> 与 </div> 数量不一致（{opens} vs {closes}），#app 会提前闭合"
        );
    }

    /// 与前端 esc() 同一套实体表的镜像，用来跑注射样例回归：
    /// 样例里的尖括号/引号必须全部变成实体，不留可解析成标签的裸 `<`。
    fn esc_mirror(s: &str) -> String {
        s.chars()
            .map(|c| match c {
                '&' => "&amp;".to_string(),
                '<' => "&lt;".to_string(),
                '>' => "&gt;".to_string(),
                '"' => "&quot;".to_string(),
                '\'' => "&#39;".to_string(),
                _ => c.to_string(),
            })
            .collect()
    }

    /// 空点集不能覆盖已查到的点位。
    #[test]
    fn empty_checkpoint_array_must_not_overwrite() {
        assert!(
            map_view_source().contains("Array.isArray(checkpoints) && checkpoints.length"),
            "drawPreview 必须判非空才更新 lastCheckpoints"
        );
        assert!(
            !map_view_source().contains("if (checkpoints) lastCheckpoints = checkpoints;"),
            "旧的 truthy 判断还在，空数组照样会覆盖"
        );
    }

    /// Vue 组件与 composable 源码：app.js 是压缩产物，变量名会被缩短，
    /// 源码级断言对着这里。
    fn map_view_source() -> &'static str {
        include_str!("frontend/components/MapView.vue")
    }

    fn run_panel_source() -> &'static str {
        include_str!("frontend/components/RunPanel.vue")
    }

    fn login_gate_source() -> &'static str {
        include_str!("frontend/components/LoginGate.vue")
    }

    fn top_bar_source() -> &'static str {
        include_str!("frontend/components/TopBar.vue")
    }

    fn theme_toggle_source() -> &'static str {
        include_str!("frontend/components/ThemeToggle.vue")
    }

    fn use_console_source() -> &'static str {
        include_str!("frontend/composables/useConsole.ts")
    }

    fn use_theme_source() -> &'static str {
        include_str!("frontend/composables/useTheme.ts")
    }

    /// 多校区要有可切换的入口。
    #[test]
    fn multi_campus_selector_exists() {
        assert!(
            run_panel_source().contains("id=\"fenceSel\""),
            "缺少校区/场地下拉"
        );
        assert!(
            map_view_source().contains("function fillFenceSelect"),
            "缺少填充下拉的函数"
        );
        assert!(
            map_view_source().contains("window.__fences"),
            "下拉的 change 处理要能拿到围栏数组"
        );
        assert!(
            map_view_source().contains("setPickLocation(gl, go, false)"),
            "选中校区后要把锚点挪过去"
        );
    }

    #[test]
    fn injection_payload_is_fully_escaped() {
        let payloads = [
            "<img src=x onerror=alert(1)>",
            "\"><svg onload=alert(1)>",
            "a'><script>alert(1)</script>",
        ];
        for p in payloads {
            let out = esc_mirror(p);
            assert!(!out.contains('<'), "残留裸尖括号: {out}");
            assert!(!out.contains('>'), "残留裸尖括号: {out}");
            assert!(!out.contains("<script"));
        }
    }

    #[test]
    fn upstream_sinks_are_wrapped_by_esc() {
        // 转义函数在 MapView / RunPanel 各有一份，实体映射齐全。
        assert!(map_view_source().contains("const esc ="));
        for ent in ["&amp;", "&lt;", "&gt;", "&quot;", "&#39;"] {
            assert!(map_view_source().contains(ent), "esc 实体映射缺失: {ent}");
        }
        // 刷跑结果仍是动态 HTML 块，对着未压缩的源码查。
        for sink in [
            "esc(r.fence.name)",
            "esc(r.issueSummary)",
            "esc(logs.join('\\n'))",
            "esc((e as Error).message)",
        ] {
            assert!(run_panel_source().contains(sink), "缺少转义包裹: {sink}");
        }
        assert!(
            map_view_source().contains("esc(c.name)"),
            "MapView 的打卡点弹窗缺少转义"
        );
    }

    /// 接口封装必须带超时：上游挂起时不能让按钮永久停在 busy 态。
    #[test]
    fn api_request_has_timeout() {
        let source = use_console_source();
        assert!(source.contains("API_TIMEOUT_MS"));
        assert!(source.contains("timeout: API_TIMEOUT_MS"));
        assert!(source.contains("ECONNABORTED"));
        assert!(source.contains("请求超时"));
        assert!(Dist::get("js/app.js").is_some(), "缺少打包后的应用脚本");
    }

    /// 写操作必须有防重入：地图的禁区保存/网络自检用 busy 态，刷跑与账号面板
    /// 用 Vue 的 submitting/busy ref（组件测试覆盖）。
    #[test]
    fn write_actions_guard_reentry() {
        assert!(map_view_source().contains("busy(btn, true)"));
    }

    /// 主题开关：首屏按「本地选择优先、否则跟随系统」写 data-theme；
    /// 按钮切换后持久化，并继续跟随系统变化（未手动选择时）。
    #[test]
    fn theme_switch_persists_choice_and_follows_system() {
        let boot = Dist::get("js/theme-boot.js")
            .map(|f| String::from_utf8_lossy(&f.data).into_owned())
            .expect("js/theme-boot.js 必须在嵌入目录里");
        assert!(
            boot.contains("prefers-color-scheme: light"),
            "首屏没有跟随系统偏好的分支"
        );
        assert!(
            boot.contains("setAttribute('data-theme'"),
            "首屏没有写 data-theme"
        );
        assert!(boot.contains("pace.theme"), "首屏没有读本地选择");

        let theme = use_theme_source();
        assert!(
            theme.contains("localStorage.setItem(THEME_KEY"),
            "切换后没有持久化"
        );
        assert!(
            theme.contains("prefers-color-scheme: light"),
            "没有跟随系统主题变化"
        );
        assert!(theme.contains("addEventListener"), "没有监听系统主题变化");
        assert!(
            theme_toggle_source().contains("data-theme-toggle"),
            "主题按钮缺少统一标识"
        );
        for page in [login_gate_source(), top_bar_source()] {
            assert!(page.contains("<ThemeToggle"), "登录页与顶栏都要有主题开关");
        }
    }

    /// 迁移完成后只剩一套 Vue 产物，骨架里不再引用经典脚本。
    #[test]
    fn classic_scripts_are_gone() {
        assert!(
            Dist::get("js/bundle.js").is_none(),
            "旧的经典脚本 bundle 还在"
        );
        let html = String::from_utf8_lossy(&index_html()).into_owned();
        for name in ["js/core.js", "js/session.js", "js/geo.js", "js/boot.js"] {
            assert!(!html.contains(name), "骨架里还引用着 {name}");
        }
    }

    /// 桌面外壳：?shell=desktop 的标记、缩放记忆与刷新快捷键。
    #[test]
    fn desktop_shell_keeps_zoom_and_refresh() {
        let source = include_str!("frontend/lib/desktop-shell.ts");
        assert!(source.contains("get('shell')"), "没有识别 ?shell=desktop");
        assert!(source.contains("dataset.shell"), "没有标记桌面外壳");
        assert!(source.contains("pace.zoom"), "没有记住缩放比例");
        assert!(source.contains("event.key === 'F5'"), "没有接管刷新快捷键");
        assert!(source.contains("event.key === '-'"), "没有接管缩放快捷键");
    }
}

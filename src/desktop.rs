//! 桌面窗口：把控制台装进系统 WebView 窗口，双击 exe 直接使用，不经浏览器。
//!
//! 只在 Windows 上编译（`cfg(windows)` + `feature = "desktop"`）。窗口加载的是
//! 本进程内绑在 `127.0.0.1:0` 上的同一个控制台，端口由系统分配、只监听回环，
//! 进程退出即关闭，不对外暴露。前端仍是 `web/dist` 那份，不做第二套界面。

use std::thread;

use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoop};
use tao::window::WindowBuilder;
use wry::WebViewBuilder;

use crate::error::{Error, ErrorKind};
use crate::web;

/// 窗口标题：与命令行 `web` 的启动提示一致，用户能对上"这是同一个控制台"。
const TITLE: &str = "pace-forge 控制台";

/// 启动控制台并打开窗口，窗口关闭时进程退出。
///
/// # Errors
///
/// 监听绑定失败、窗口创建失败或 WebView 初始化失败（多为缺 WebView2 运行时）
/// 时返回 [`Error`]，由 `main` 打印后退出。
pub fn run() -> Result<(), Error> {
    let server = web::bind("127.0.0.1:0")?;
    let addr = server
        .server_addr()
        .to_ip()
        .map_or_else(|| "127.0.0.1".to_owned(), |addr| addr.to_string());
    let url = format!("http://{addr}/");
    println!("桌面窗口已启动，控制台地址: {url}");
    println!("窗口关闭即退出");
    thread::spawn(move || {
        if let Err(e) = web::serve_on(&server) {
            eprintln!("控制台退出: {e}");
        }
    });

    let event_loop = EventLoop::new();
    let window = WindowBuilder::new()
        .with_title(TITLE)
        .with_inner_size(LogicalSize::new(1280.0, 860.0))
        .with_min_inner_size(LogicalSize::new(900.0, 600.0))
        .build(&event_loop)
        .map_err(|e| ErrorKind::client(format!("创建窗口失败: {e}")))?;
    let webview = WebViewBuilder::new()
        .with_url(&url)
        .build(&window)
        .map_err(|e| {
            ErrorKind::client(format!(
                "加载控制台失败: {e}。Windows 10 需要 Microsoft Edge WebView2 运行时（Windows 11 自带）"
            ))
        })?;

    event_loop.run(move |event, _, control_flow| {
        let _keep = &webview;
        if let Event::WindowEvent {
            event: WindowEvent::CloseRequested,
            ..
        } = event
        {
            *control_flow = ControlFlow::Exit;
        }
    });
}

//! 桌面窗口：把控制台装进系统 WebView 窗口，双击 exe 直接使用，不经浏览器。
//!
//! 只在 Windows 上编译（`cfg(windows)` + `feature = "desktop"`）。窗口加载的是
//! 本进程内绑在 `127.0.0.1:0` 上的同一个控制台，端口由系统分配、只监听回环，
//! 进程退出即关闭，不对外暴露。前端仍是 `web/dist` 那份，不做第二套界面。
//!
//! 窗口本身按桌面应用的惯例处理：记住上次的大小与位置、跟随系统深浅色画标题栏、
//! 圆角、任务栏归到自己的图标下——这些是浏览器标签页给不了的确定性。

use std::fs;
use std::path::PathBuf;
use std::thread;

use tao::dpi::{LogicalSize, PhysicalPosition};
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoop};
use tao::window::{Window, WindowBuilder};
use wry::WebViewBuilder;

use crate::error::{Error, ErrorKind};
use crate::web;

/// 窗口标题：与命令行 `web` 的启动提示一致，用户能对上"这是同一个控制台"。
const TITLE: &str = "pace-forge 控制台";

/// 首次打开的大小：宽屏正好放下驾驶舱三栏，又不至于铺满屏幕。
const DEFAULT_SIZE: (f64, f64) = (1180.0, 780.0);

/// 再小就会把三栏挤成一栏、地图缩到看不清，设个下限而不是让用户自己拉。
const MIN_SIZE: (f64, f64) = (900.0, 600.0);

/// 上次关闭时的窗口几何。缺省或读不出来时按 [`DEFAULT_SIZE`] 居中打开。
#[derive(Default)]
struct Geometry {
    width: Option<f64>,
    height: Option<f64>,
    x: Option<i32>,
    y: Option<i32>,
}

impl Geometry {
    fn load() -> Self {
        let Some(path) = state_path() else {
            return Self::default();
        };
        let Ok(text) = fs::read_to_string(path) else {
            return Self::default();
        };
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
            return Self::default();
        };
        Self {
            width: value["width"].as_f64().filter(|w| *w >= MIN_SIZE.0),
            height: value["height"].as_f64().filter(|h| *h >= MIN_SIZE.1),
            x: value["x"].as_i64().map(|v| v as i32),
            y: value["y"].as_i64().map(|v| v as i32),
        }
    }

    fn save(&self) {
        let Some(path) = state_path() else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let value = serde_json::json!({
            "width": self.width,
            "height": self.height,
            "x": self.x,
            "y": self.y,
        });
        let _ = fs::write(path, value.to_string());
    }
}

/// `%APPDATA%\pace-forge\window.json`，与账号库同一个目录，卸载时不删。
fn state_path() -> Option<PathBuf> {
    let base = std::env::var_os("APPDATA")?;
    Some(PathBuf::from(base).join("pace-forge").join("window.json"))
}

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

    let geometry = Geometry::load();
    let event_loop = EventLoop::new();
    let mut builder = WindowBuilder::new()
        .with_title(TITLE)
        .with_inner_size(LogicalSize::new(
            geometry.width.unwrap_or(DEFAULT_SIZE.0),
            geometry.height.unwrap_or(DEFAULT_SIZE.1),
        ))
        .with_min_inner_size(LogicalSize::new(MIN_SIZE.0, MIN_SIZE.1));
    builder = if let (Some(x), Some(y)) = (geometry.x, geometry.y) {
        builder.with_position(PhysicalPosition::new(x, y))
    } else {
        builder.with_position(centered_position(&event_loop))
    };
    let window = builder
        .build(&event_loop)
        .map_err(|e| ErrorKind::client(format!("创建窗口失败: {e}")))?;
    decorate(&window);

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
        match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                save_geometry(&window);
                *control_flow = ControlFlow::Exit;
            }
            Event::LoopDestroyed => save_geometry(&window),
            _ => {}
        }
    });
}

/// 主显示器正中。没有位置记录时用，避免窗口开在屏幕左上角。
fn centered_position(event_loop: &EventLoop<()>) -> PhysicalPosition<i32> {
    let Some(monitor) = event_loop.primary_monitor() else {
        return PhysicalPosition::new(120, 80);
    };
    let screen = monitor.size();
    let scale = monitor.scale_factor();
    let width = (DEFAULT_SIZE.0 * scale) as i32;
    let height = (DEFAULT_SIZE.1 * scale) as i32;
    let origin = monitor.position();
    PhysicalPosition::new(
        origin.x + ((screen.width as i32 - width) / 2).max(0),
        origin.y + ((screen.height as i32 - height) / 2).max(0),
    )
}

fn save_geometry(window: &Window) {
    let size = window.inner_size();
    let position = window.outer_position().ok();
    Geometry {
        width: Some(f64::from(size.width) / window.scale_factor()),
        height: Some(f64::from(size.height) / window.scale_factor()),
        x: position.map(|p| p.x),
        y: position.map(|p| p.y),
    }
    .save();
}

/// 标题栏跟随系统深浅色、圆角、任务栏归组。
///
/// 这些属性只有 Windows 认，调用失败也继续跑——旧系统（Win10）没有其中几项，
/// 不值得为一个装饰性设置拒绝启动。
fn decorate(window: &Window) {
    #[cfg(windows)]
    {
        use tao::platform::windows::WindowExtWindows;
        use windows_sys::Win32::Foundation::HWND;
        use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;

        // 这两个属性号在旧 SDK 头文件里也稳定存在，直接写数值，免得跟着
        // windows-sys 的常量名走。
        const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
        const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;

        let hwnd: HWND = window.hwnd() as HWND;
        // Win11 的圆角；Win10 上这个属性不存在，调用返回错误，忽略。
        let round: i32 = 2; // DWMWCP_ROUND
        unsafe {
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                (&round as *const i32).cast(),
                std::mem::size_of::<i32>() as u32,
            );
            if prefers_dark() {
                let dark: i32 = 1;
                DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_USE_IMMERSIVE_DARK_MODE,
                    (&dark as *const i32).cast(),
                    std::mem::size_of::<i32>() as u32,
                );
            }
        }

        // 任务栏把这个进程归到自己的图标下，而不是「另一个 python/终端」。
        let app_id: Vec<u16> = "IRmsk.PaceForge.Desktop\0".encode_utf16().collect();
        unsafe {
            windows_sys::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID(app_id.as_ptr());
        }
    }
}

/// 系统是否在用深色模式（`AppsUseLightTheme = 0`）。读不到就当浅色。
#[cfg(windows)]
fn prefers_dark() -> bool {
    use windows_sys::Win32::System::Registry::{
        HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW,
    };

    let subkey: Vec<u16> = "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize\0"
        .encode_utf16()
        .collect();
    let name: Vec<u16> = "AppsUseLightTheme\0".encode_utf16().collect();
    let mut value: u32 = 1;
    let mut size = std::mem::size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&mut value as *mut u32).cast(),
            &mut size,
        )
    };
    status == 0 && value == 0
}

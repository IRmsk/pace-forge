#![cfg_attr(windows, windows_subsystem = "windows")]
//! 双击入口：只开窗口，不分配控制台窗口。
//!
//! 与 `pace-forge` 是同一个库的两层外壳：这个二进制不带命令行，双击即进控制台；
//! 命令行、`start-web.cmd`、脚本调用仍走 `pace-forge.exe`，输出照常进终端。
//! 关窗即退出进程，监听随进程结束释放。

fn main() {
    if let Err(e) = pace_forge::desktop::run() {
        // 无控制台可打印，错误落到 %APPDATA%\pace-forge\desktop-error.log
        // （目录不可写时退到临时目录），出问题能查。
        let text = format!("桌面模式启动失败: {e}\n");
        eprintln!("{text}");
        if pace_forge::desktop::write_error_log(&text).is_none() {
            eprintln!("启动错误日志写入失败（APPDATA 与临时目录均不可写）");
        }
        std::process::exit(1);
    }
}

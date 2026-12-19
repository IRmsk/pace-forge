//! 窗口几何的跨平台判断，方便在非 Windows 环境写单测。
//!
//! `desktop.rs` 只在 Windows 编译，但“保存的位置还在不在某块显示器上”是纯坐标
//! 计算，单独放在这里；拔掉外接显示器后旧坐标可能落在不存在的屏幕区域，窗口
//! 会开在视野外。

/// 保存的窗口左上角是否落在某块显示器内。
///
/// `monitors` 每项是 `(x, y, width, height)`（物理像素）。只要求左上角在屏内：
/// 保住标题栏可拖动、关闭按钮可点，比要求整窗完全可见宽松，不会把用户特意
/// 摆在屏幕边缘的窗口硬拉回中间。
#[cfg_attr(
    not(all(windows, feature = "desktop")),
    allow(dead_code, reason = "only called from the Windows desktop entry")
)]
pub(crate) fn position_is_visible(x: i32, y: i32, monitors: &[(i32, i32, u32, u32)]) -> bool {
    let x = i64::from(x);
    let y = i64::from(y);
    monitors.iter().any(|&(mx, my, mw, mh)| {
        let left = i64::from(mx);
        let top = i64::from(my);
        let right = left + i64::from(mw);
        let bottom = top + i64::from(mh);
        x >= left && x < right && y >= top && y < bottom
    })
}

#[cfg(test)]
mod tests {
    use super::position_is_visible;

    #[test]
    fn saved_position_on_any_monitor_is_kept() {
        let monitors = [(0, 0, 1920, 1080), (1920, 0, 2560, 1440)];
        assert!(position_is_visible(100, 80, &monitors));
        assert!(position_is_visible(0, 0, &monitors));
        assert!(position_is_visible(1919, 1079, &monitors));
        // 副屏在右侧且高度不同，坐标落在副屏范围内也算可见
        assert!(position_is_visible(1920, 0, &monitors));
        assert!(position_is_visible(4000, 1000, &monitors));
    }

    #[test]
    fn saved_position_outside_all_monitors_falls_back() {
        // 外接显示器拔掉后，原来在副屏上的负坐标/大坐标都不可见
        let monitors = [(0, 0, 1920, 1080)];
        assert!(!position_is_visible(-800, 100, &monitors));
        assert!(!position_is_visible(2600, 100, &monitors));
        assert!(!position_is_visible(100, 1200, &monitors));
        assert!(!position_is_visible(1920, 0, &monitors));
        assert!(!position_is_visible(100, -40, &monitors));
        assert!(!position_is_visible(100, 100, &[]));
    }

    #[test]
    fn negative_origin_monitor_is_supported() {
        // 副屏摆在主屏左边时原点坐标是负数
        let monitors = [(0, 0, 1920, 1080), (-1920, 0, 1920, 1080)];
        assert!(position_is_visible(-100, 200, &monitors));
        assert!(!position_is_visible(-2000, 200, &monitors));
    }
}

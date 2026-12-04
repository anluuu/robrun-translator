//! Where the status window goes, and showing it without taking the focus.
//!
//! Only reads where the foreground window is (which monitor); nothing is sent to it. The two
//! calls that change a window take our own window's handle.

use std::ffi::c_void;

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromWindow};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GetForegroundWindow, GetWindowLongPtrW, SW_HIDE, SW_SHOWNOACTIVATE, SetWindowLongPtrW, ShowWindow,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
};

/// A monitor's usable area (without the taskbar) in physical pixels, and its scale.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WorkArea {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
    /// 1.0 at 96 DPI.
    pub scale: f64,
}

/// The work area of the monitor holding the foreground window (the primary one if none).
pub fn foreground_work_area() -> Option<WorkArea> {
    unsafe {
        let monitor = MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTOPRIMARY);
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return None;
        }
        let (mut dpi_x, mut dpi_y) = (96u32, 96u32);
        let scale = match GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) {
            Ok(()) => dpi_x as f64 / 96.0,
            Err(_) => 1.0,
        };
        let r = info.rcWork;
        Some(WorkArea { left: r.left, top: r.top, right: r.right, bottom: r.bottom, scale })
    }
}

/// Our own window never becomes the active window, even when shown or clicked.
pub fn never_activate(own_window: isize) {
    let hwnd = HWND(own_window as *mut c_void);
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style | (WS_EX_NOACTIVATE.0 | WS_EX_TOOLWINDOW.0) as isize);
    }
}

/// Shows our own window where it is, leaving the focus where it was (the game keeps it).
pub fn show_without_activating(own_window: isize) {
    unsafe {
        let _ = ShowWindow(HWND(own_window as *mut c_void), SW_SHOWNOACTIVATE);
    }
}

/// Hides our own window. Pairs with `show_without_activating`: Tauri's `hide()` would do
/// nothing, because its window library still believes the window is hidden (it tracks a flag
/// and skips calls that do not change it).
pub fn hide_window(own_window: isize) {
    unsafe {
        let _ = ShowWindow(HWND(own_window as *mut c_void), SW_HIDE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_is_always_a_work_area() {
        let area = foreground_work_area().expect("a monitor");
        assert!(area.right > area.left && area.bottom > area.top, "{area:?}");
        assert!(area.scale >= 1.0, "{area:?}");
    }
}

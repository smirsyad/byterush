//! Direct window control on Windows. egui's viewport info doesn't report "minimized" here, and
//! a window parked in the tray must be restorable from other threads, so these talk to user32.
//! On other platforms the functions are no-ops.
//!
//! "In the tray" is implemented as minimized + tool-window style (no taskbar button, not in
//! Alt+Tab) rather than a hidden window: eframe busy-waits at 100% CPU for a redraw that
//! Windows never delivers to hidden windows, while minimized windows sleep properly.

#[cfg(windows)]
mod imp {
    use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};

    static MAIN: AtomicIsize = AtomicIsize::new(0);
    static IN_TRAY: AtomicBool = AtomicBool::new(false);
    static NORMAL_EX_STYLE: AtomicIsize = AtomicIsize::new(0);

    const SW_HIDE: i32 = 0;
    const SW_SHOWMINNOACTIVE: i32 = 7;
    const SW_SHOW: i32 = 5;
    const SW_RESTORE: i32 = 9;
    const GWL_EXSTYLE: i32 = -20;
    const WS_EX_TOOLWINDOW: isize = 0x0000_0080;
    const WS_EX_APPWINDOW: isize = 0x0004_0000;

    #[link(name = "user32")]
    extern "system" {
        fn IsIconic(hwnd: isize) -> i32;
        fn ShowWindowAsync(hwnd: isize, cmd: i32) -> i32;
        fn SetForegroundWindow(hwnd: isize) -> i32;
        fn GetWindowLongPtrW(hwnd: isize, index: i32) -> isize;
        fn SetWindowLongPtrW(hwnd: isize, index: i32, value: isize) -> isize;
    }

    pub fn set_main_window(hwnd: isize) {
        MAIN.store(hwnd, Ordering::Relaxed);
    }

    fn main() -> Option<isize> {
        Some(MAIN.load(Ordering::Relaxed)).filter(|h| *h != 0)
    }

    pub fn available() -> bool {
        main().is_some()
    }

    pub fn is_minimized() -> bool {
        main().is_some_and(|h| unsafe { IsIconic(h) } != 0)
    }

    pub fn in_tray() -> bool {
        IN_TRAY.load(Ordering::Relaxed)
    }

    /// Sends the window to the tray: no taskbar button, minimized out of sight.
    pub fn to_tray() {
        let Some(h) = main() else { return };
        if IN_TRAY.swap(true, Ordering::Relaxed) {
            return;
        }
        unsafe {
            let ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
            NORMAL_EX_STYLE.store(ex, Ordering::Relaxed);
            // The taskbar re-reads the style when the window is shown, so hide, restyle, show.
            ShowWindowAsync(h, SW_HIDE);
            SetWindowLongPtrW(h, GWL_EXSTYLE, (ex | WS_EX_TOOLWINDOW) & !WS_EX_APPWINDOW);
            ShowWindowAsync(h, SW_SHOWMINNOACTIVE);
        }
    }

    /// Brings the window back (from the tray or from minimized) and focuses it.
    /// Safe to call from any thread.
    pub fn show() {
        let Some(h) = main() else { return };
        unsafe {
            if IN_TRAY.swap(false, Ordering::Relaxed) {
                ShowWindowAsync(h, SW_HIDE);
                SetWindowLongPtrW(h, GWL_EXSTYLE, NORMAL_EX_STYLE.load(Ordering::Relaxed));
                ShowWindowAsync(h, SW_SHOW);
            }
            ShowWindowAsync(h, SW_RESTORE);
            SetForegroundWindow(h);
        }
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn set_main_window(_: isize) {}
    pub fn available() -> bool {
        false
    }
    pub fn is_minimized() -> bool {
        false
    }
    pub fn in_tray() -> bool {
        false
    }
    pub fn to_tray() {}
    pub fn show() {}
}

pub use imp::*;

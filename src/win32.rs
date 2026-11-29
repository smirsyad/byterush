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

    const GWLP_WNDPROC: i32 = -4;
    const WM_QUERYENDSESSION: u32 = 0x0011;
    const WM_ENDSESSION: u32 = 0x0016;

    const HWND_BROADCAST: isize = 0xffff;
    const ERROR_ALREADY_EXISTS: u32 = 183;
    /// Also named in the installer (AppMutex), which uses it to detect a running copy.
    const MUTEX_NAME: &str = "ByteRush.DownloadManager";

    #[link(name = "user32")]
    extern "system" {
        fn CallWindowProcW(prev: isize, hwnd: isize, msg: u32, wparam: usize, lparam: isize) -> isize;
        fn RegisterWindowMessageW(name: *const u16) -> u32;
        fn PostMessageW(hwnd: isize, msg: u32, wparam: usize, lparam: isize) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateMutexW(attrs: *const core::ffi::c_void, initial_owner: i32, name: *const u16) -> isize;
        fn GetLastError() -> u32;
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// The message a second launch broadcasts to bring the running window forward.
    fn show_message() -> u32 {
        static MSG: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
        *MSG.get_or_init(|| unsafe { RegisterWindowMessageW(wide("ByteRush.ShowWindow").as_ptr()) })
    }

    /// Returns false when ByteRush is already running for this user. Two copies would download
    /// the same items and overwrite each other's saved state, so the second one must not start.
    pub fn claim_single_instance() -> bool {
        unsafe {
            let handle = CreateMutexW(std::ptr::null(), 0, wide(MUTEX_NAME).as_ptr());
            // The handle is kept open for the life of the process on purpose.
            !(handle != 0 && GetLastError() == ERROR_ALREADY_EXISTS)
        }
    }

    /// Asks the running copy to show its window (it may be minimized or in the tray).
    pub fn signal_running_instance() {
        const ASFW_ANY: u32 = u32::MAX;
        #[link(name = "user32")]
        extern "system" {
            fn AllowSetForegroundWindow(pid: u32) -> i32;
        }
        unsafe {
            // This process was just started by the user, so it may hand focus to the running copy.
            AllowSetForegroundWindow(ASFW_ANY);
            PostMessageW(HWND_BROADCAST, show_message(), 0, 0);
        }
    }

    static PREV_WNDPROC: AtomicIsize = AtomicIsize::new(0);
    static ON_SESSION_END: std::sync::OnceLock<Box<dyn Fn() + Send + Sync>> = std::sync::OnceLock::new();

    /// Broadcast by the installer and uninstaller (installer/byterush.iss) to close a running copy.
    fn quit_message() -> u32 {
        static MSG: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
        *MSG.get_or_init(|| unsafe { RegisterWindowMessageW(wide("ByteRush.Quit").as_ptr()) })
    }

    unsafe extern "system" fn session_wndproc(hwnd: isize, msg: u32, wparam: usize, lparam: isize) -> isize {
        if msg == show_message() && msg != 0 {
            show();
            return 0;
        }
        if msg == quit_message() && msg != 0 {
            if let Some(f) = ON_SESSION_END.get() {
                f();
            }
            return 0;
        }
        match msg {
            // Agree to end the session; the work happens on WM_ENDSESSION.
            WM_QUERYENDSESSION => return 1,
            WM_ENDSESSION if wparam != 0 => {
                if let Some(f) = ON_SESSION_END.get() {
                    f();
                }
                return 0;
            }
            _ => {}
        }
        CallWindowProcW(PREV_WNDPROC.load(Ordering::Relaxed), hwnd, msg, wparam, lparam)
    }

    /// Hooks the main window's message handling:
    /// - runs `f` when Windows ends the session (shutdown, sign-out) or when an installer asks
    ///   the app to close through the Restart Manager. Neither goes through the normal close
    ///   request, so without this, state since the last periodic save would be lost.
    ///   `f` runs on the UI thread and is expected to exit the process. The installer's
    ///   "ByteRush.Quit" broadcast runs it too;
    /// - shows the window when a second launch calls `signal_running_instance`.
    pub fn on_session_end(f: impl Fn() + Send + Sync + 'static) {
        let Some(h) = main() else { return };
        if ON_SESSION_END.set(Box::new(f)).is_err() {
            return;
        }
        show_message();
        quit_message();
        unsafe {
            let prev = SetWindowLongPtrW(h, GWLP_WNDPROC, session_wndproc as *const () as isize);
            PREV_WNDPROC.store(prev, Ordering::Relaxed);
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
    pub fn on_session_end(_: impl Fn() + Send + Sync + 'static) {}
    pub fn claim_single_instance() -> bool {
        true
    }
    pub fn signal_running_instance() {}
}

pub use imp::*;

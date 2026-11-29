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
        fn ShowWindow(hwnd: isize, cmd: i32) -> i32;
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

    /// The main window's handle, once known.
    pub fn main_window() -> Option<isize> {
        main()
    }

    pub fn is_minimized() -> bool {
        main().is_some_and(|h| unsafe { IsIconic(h) } != 0)
    }

    pub fn in_tray() -> bool {
        IN_TRAY.load(Ordering::Relaxed)
    }

    /// Sends the window to the tray: no taskbar button, minimized out of sight.
    pub fn to_tray() {
        to_tray_with(|h, cmd| unsafe { ShowWindowAsync(h, cmd) });
    }

    /// `show` runs ShowWindow or ShowWindowAsync. The UI thread must use the async one (it is
    /// inside its own message handling); another thread can use the blocking one to know the
    /// window has finished moving before it continues.
    fn to_tray_with(show: impl Fn(isize, i32) -> i32) {
        let Some(h) = main() else { return };
        if IN_TRAY.swap(true, Ordering::Relaxed) {
            return;
        }
        unsafe {
            let ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
            // Without the tray flag, in case it was set early (see `prepare_tray_start`).
            NORMAL_EX_STYLE.store(ex & !WS_EX_TOOLWINDOW, Ordering::Relaxed);
            // The taskbar re-reads the style when the window is shown, so hide, restyle, show.
            show(h, SW_HIDE);
            SetWindowLongPtrW(h, GWL_EXSTYLE, (ex | WS_EX_TOOLWINDOW) & !WS_EX_APPWINDOW);
            show(h, SW_SHOWMINNOACTIVE);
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

    /// Asks this process's main window to save and quit. Returns false if there is no window.
    /// Used by the tray menu: exiting from inside the menu library's event handler aborts the
    /// process (thread-local cleanup runs while the library still holds its state), whereas
    /// the main window's message handler exits cleanly.
    pub fn request_quit() -> bool {
        match main() {
            Some(h) if ON_SESSION_END.get().is_some() => unsafe { PostMessageW(h, quit_message(), 0, 0) != 0 },
            _ => false,
        }
    }

    #[repr(C)]
    struct Guid(u32, u16, u16, [u8; 8]);
    const CLSID_TASKBAR_LIST: Guid = Guid(0x56FD_F344, 0xFD6D, 0x11D0, [0x95, 0x8A, 0x00, 0x60, 0x97, 0xC9, 0xA0, 0x90]);
    const IID_ITASKBAR_LIST3: Guid = Guid(0xEA1A_FB91, 0x9E28, 0x4B86, [0x90, 0xE9, 0x9E, 0x9F, 0x8A, 0x5E, 0xEF, 0xAF]);

    #[link(name = "ole32")]
    extern "system" {
        fn OleInitialize(reserved: *mut core::ffi::c_void) -> i32;
        fn CoCreateInstance(clsid: *const Guid, outer: *mut core::ffi::c_void, ctx: u32, iid: *const Guid, out: *mut *mut core::ffi::c_void) -> i32;
    }

    /// Initialises COM/OLE on the UI thread (taskbar progress, drag and drop). Safe to repeat.
    pub fn init_ole() {
        unsafe { OleInitialize(std::ptr::null_mut()) };
    }

    thread_local! {
        /// ITaskbarList3, created on first use on the UI thread (0 = not yet, -1 = unavailable),
        /// and the last state sent, to skip repeats.
        static TASKBAR: std::cell::Cell<isize> = const { std::cell::Cell::new(0) };
        static TASKBAR_LAST: std::cell::Cell<(u32, u64, u64)> = const { std::cell::Cell::new((u32::MAX, 0, 0)) };
    }

    /// Calls method `index` of the COM object's vtable.
    unsafe fn vcall<F: Copy>(obj: isize, index: usize) -> F {
        let vtbl = *(obj as *const *const usize);
        std::mem::transmute_copy::<usize, F>(&*vtbl.add(index))
    }

    fn taskbar_list() -> Option<isize> {
        TASKBAR.with(|t| {
            if t.get() == 0 {
                let mut obj: *mut core::ffi::c_void = std::ptr::null_mut();
                const CLSCTX_INPROC_SERVER: u32 = 1;
                let ok = unsafe {
                    CoCreateInstance(&CLSID_TASKBAR_LIST, std::ptr::null_mut(), CLSCTX_INPROC_SERVER, &IID_ITASKBAR_LIST3, &mut obj) >= 0
                        && !obj.is_null()
                        && vcall::<unsafe extern "system" fn(isize) -> i32>(obj as isize, 3)(obj as isize) >= 0 // HrInit
                };
                t.set(if ok { obj as isize } else { -1 });
            }
            Some(t.get()).filter(|p| *p > 0)
        })
    }

    /// Taskbar button progress (UI thread). `total == 0` shows a moving "busy" bar, `None`
    /// clears it.
    pub fn set_taskbar_progress(progress: Option<(u64, u64)>) {
        const TBPF_NOPROGRESS: u32 = 0;
        const TBPF_INDETERMINATE: u32 = 1;
        const TBPF_NORMAL: u32 = 2;
        let (state, done, total) = match progress {
            None => (TBPF_NOPROGRESS, 0, 0),
            Some((_, 0)) => (TBPF_INDETERMINATE, 0, 0),
            // Per-mille steps: the bar can't show more, and it saves redundant calls.
            Some((d, t)) => (TBPF_NORMAL, d.min(t) * 1000 / t, 1000),
        };
        if TASKBAR_LAST.with(|l| l.get() == (state, done, total)) {
            return;
        }
        let (Some(h), Some(tb)) = (main(), taskbar_list()) else { return };
        unsafe {
            // ITaskbarList3: SetProgressValue = 9, SetProgressState = 10.
            vcall::<unsafe extern "system" fn(isize, isize, u32) -> i32>(tb, 10)(tb, h, state);
            if state == TBPF_NORMAL {
                vcall::<unsafe extern "system" fn(isize, isize, u64, u64) -> i32>(tb, 9)(tb, h, done, total);
            }
        }
        TASKBAR_LAST.with(|l| l.set((state, done, total)));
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

    /// Posted to the main window so the tray tooltip is updated on the UI thread (the tray
    /// icon lives there), also while the window is in the tray and not drawing frames.
    fn tray_status_message() -> u32 {
        static MSG: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
        *MSG.get_or_init(|| unsafe { RegisterWindowMessageW(wide("ByteRush.TrayStatus").as_ptr()) })
    }

    static ON_TRAY_STATUS: std::sync::OnceLock<Box<dyn Fn() + Send + Sync>> = std::sync::OnceLock::new();

    /// Sets what runs on the UI thread after `post_tray_status`.
    pub fn on_tray_status(f: impl Fn() + Send + Sync + 'static) {
        let _ = ON_TRAY_STATUS.set(Box::new(f));
    }

    /// Asks the UI thread to apply a new tray status. Safe from any thread.
    pub fn post_tray_status() {
        if let Some(h) = main() {
            unsafe { PostMessageW(h, tray_status_message(), 0, 0) };
        }
    }

    /// Posted when the window is restored by something other than `show` while in the tray.
    fn tray_fix_message() -> u32 {
        static MSG: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
        *MSG.get_or_init(|| unsafe { RegisterWindowMessageW(wide("ByteRush.TrayFix").as_ptr()) })
    }

    unsafe extern "system" fn session_wndproc(hwnd: isize, msg: u32, wparam: usize, lparam: isize) -> isize {
        const WM_SIZE: u32 = 0x0005;
        const SIZE_MINIMIZED: usize = 1;
        if msg == WM_SIZE && wparam != SIZE_MINIMIZED && IN_TRAY.load(Ordering::Relaxed) {
            // Restored while ByteRush thinks it is in the tray, by something else: undoing Show
            // Desktop (Win+D), Task Manager, window tools. It would stay without a taskbar button
            // and ignore the close button, so finish the restore like `show` does. Posted, since
            // restyling the window in the middle of its own WM_SIZE is not safe.
            PostMessageW(hwnd, tray_fix_message(), 0, 0);
        }
        if msg == tray_fix_message() && msg != 0 {
            if IN_TRAY.load(Ordering::Relaxed) && !is_minimized() && is_visible() {
                show();
            }
            return 0;
        }
        if msg == tray_status_message() && msg != 0 {
            if let Some(f) = ON_TRAY_STATUS.get() {
                f();
            }
            return 0;
        }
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
        tray_status_message();
        tray_fix_message();
        unsafe {
            let prev = SetWindowLongPtrW(h, GWLP_WNDPROC, session_wndproc as *const () as isize);
            PREV_WNDPROC.store(prev, Ordering::Relaxed);
        }
    }

    static CLOAKED: AtomicBool = AtomicBool::new(false);

    // raw-dylib: no import library needed (Rust's bundled MinGW libraries don't include dwmapi).
    #[link(name = "dwmapi", kind = "raw-dylib")]
    extern "system" {
        fn DwmSetWindowAttribute(hwnd: isize, attr: u32, value: *const core::ffi::c_void, size: u32) -> i32;
    }

    /// Cloaks the window: Windows keeps it "shown" but draws nothing for it. Used for a start in
    /// the tray, because eframe shows the window after its first frame (restoring it even if
    /// minimized); cloaked, that first show is invisible. `show` uncloaks.
    pub fn cloak(on: bool) {
        const DWMWA_CLOAK: u32 = 13;
        let Some(h) = main() else { return };
        let value: i32 = on as i32;
        let hr = unsafe { DwmSetWindowAttribute(h, DWMWA_CLOAK, &value as *const i32 as *const _, 4) };
        crate::perf::note(&format!("cloak({on}) -> hr {hr:#x}"));
        CLOAKED.store(on && hr >= 0, Ordering::Relaxed);
    }

    /// First half of a start in the tray, before eframe shows the window: cloaks it (its first
    /// show restores it even if minimized; cloaked, nothing is drawn) and gives it the tray
    /// style, because the taskbar decides on a button when a window is shown, cloaked or not.
    pub fn prepare_tray_start() {
        let Some(h) = main() else { return };
        cloak(true);
        unsafe {
            let ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
            NORMAL_EX_STYLE.store(ex & !WS_EX_TOOLWINDOW, Ordering::Relaxed);
            SetWindowLongPtrW(h, GWL_EXSTYLE, (ex | WS_EX_TOOLWINDOW) & !WS_EX_APPWINDOW);
        }
    }

    /// Windows 11: rounded corners for the main window. Windows rounds framed windows by itself,
    /// but not the compact (frameless) one. DWM offers 8 px or 4 px; 8 px matches the app's
    /// panels and controls (6-12 px). Returns false where unsupported (Windows 10).
    pub fn round_corners() -> bool {
        const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
        const DWMWCP_ROUND: i32 = 2;
        let Some(h) = main() else { return false };
        let hr = unsafe { DwmSetWindowAttribute(h, DWMWA_WINDOW_CORNER_PREFERENCE, &DWMWCP_ROUND as *const i32 as *const _, 4) };
        hr >= 0
    }

    /// Windows 11: colour of the 1 px border Windows draws along the rounded window edge.
    pub fn set_border_color(r: u8, g: u8, b: u8) {
        const DWMWA_BORDER_COLOR: u32 = 34;
        let Some(h) = main() else { return };
        let colorref: u32 = r as u32 | (g as u32) << 8 | (b as u32) << 16;
        unsafe { DwmSetWindowAttribute(h, DWMWA_BORDER_COLOR, &colorref as *const u32 as *const _, 4) };
    }

    /// Second half of a start in the tray, after the app asked winit to minimize the window
    /// (winit tracks minimized itself and would otherwise restore it and reset its styles).
    /// Once the window is really minimized, gives it the tray style and lifts the cloak.
    /// Runs on its own thread because frames stop while the window is minimized.
    pub fn finish_tray_start() {
        std::thread::spawn(|| {
            let Some(h) = main() else { return };
            let tray_style = || unsafe { GetWindowLongPtrW(h, GWL_EXSTYLE) } & WS_EX_TOOLWINDOW != 0;
            let mut settled = 0;
            for _ in 0..100 {
                if is_minimized() {
                    if !IN_TRAY.load(Ordering::Relaxed) {
                        // Blocking: done before the checks below and before the cloak lifts.
                        to_tray_with(|h, cmd| unsafe { ShowWindow(h, cmd) });
                    } else if !tray_style() {
                        // winit re-applied its own styles; put the tray style back.
                        unsafe {
                            let ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
                            SetWindowLongPtrW(h, GWL_EXSTYLE, (ex | WS_EX_TOOLWINDOW) & !WS_EX_APPWINDOW);
                        }
                    }
                    // Lift the cloak only once it has stayed in the tray for a few checks.
                    settled = if tray_style() && is_minimized() { settled + 1 } else { 0 };
                    if settled >= 4 {
                        break;
                    }
                }
                std::thread::sleep(std::time::Duration::from_millis(40));
            }
            // Uncloak either way: minimized it shows nothing, and a window that somehow got
            // restored must not stay invisible.
            cloak(false);
        });
    }

    /// Whether the main window is currently shown (eframe shows it after the first paint).
    pub fn is_visible() -> bool {
        #[link(name = "user32")]
        extern "system" {
            fn IsWindowVisible(hwnd: isize) -> i32;
        }
        main().is_some_and(|h| unsafe { IsWindowVisible(h) } != 0)
    }

    /// Brings the window back (from the tray or from minimized) and focuses it.
    /// Safe to call from any thread.
    pub fn show() {
        let Some(h) = main() else { return };
        if CLOAKED.load(Ordering::Relaxed) {
            cloak(false);
        }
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
    pub fn main_window() -> Option<isize> {
        None
    }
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
    pub fn request_quit() -> bool {
        false
    }
    pub fn cloak(_: bool) {}
    pub fn finish_tray_start() {}
    pub fn round_corners() -> bool {
        false
    }
    pub fn set_border_color(_: u8, _: u8, _: u8) {}
    pub fn prepare_tray_start() {}
    pub fn is_visible() -> bool {
        true
    }
}

pub use imp::*;

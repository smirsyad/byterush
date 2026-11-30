//! System tray icon: keeps ByteRush reachable while its window is hidden.

use crate::engine::{Engine, TransferSummary};
use crate::i18n::{tr, trf};
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering::Relaxed};
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

thread_local! {
    // The icon lives on the UI thread (where its events are delivered) so quitting can remove it.
    static ICON: RefCell<Option<TrayIcon>> = const { RefCell::new(None) };
    // "When downloads finish" choices, and the choice they last showed.
    static AFTER_ITEMS: RefCell<(Vec<CheckMenuItem>, u8)> = const { RefCell::new((Vec::new(), 0)) };
}

/// What to do once every download has finished: 0 nothing, 1 sleep, 2 shut down. Chosen in
/// the tray menu; it runs once, then goes back to nothing.
static AFTER_DONE: AtomicU8 = AtomicU8::new(0);
/// A download ran since the choice was made (so "finished" means something).
static SEEN_ACTIVE: AtomicBool = AtomicBool::new(false);
static COUNTDOWN: AtomicBool = AtomicBool::new(false);
static LAST_ACTIVE: AtomicUsize = AtomicUsize::new(0);

/// The "When downloads finish" choice: 0 nothing, 1 sleep, 2 shut down.
pub fn after_done() -> u8 {
    AFTER_DONE.load(Relaxed)
}

pub fn set_after_done(mode: u8) {
    AFTER_DONE.store(mode, Relaxed);
    sync_after_done();
}

/// Shows the current "When downloads finish" choice in the menu. UI thread only.
pub fn sync_after_done() {
    let mode = AFTER_DONE.load(Relaxed);
    AFTER_ITEMS.with(|a| {
        let mut a = a.borrow_mut();
        if a.1 != mode || a.0.iter().enumerate().any(|(i, it)| it.is_checked() != (i as u8 == mode)) {
            for (i, it) in a.0.iter().enumerate() {
                it.set_checked(i as u8 == mode);
            }
            a.1 = mode;
        }
    });
}

/// Called with every transfer status: starts the 30-second countdown when the last download
/// finishes. The countdown cancels if the choice changes or a download starts again.
fn after_done_tick(active: usize) {
    LAST_ACTIVE.store(active, Relaxed);
    let mode = AFTER_DONE.load(Relaxed);
    if mode == 0 {
        return;
    }
    if active > 0 {
        SEEN_ACTIVE.store(true, Relaxed);
        return;
    }
    if !SEEN_ACTIVE.swap(false, Relaxed) || COUNTDOWN.swap(true, Relaxed) {
        return;
    }
    let title = if mode == 2 { tr("power.shutdown_soon") } else { tr("power.sleep_soon") };
    crate::notify::show(title.into(), tr("power.cancel_hint").into());
    std::thread::spawn(move || {
        for _ in 0..30 {
            std::thread::sleep(std::time::Duration::from_secs(1));
            if AFTER_DONE.load(Relaxed) != mode || LAST_ACTIVE.load(Relaxed) > 0 {
                COUNTDOWN.store(false, Relaxed);
                SEEN_ACTIVE.store(LAST_ACTIVE.load(Relaxed) > 0, Relaxed);
                return;
            }
        }
        AFTER_DONE.store(0, Relaxed);
        COUNTDOWN.store(false, Relaxed);
        power_action(mode);
    });
}

#[cfg(windows)]
fn power_action(mode: u8) {
    #[link(name = "powrprof", kind = "raw-dylib")]
    extern "system" {
        fn SetSuspendState(hibernate: u8, force: u8, wakeup_events_disabled: u8) -> u8;
    }
    match mode {
        // ByteRush saves its state when Windows shuts down (WM_ENDSESSION).
        2 => {
            let _ = std::process::Command::new("shutdown").args(["/s", "/t", "0"]).spawn();
        }
        1 => unsafe {
            SetSuspendState(0, 0, 0);
        },
        _ => {}
    }
}

#[cfg(not(windows))]
fn power_action(_mode: u8) {}

pub struct Tray {
    open: MenuItem,
    pause_all: MenuItem,
    resume_all: MenuItem,
    recent: Submenu,
    after: Submenu,
    recent_items: RefCell<Vec<MenuItem>>,
    quit: MenuItem,
}

impl Tray {
    /// Creates the tray icon. Must run on the UI thread; returns None if the system refuses.
    pub fn create(engine: Engine) -> Option<Self> {
        let open = MenuItem::with_id("open", tr("tray.open"), true, None);
        let pause_all = MenuItem::with_id("pause_all", tr("tray.pause_all"), true, None);
        let resume_all = MenuItem::with_id("resume_all", tr("tray.resume_all"), true, None);
        let recent = Submenu::new(tr("tray.recent"), true);
        let after = Submenu::new(tr("tray.after"), true);
        let choices = [
            CheckMenuItem::with_id("after:0", tr("tray.after_none"), true, true, None),
            CheckMenuItem::with_id("after:1", tr("tray.after_sleep"), true, false, None),
            CheckMenuItem::with_id("after:2", tr("tray.after_shutdown"), true, false, None),
        ];
        for c in &choices {
            after.append(c).ok()?;
        }
        AFTER_ITEMS.with(|a| *a.borrow_mut() = (choices.to_vec(), 0));
        let quit = MenuItem::with_id("quit", tr("tray.quit"), true, None);
        let menu = Menu::new();
        menu.append_items(&[
            &open,
            &PredefinedMenuItem::separator(),
            &pause_all,
            &resume_all,
            &recent,
            &after,
            &PredefinedMenuItem::separator(),
            &quit,
        ])
        .ok()?;
        let img = image::load_from_memory(include_bytes!("../../extension/icons/icon-32.png")).ok()?.into_rgba8();
        let (w, h) = img.dimensions();
        let icon = Icon::from_rgba(img.into_raw(), w, h).ok()?;
        let tray = TrayIconBuilder::new()
            .with_tooltip("ByteRush")
            .with_icon(icon)
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .build()
            .ok()?;
        ICON.with(|t| *t.borrow_mut() = Some(tray));

        // These run inside the tray's own window procedure, so they work even while the main
        // window is hidden and egui is not producing frames.
        TrayIconEvent::set_event_handler(Some(|e: TrayIconEvent| {
            let open = matches!(
                e,
                TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. }
                    | TrayIconEvent::DoubleClick { button: MouseButton::Left, .. }
            );
            if open {
                crate::win32::show();
            }
        }));
        MenuEvent::set_event_handler(Some(move |e: MenuEvent| match e.id.0.as_str() {
            "open" => crate::win32::show(),
            "pause_all" => engine.pause_all(),
            "resume_all" => engine.resume_all(),
            "after:0" => set_after_done(0),
            "after:1" => set_after_done(1),
            "after:2" => set_after_done(2),
            // Quit from the main window's message handler, not from inside this one.
            "quit" => {
                if !crate::win32::request_quit() {
                    quit_now(&engine)
                }
            }
            id => {
                if let Some(path) = id.strip_prefix("recent:").and_then(|n| n.parse().ok()).and_then(|n| engine.file_path(n)) {
                    let _ = open::that(path);
                }
            }
        }));
        let tray = Self { open, pause_all, resume_all, recent, after, recent_items: RefCell::new(Vec::new()), quit };
        tray.set_recent(&[]);
        Some(tray)
    }

    /// Updates the menu text after a language change.
    pub fn relabel(&self) {
        self.open.set_text(tr("tray.open"));
        self.pause_all.set_text(tr("tray.pause_all"));
        self.resume_all.set_text(tr("tray.resume_all"));
        self.recent.set_text(tr("tray.recent"));
        self.after.set_text(tr("tray.after"));
        AFTER_ITEMS.with(|a| {
            let a = a.borrow();
            for (it, key) in a.0.iter().zip(["tray.after_none", "tray.after_sleep", "tray.after_shutdown"]) {
                it.set_text(tr(key));
            }
        });
        self.quit.set_text(tr("tray.quit"));
    }

    /// Fills "Recent downloads" with the newest finished files (click one to open it).
    pub fn set_recent(&self, files: &[(u64, String)]) {
        let mut items = self.recent_items.borrow_mut();
        for item in items.drain(..) {
            let _ = self.recent.remove(&item);
        }
        for (id, name) in files {
            // "&" marks a keyboard shortcut in Windows menus; "&&" shows one "&".
            let mut label: String = name.chars().take(48).collect();
            if name.chars().count() > 48 {
                label.push('…');
            }
            items.push(MenuItem::with_id(format!("recent:{id}"), label.replace('&', "&&"), true, None));
        }
        if items.is_empty() {
            items.push(MenuItem::with_id("recent:none", tr("tray.recent_none"), false, None));
        }
        for item in items.iter() {
            let _ = self.recent.append(item);
        }
    }
}

/// Newest transfer summary not yet applied, and the tooltip text shown.
static PENDING: std::sync::Mutex<Option<TransferSummary>> = std::sync::Mutex::new(None);
static SHOWN: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

/// Tooltip text: "ByteRush" when idle, the status while downloading, e.g.
/// "2 downloading · 45% · 3.2 MB/s". Windows 11 puts the app name in front of the tooltip in
/// the icon's accessible name, so screen readers hear "ByteRush, 2 downloading…"; repeating
/// the name in the tooltip made them say it twice.
pub fn status_text(s: &TransferSummary) -> String {
    if s.active == 0 {
        return "ByteRush".into();
    }
    let speed = crate::util::format_speed(s.speed);
    if s.sizes_known && s.total > 0 {
        let percent = ((s.done as f64 / s.total as f64) * 100.0).floor().clamp(0.0, 100.0) as u32;
        trf("tray.tip_progress", &[("n", &s.active), ("percent", &percent), ("speed", &speed)])
    } else {
        trf("tray.tip_active", &[("n", &s.active), ("speed", &speed)])
    }
}

/// Hands a new transfer summary to the UI thread (from any thread), where `apply_status`
/// updates the tray tooltip and the taskbar button's progress.
pub fn set_status(summary: TransferSummary) {
    after_done_tick(summary.active);
    *PENDING.lock().unwrap() = Some(summary);
    crate::win32::post_tray_status();
}

/// UI thread: applies the newest summary to the tray tooltip and taskbar progress.
pub fn apply_status() {
    let Some(s) = PENDING.lock().unwrap().take() else { return };
    let progress = match s.active {
        0 => None,
        _ if s.sizes_known && s.total > 0 => Some((s.done, s.total)),
        _ => Some((0, 0)),
    };
    crate::win32::set_taskbar_progress(progress);
    crate::win32::set_taskbar_badge(s.active);
    let text = status_text(&s);
    if *SHOWN.lock().unwrap() == text {
        return;
    }
    ICON.with(|t| {
        if let Some(icon) = t.borrow().as_ref() {
            if icon.set_tooltip(Some(&text)).is_ok() {
                *SHOWN.lock().unwrap() = text;
            }
        }
    });
}

/// Saves state, removes the tray icon and exits. Used when the window may be hidden and
/// getting no frames (tray Quit, session end, installer). Call it from the main window's
/// message handler (see `win32::request_quit`), not from the tray menu's.
pub fn quit_now(engine: &Engine) {
    engine.shutdown();
    ICON.with(|t| drop(t.borrow_mut().take()));
    std::process::exit(0);
}

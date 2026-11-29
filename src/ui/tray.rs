//! System tray icon: keeps ByteRush reachable while its window is hidden.

use crate::engine::{Engine, TransferSummary};
use crate::i18n::{tr, trf};
use std::cell::RefCell;
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

thread_local! {
    // The icon lives on the UI thread (where its events are delivered) so quitting can remove it.
    static ICON: RefCell<Option<TrayIcon>> = const { RefCell::new(None) };
}

pub struct Tray {
    open: MenuItem,
    pause_all: MenuItem,
    resume_all: MenuItem,
    recent: Submenu,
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
        let quit = MenuItem::with_id("quit", tr("tray.quit"), true, None);
        let menu = Menu::new();
        menu.append_items(&[
            &open,
            &PredefinedMenuItem::separator(),
            &pause_all,
            &resume_all,
            &recent,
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
        let tray = Self { open, pause_all, resume_all, recent, recent_items: RefCell::new(Vec::new()), quit };
        tray.set_recent(&[]);
        Some(tray)
    }

    /// Updates the menu text after a language change.
    pub fn relabel(&self) {
        self.open.set_text(tr("tray.open"));
        self.pause_all.set_text(tr("tray.pause_all"));
        self.resume_all.set_text(tr("tray.resume_all"));
        self.recent.set_text(tr("tray.recent"));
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

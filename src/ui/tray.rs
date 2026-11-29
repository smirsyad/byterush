//! System tray icon: keeps ByteRush reachable while its window is hidden.

use crate::engine::{Engine, TransferSummary};
use crate::i18n::{tr, trf};
use std::cell::RefCell;
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

thread_local! {
    // The icon lives on the UI thread (where its events are delivered) so quitting can remove it.
    static ICON: RefCell<Option<TrayIcon>> = const { RefCell::new(None) };
}

pub struct Tray {
    open: MenuItem,
    quit: MenuItem,
}

impl Tray {
    /// Creates the tray icon. Must run on the UI thread; returns None if the system refuses.
    pub fn create(engine: Engine) -> Option<Self> {
        let open = MenuItem::with_id("open", tr("tray.open"), true, None);
        let quit = MenuItem::with_id("quit", tr("tray.quit"), true, None);
        let menu = Menu::new();
        menu.append_items(&[&open, &PredefinedMenuItem::separator(), &quit]).ok()?;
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
            // Quit from the main window's message handler, not from inside this one.
            "quit" => {
                if !crate::win32::request_quit() {
                    quit_now(&engine)
                }
            }
            _ => {}
        }));
        Some(Self { open, quit })
    }

    /// Updates the menu text after a language change.
    pub fn relabel(&self) {
        self.open.set_text(tr("tray.open"));
        self.quit.set_text(tr("tray.quit"));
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

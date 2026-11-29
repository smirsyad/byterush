//! System tray icon: keeps ByteRush reachable while its window is hidden.

use crate::engine::Engine;
use crate::i18n::tr;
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

/// Saves state, removes the tray icon and exits. Used when the window may be hidden and
/// getting no frames (tray Quit, session end, installer). Call it from the main window's
/// message handler (see `win32::request_quit`), not from the tray menu's.
pub fn quit_now(engine: &Engine) {
    engine.shutdown();
    ICON.with(|t| drop(t.borrow_mut().take()));
    std::process::exit(0);
}

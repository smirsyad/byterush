//! Windows desktop notifications (toasts) for finished, failed and queue events while
//! ByteRush isn't in front.
//!
//! Toasts need an AppUserModelID. ByteRush ships as a plain .exe without an installer, so
//! `init` registers its ID for the current user (HKCU\Software\Classes\AppUserModelId), with a
//! display name and icon. That is how Microsoft's toolkit handles unpackaged apps, and it makes
//! toasts show "ByteRush" and its logo instead of a generic source.

pub const APP_ID: &str = "ByteRush.DownloadManager";

#[cfg(windows)]
mod imp {
    use super::APP_ID;
    use std::path::PathBuf;

    #[link(name = "shell32")]
    extern "system" {
        fn SetCurrentProcessExplicitAppUserModelID(app_id: *const u16) -> i32;
    }

    fn icon_path() -> Option<PathBuf> {
        let dir = directories::ProjectDirs::from("app", "ByteRush", "ByteRush")?.data_dir().to_path_buf();
        std::fs::create_dir_all(&dir).ok()?;
        Some(dir.join("notification-icon.png"))
    }

    /// Registers the app ID (name + icon) and adopts it for this process. Call before the
    /// window is created so the taskbar button uses the same identity.
    pub fn init() {
        let icon = icon_path();
        if let Some(path) = &icon {
            let bytes = include_bytes!("../assets/icon-256.png");
            if std::fs::metadata(path).map(|m| m.len() != bytes.len() as u64).unwrap_or(true) {
                let _ = std::fs::write(path, bytes);
            }
        }
        let hkcu = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER);
        if let Ok((key, _)) = hkcu.create_subkey(format!(r"Software\Classes\AppUserModelId\{APP_ID}")) {
            let _ = key.set_value("DisplayName", &"ByteRush");
            if let Some(path) = &icon {
                let _ = key.set_value("IconUri", &path.display().to_string());
            }
        }
        let wide: Vec<u16> = APP_ID.encode_utf16().chain(std::iter::once(0)).collect();
        unsafe { SetCurrentProcessExplicitAppUserModelID(wide.as_ptr()) };
    }

    /// Shows a toast. Clicking it brings the ByteRush window back. Runs on its own thread so
    /// the UI never waits on the notification system.
    pub fn show(title: String, body: String) {
        show_with(title, body, None);
    }

    /// Like `show`, with "Open" and "Show in folder" buttons for a finished file.
    pub fn show_with(title: String, body: String, file: Option<super::FileButtons>) {
        std::thread::spawn(move || {
            use tauri_winrt_notification::{Sound, Toast};
            let mut toast = Toast::new(APP_ID).title(&title).text1(&body).sound(Some(Sound::Default));
            let path = file.as_ref().map(|f| f.path.clone());
            if let Some(f) = &file {
                toast = toast.add_button(&f.open, "open").add_button(&f.folder, "folder");
            }
            let shown = toast
                .on_activated(move |action| {
                    match (action.as_deref(), &path) {
                        (Some("open"), Some(p)) => {
                            let _ = open::that(p);
                        }
                        (Some("folder"), Some(p)) => crate::util::reveal_in_folder(p),
                        // The notification itself: bring the window back.
                        _ => crate::win32::show(),
                    }
                    Ok(())
                })
                .show();
            if shown.is_ok() {
                // Keep the toast object (and its click handler) alive while it is on screen.
                std::thread::sleep(std::time::Duration::from_secs(25));
            }
        });
    }
}

/// Links a "Download with ByteRush?" notification was clicked for, waiting for the app.
static OFFER: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
static OFFER_WAKE: std::sync::OnceLock<Box<dyn Fn() + Send + Sync>> = std::sync::OnceLock::new();

/// How the app is woken when an offer is accepted.
pub fn set_offer_wake(f: impl Fn() + Send + Sync + 'static) {
    let _ = OFFER_WAKE.set(Box::new(f));
}

/// Links from an accepted offer, once.
pub fn take_offer() -> Option<String> {
    OFFER.lock().unwrap().take()
}

#[cfg(windows)]
/// Offers to download copied links: clicking the notification or its button brings ByteRush
/// forward with the links in the New download dialog.
pub fn show_offer(title: String, body: String, button: String, links: String) {
    std::thread::spawn(move || {
        use tauri_winrt_notification::Toast;
        let shown = Toast::new(APP_ID)
            .title(&title)
            .text1(&body)
            .sound(None)
            .add_button(&button, "download")
            .on_activated(move |_| {
                *OFFER.lock().unwrap() = Some(links.clone());
                crate::win32::show();
                if let Some(f) = OFFER_WAKE.get() {
                    f();
                }
                Ok(())
            })
            .show();
        if shown.is_ok() {
            std::thread::sleep(std::time::Duration::from_secs(25));
        }
    });
}

#[cfg(not(windows))]
pub fn show_offer(_title: String, _body: String, _button: String, _links: String) {}

#[cfg(not(windows))]
mod imp {
    pub fn init() {}
    pub fn show(_title: String, _body: String) {}
    pub fn show_with(_title: String, _body: String, _file: Option<super::FileButtons>) {}
}

pub use imp::*;

/// A finished file's notification buttons: its path and the button labels.
pub struct FileButtons {
    pub path: std::path::PathBuf,
    pub open: String,
    pub folder: String,
}

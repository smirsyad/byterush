//! "Start with Windows": a per-user Run entry that launches ByteRush with `--autostart` at
//! sign-in. No admin rights needed, and it shows up (and can be switched off) in Task
//! Manager's Startup apps and in Settings > Apps > Startup.
//!
//! Windows records a switch-off made there in Explorer's StartupApproved key without
//! touching the Run entry, so `is_enabled` reads both.

/// Command-line flag the Run entry passes, so the app knows it was started at sign-in.
pub const FLAG: &str = "--autostart";

#[cfg(windows)]
mod imp {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;

    const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
    /// Also removed by the uninstaller (installer/byterush.iss).
    const VALUE: &str = "ByteRush";

    fn command() -> Option<String> {
        let exe = std::env::current_exe().ok()?;
        Some(format!("\"{}\" {}", exe.display(), super::FLAG))
    }

    /// True when the Run entry exists and hasn't been switched off in Task Manager/Settings.
    pub fn is_enabled() -> bool {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let present = hkcu.open_subkey(RUN).and_then(|k| k.get_raw_value(VALUE)).is_ok();
        // StartupApproved data starts with a flag byte: even = enabled, odd = disabled.
        let disabled = hkcu
            .open_subkey(APPROVED)
            .and_then(|k| k.get_raw_value(VALUE))
            .is_ok_and(|v| v.bytes.first().is_some_and(|b| b & 1 == 1));
        present && !disabled
    }

    /// Adds or removes the Run entry. Turning it on also clears an earlier switch-off made in
    /// Task Manager, since the user has just asked for it again here.
    pub fn set(enabled: bool) -> std::io::Result<()> {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        if let Ok(k) = hkcu.open_subkey_with_flags(APPROVED, winreg::enums::KEY_SET_VALUE) {
            let _ = k.delete_value(VALUE);
        }
        if enabled {
            let cmd = command().ok_or_else(|| std::io::Error::other("executable path unknown"))?;
            let (k, _) = hkcu.create_subkey(RUN)?;
            k.set_value(VALUE, &cmd)
        } else {
            match hkcu.open_subkey_with_flags(RUN, winreg::enums::KEY_SET_VALUE) {
                Ok(k) => match k.delete_value(VALUE) {
                    Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
                    _ => Ok(()),
                },
                Err(_) => Ok(()),
            }
        }
    }

    /// At startup: points an existing entry at this executable (the portable build may have
    /// been moved) and returns whether starting with Windows is actually on.
    pub fn refresh() -> bool {
        let on = is_enabled();
        if on {
            let current = RegKey::predef(HKEY_CURRENT_USER)
                .open_subkey(RUN)
                .and_then(|k| k.get_value::<String, _>(VALUE))
                .ok();
            if current != command() {
                let _ = set(true);
            }
        }
        on
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn is_enabled() -> bool {
        false
    }
    pub fn set(_enabled: bool) -> std::io::Result<()> {
        Ok(())
    }
    pub fn refresh() -> bool {
        false
    }
}

pub use imp::*;

/// True when this process was started by the Run entry at sign-in.
pub fn launched_at_sign_in() -> bool {
    std::env::args().any(|a| a == FLAG)
}

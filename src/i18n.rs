//! Localization. UI text lives in `locales/<lang>.json` (embedded at build time);
//! `tr("key")` returns the text in the current language, falling back to English.
//! Placeholders look like `{name}` and are filled by `trf`.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fmt::Display;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Language {
    #[default]
    System,
    En,
    Id,
    Es,
    De,
    Fr,
    ZhCn,
    Ja,
}

impl Language {
    pub const ALL: [Language; 8] = [
        Language::System,
        Language::En,
        Language::Id,
        Language::Es,
        Language::De,
        Language::Fr,
        Language::ZhCn,
        Language::Ja,
    ];

    /// The language's own name (shown untranslated so people can find theirs).
    pub fn native_name(self) -> &'static str {
        match self {
            Language::System => "",
            Language::En => "English",
            Language::Id => "Bahasa Indonesia",
            Language::Es => "Español",
            Language::De => "Deutsch",
            Language::Fr => "Français",
            Language::ZhCn => "简体中文",
            Language::Ja => "日本語",
        }
    }

    fn source(self) -> &'static str {
        match self {
            Language::System | Language::En => include_str!("../locales/en.json"),
            Language::Id => include_str!("../locales/id.json"),
            Language::Es => include_str!("../locales/es.json"),
            Language::De => include_str!("../locales/de.json"),
            Language::Fr => include_str!("../locales/fr.json"),
            Language::ZhCn => include_str!("../locales/zh-CN.json"),
            Language::Ja => include_str!("../locales/ja.json"),
        }
    }

    /// Replaces `System` with the language detected from the OS.
    pub fn resolve(self) -> Language {
        match self {
            Language::System => detect(),
            other => other,
        }
    }
}

fn detect() -> Language {
    let loc = sys_locale::get_locale().unwrap_or_default().to_lowercase();
    let prefix = |p: &str| loc.starts_with(p);
    if prefix("id") || prefix("in") {
        Language::Id
    } else if prefix("es") {
        Language::Es
    } else if prefix("de") {
        Language::De
    } else if prefix("fr") {
        Language::Fr
    } else if prefix("zh") {
        Language::ZhCn
    } else if prefix("ja") {
        Language::Ja
    } else {
        Language::En
    }
}

type Table = HashMap<String, String>;

fn tables() -> &'static HashMap<Language, Table> {
    static TABLES: OnceLock<HashMap<Language, Table>> = OnceLock::new();
    TABLES.get_or_init(|| {
        Language::ALL
            .iter()
            .filter(|l| **l != Language::System)
            .map(|l| {
                let table: Table = serde_json::from_str(l.source())
                    .unwrap_or_else(|e| panic!("locale {l:?} is not valid JSON: {e}"));
                (*l, table)
            })
            .collect()
    })
}

static CURRENT: AtomicUsize = AtomicUsize::new(1); // Language::En

pub fn set_language(lang: Language) {
    let resolved = lang.resolve();
    let idx = Language::ALL.iter().position(|l| *l == resolved).unwrap_or(1);
    CURRENT.store(idx, Ordering::Relaxed);
}

pub fn current() -> Language {
    Language::ALL[CURRENT.load(Ordering::Relaxed)]
}

/// Text for `key` in the current language.
pub fn tr(key: &str) -> &'static str {
    let t = tables();
    t.get(&current())
        .and_then(|table| table.get(key))
        .or_else(|| t[&Language::En].get(key))
        .map(String::as_str)
        .unwrap_or("⟨missing text⟩")
}

/// Text for `key` with `{placeholders}` filled in.
pub fn trf(key: &str, args: &[(&str, &dyn Display)]) -> String {
    let mut s = tr(key).to_string();
    for (name, value) in args {
        s = s.replace(&format!("{{{name}}}"), &value.to_string());
    }
    s
}

/// Installs the default fonts plus Windows' CJK fonts (when present) as fallbacks, so
/// Chinese/Japanese UI text and file names render. The current language's font comes first.
///
/// Font files are memory-mapped, not read: the CJK fonts are 15-20 MB each, and mapped pages
/// are file-backed (shared, reloadable) instead of ByteRush's private memory. Each file is
/// mapped once per run and kept, since egui holds on to the bytes.
fn map_font(path: &std::path::Path) -> Option<&'static [u8]> {
    use std::collections::HashMap;
    use std::sync::Mutex;
    static MAPS: Mutex<Option<HashMap<std::path::PathBuf, &'static [u8]>>> = Mutex::new(None);
    let mut maps = MAPS.lock().ok()?;
    let maps = maps.get_or_insert_with(HashMap::new);
    if let Some(bytes) = maps.get(path) {
        return Some(bytes);
    }
    let file = std::fs::File::open(path).ok()?;
    // Safety: system font files aren't modified while in use (Windows locks installed fonts).
    let map = unsafe { memmap2::Mmap::map(&file) }.ok()?;
    let bytes: &'static [u8] = &**Box::leak(Box::new(map));
    maps.insert(path.to_path_buf(), bytes);
    Some(bytes)
}

pub fn install_fonts(ctx: &egui::Context, lang: Language) {
    use egui::{FontData, FontDefinitions, FontFamily, FontTweak};
    let mut fonts = FontDefinitions::default();
    let dir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
    // Windows' own UI font first, so the app looks native: Segoe UI Variable (Windows 11),
    // else Segoe UI (Windows 10). egui's bundled fonts stay as fallbacks (symbols, emoji).
    let ui_font = [("SegUIVar.ttf", 0.0f32), ("segoeui.ttf", 0.0)]
        .iter()
        .find_map(|(file, offset)| map_font(&std::path::Path::new(&dir).join("Fonts").join(file)).map(|bytes| (bytes, *offset)));
    if let Some((bytes, offset)) = ui_font {
        let tweak = FontTweak { y_offset_factor: offset, ..Default::default() };
        fonts.font_data.insert("segoe".into(), std::sync::Arc::new(FontData::from_static(bytes).tweak(tweak)));
        fonts.families.entry(FontFamily::Proportional).or_default().insert(0, "segoe".into());
    }
    // (file, downward nudge as a fraction of the font size). Each font's vertical metrics
    // differ from egui's Latin font, so each gets its own offset to share the same line.
    let chinese: &[(&str, f32)] = &[("msyh.ttc", -0.06), ("Deng.ttf", -0.06), ("simsun.ttc", 0.12)];
    let japanese: &[(&str, f32)] = &[("YuGothM.ttc", 0.26), ("meiryo.ttc", 0.08), ("msgothic.ttc", 0.12)];
    let order = if lang == Language::Ja { [japanese, chinese] } else { [chinese, japanese] };
    for (i, candidates) in order.iter().enumerate() {
        let found = candidates
            .iter()
            .find_map(|(file, offset)| map_font(&std::path::Path::new(&dir).join("Fonts").join(file)).map(|bytes| (bytes, *offset)));
        if let Some((bytes, offset)) = found {
            let name = format!("cjk-{i}");
            let tweak = FontTweak { y_offset_factor: offset, ..Default::default() };
            fonts
                .font_data
                .insert(name.clone(), std::sync::Arc::new(FontData::from_static(bytes).tweak(tweak)));
            for family in [FontFamily::Proportional, FontFamily::Monospace] {
                fonts.families.entry(family).or_default().push(name.clone());
            }
        }
    }
    ctx.set_fonts(fonts);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn placeholders(s: &str) -> Vec<String> {
        let mut out: Vec<String> = s
            .split('{')
            .skip(1)
            .filter_map(|p| p.split_once('}').map(|(name, _)| name.to_string()))
            .collect();
        out.sort();
        out
    }

    #[test]
    fn every_locale_has_every_key_with_matching_placeholders() {
        let t = tables();
        let en = &t[&Language::En];
        for lang in Language::ALL.iter().filter(|l| **l != Language::System) {
            let table = &t[lang];
            for (key, text) in en {
                let other = table
                    .get(key)
                    .unwrap_or_else(|| panic!("{lang:?} is missing \"{key}\""));
                assert_eq!(placeholders(text), placeholders(other), "{lang:?} placeholders differ for \"{key}\"");
                assert!(!other.trim().is_empty(), "{lang:?} has empty text for \"{key}\"");
            }
            for key in table.keys() {
                assert!(en.contains_key(key), "{lang:?} has unknown key \"{key}\"");
            }
        }
    }

    #[test]
    fn placeholders_are_filled() {
        set_language(Language::En);
        assert_eq!(trf("toast.added_n", &[("n", &3)]), "Added 3 downloads");
    }
}

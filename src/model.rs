use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub const MAIN_QUEUE: u64 = 1;
pub const OPEN_END: u64 = u64::MAX;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Category {
    Compressed,
    Documents,
    Music,
    Programs,
    Video,
    Images,
    Other,
}

impl Category {
    pub const ALL: [Category; 7] = [
        Category::Compressed,
        Category::Documents,
        Category::Music,
        Category::Programs,
        Category::Video,
        Category::Images,
        Category::Other,
    ];

    /// The subfolder of the download folder this type goes into when sorting by type.
    /// Other files stay in the download folder itself.
    pub fn folder(self) -> Option<&'static str> {
        match self {
            Category::Compressed => Some("Compressed"),
            Category::Documents => Some("Documents"),
            Category::Music => Some("Music"),
            Category::Programs => Some("Programs"),
            Category::Video => Some("Video"),
            Category::Images => Some("Images"),
            Category::Other => None,
        }
    }

    pub fn from_file_name(name: &str) -> Self {
        let Some((_, ext)) = name.rsplit_once('.') else {
            return Category::Other;
        };
        match ext.to_ascii_lowercase().as_str() {
            "zip" | "rar" | "7z" | "tar" | "gz" | "bz2" | "xz" | "tgz" | "zst" | "iso" | "cab"
            | "lz" | "lzma" => Category::Compressed,
            "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "txt" | "rtf" | "odt"
            | "ods" | "odp" | "epub" | "csv" | "md" => Category::Documents,
            "mp3" | "wav" | "flac" | "aac" | "ogg" | "m4a" | "wma" | "opus" | "aiff" => {
                Category::Music
            }
            "exe" | "msi" | "apk" | "dmg" | "pkg" | "deb" | "rpm" | "appimage" | "bat" | "sh"
            | "jar" | "msix" => Category::Programs,
            "mp4" | "mkv" | "avi" | "mov" | "wmv" | "flv" | "webm" | "m4v" | "mpg" | "mpeg"
            | "3gp" | "ts" => Category::Video,
            "jpg" | "jpeg" | "png" | "gif" | "bmp" | "webp" | "svg" | "tiff" | "ico" | "heic"
            | "psd" => Category::Images,
            _ => Category::Other,
        }
    }

    pub fn label(self) -> &'static str {
        crate::i18n::tr(match self {
            Category::Compressed => "cat.compressed",
            Category::Documents => "cat.documents",
            Category::Music => "cat.music",
            Category::Programs => "cat.programs",
            Category::Video => "cat.video",
            Category::Images => "cat.images",
            Category::Other => "cat.other",
        })
    }

    pub fn icon(self) -> &'static str {
        match self {
            Category::Compressed => "📦",
            Category::Documents => "📄",
            Category::Music => "🎵",
            Category::Programs => "💾",
            Category::Video => "🎬",
            Category::Images => "🖼",
            Category::Other => "📎",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Status {
    Stopped,
    Connecting,
    Downloading,
    Completed,
    Failed(String),
}

/// A byte range of the target file. `end` is exclusive; `OPEN_END` means unknown length.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Segment {
    pub start: u64,
    pub end: u64,
    pub downloaded: u64,
}

impl Segment {
    pub fn pos(&self) -> u64 {
        self.start + self.downloaded
    }
    pub fn is_open(&self) -> bool {
        self.end == OPEN_END
    }
    pub fn remaining(&self) -> u64 {
        if self.is_open() {
            u64::MAX
        } else {
            self.end.saturating_sub(self.pos())
        }
    }
    pub fn is_done(&self) -> bool {
        !self.is_open() && self.pos() >= self.end
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DownloadRecord {
    pub id: u64,
    pub url: String,
    pub file_name: String,
    pub save_dir: PathBuf,
    pub total_size: Option<u64>,
    pub resumable: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub segments: Vec<Segment>,
    pub status: Status,
    pub added_at: i64,
    pub completed_at: Option<i64>,
    pub connections: u8,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub speed_limit_kbps: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queue_id: Option<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub headers: Headers,
    /// Checksum the user expects (lower-case hex), checked when the download finishes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checksum: Option<String>,
    /// Result of that check.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checksum_ok: Option<bool>,
    /// Where `checksum` was found (None: typed in by the user).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checksum_source: Option<ChecksumSource>,
    /// The finished file is being hashed right now.
    #[serde(skip)]
    pub checksum_checking: bool,
    /// No checksum yet, and ByteRush may still find one (from the server's headers or a
    /// published checksum file). Not saved: after a restart, no new lookups start.
    #[serde(skip)]
    pub checksum_lookup: bool,
}

/// Where a download's expected checksum came from when ByteRush found it by itself.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ChecksumSource {
    /// The server's own headers on the download.
    Server,
    /// The SHA-256 GitHub publishes for a release asset.
    GitHub,
    /// A checksum file next to the download (its name, e.g. "SHA256SUMS").
    File(String),
    /// Shown on the page the link came from (found by the browser extension).
    Page,
}

/// Extra request headers, e.g. a browser session's cookie and referer.
pub type Headers = Vec<(String, String)>;

fn is_zero(v: &u64) -> bool {
    *v == 0
}

impl DownloadRecord {
    pub fn path(&self) -> PathBuf {
        self.save_dir.join(&self.file_name)
    }
    pub fn downloaded(&self) -> u64 {
        // Finished downloads drop their part map; their size is the amount downloaded.
        match (&self.status, self.total_size) {
            (Status::Completed, Some(total)) => total,
            _ => self.segments.iter().map(|s| s.downloaded).sum(),
        }
    }
    pub fn category(&self) -> Category {
        Category::from_file_name(&self.file_name)
    }
    pub fn host(&self) -> String {
        url::Url::parse(&self.url)
            .ok()
            .and_then(|u| u.host_str().map(str::to_owned))
            .unwrap_or_default()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Schedule {
    pub enabled: bool,
    pub start_h: u8,
    pub start_m: u8,
    pub stop_enabled: bool,
    pub stop_h: u8,
    pub stop_m: u8,
    /// Monday first.
    pub days: [bool; 7],
}

impl Default for Schedule {
    fn default() -> Self {
        Self {
            enabled: false,
            start_h: 2,
            start_m: 0,
            stop_enabled: false,
            stop_h: 7,
            stop_m: 0,
            days: [true; 7],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Queue {
    pub id: u64,
    pub name: String,
    pub max_concurrent: usize,
    #[serde(default)]
    pub schedule: Schedule,
    /// Shared by all of this queue's running downloads (KB/s, 0 = none).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub speed_limit_kbps: u64,
    #[serde(skip)]
    pub active: bool,
    #[serde(skip)]
    pub last_start_key: Option<i64>,
    #[serde(skip)]
    pub last_stop_key: Option<i64>,
}

impl Queue {
    pub fn new(id: u64, name: &str) -> Self {
        Self {
            id,
            name: name.to_string(),
            max_concurrent: 2,
            schedule: Schedule::default(),
            speed_limit_kbps: 0,
            active: false,
            last_start_key: None,
            last_stop_key: None,
        }
    }

    /// The name to show: the built-in queue is translated until the user renames it.
    pub fn display_name(&self) -> &str {
        if self.id == MAIN_QUEUE && self.name == "Main queue" {
            crate::i18n::tr("q.main_name")
        } else {
            &self.name
        }
    }
}

/// What downloads do on a metered connection or on battery power.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Default)]
pub enum PowerAction {
    #[default]
    Continue,
    /// Limited to 1 MB/s overall.
    SlowDown,
    Pause,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CloseAction {
    /// Ask the first time (and every time, unless the user ticks "remember").
    Ask,
    /// Hide to the system tray; downloads keep running.
    Tray,
    Quit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ThemeId {
    /// Graphite or Daylight, following the OS setting.
    System,
    #[serde(alias = "Dark")]
    Graphite,
    Midnight,
    Abyss,
    Ember,
    #[serde(alias = "Light")]
    Daylight,
    Paper,
    Frost,
    Contrast,
}

impl ThemeId {
    pub const ALL: [ThemeId; 9] = [
        ThemeId::System,
        ThemeId::Graphite,
        ThemeId::Midnight,
        ThemeId::Abyss,
        ThemeId::Ember,
        ThemeId::Daylight,
        ThemeId::Paper,
        ThemeId::Frost,
        ThemeId::Contrast,
    ];

    pub fn label(self) -> &'static str {
        crate::i18n::tr(match self {
            ThemeId::System => "theme.system",
            ThemeId::Graphite => "theme.graphite",
            ThemeId::Midnight => "theme.midnight",
            ThemeId::Abyss => "theme.abyss",
            ThemeId::Ember => "theme.ember",
            ThemeId::Daylight => "theme.daylight",
            ThemeId::Paper => "theme.paper",
            ThemeId::Frost => "theme.frost",
            ThemeId::Contrast => "theme.contrast",
        })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub download_dir: PathBuf,
    pub connections: u8,
    pub speed_limit_enabled: bool,
    pub speed_limit_kbps: u64,
    pub max_retries: u32,
    pub theme: ThemeId,
    pub accent: usize,
    pub anim_speed: f32,
    pub reduce_motion: bool,
    pub notify: bool,
    pub integration: bool,
    pub port: u16,
    pub language: crate::i18n::Language,
    /// Hide the OS title bar and put window controls in the app's own top bar.
    pub compact_titlebar: bool,
    /// What the window's close button does.
    pub close_action: CloseAction,
    /// Windows notifications for finished/failed downloads while ByteRush isn't in front.
    pub desktop_notify: bool,
    /// Launch at sign-in (HKCU Run entry, see `autostart`). Re-read from the registry at
    /// startup, so turning it off in Task Manager is reflected here.
    pub start_with_windows: bool,
    /// When launched at sign-in, start in the tray instead of showing the window.
    pub start_minimized: bool,
    /// Where the window was (last normal position and size, in points) and whether it was
    /// maximized, restored at the next start.
    pub window: Option<WindowPlacement>,
    /// Remove finished downloads from the list after this many days (0 = never). Files stay.
    pub auto_clear_days: u32,
    /// The first-run checklist on the empty list was completed or skipped.
    pub onboarding_done: bool,
    /// List columns after Name: order, widths and visibility. Empty = the default layout.
    pub columns: Vec<ColumnPref>,
    /// Smaller list rows (one line per download).
    pub compact_rows: bool,
    /// Offer to download links to files copied in other apps.
    pub clipboard_watch: bool,
    /// Save new downloads into subfolders by file type (Video, Music, Documents...).
    pub sort_by_type: bool,
    /// Look for a newer ByteRush release on GitHub (at start, then daily).
    pub check_updates: bool,
    /// Interface zoom (Ctrl + / Ctrl - / Ctrl 0), 1.0 = 100%.
    pub ui_zoom: f32,
    /// Height of the details panel (drag its top edge).
    pub details_h: f32,
    /// The details panel's last tab (Info, Connections, Log).
    pub details_tab: usize,
    /// The fastest total speed seen (bytes/s), for the "New best" moment.
    pub best_speed: f64,
    /// Date groups folded away in the list (bit 0 Today, 1 Yesterday, 2 This week, 3 Earlier).
    pub collapsed_groups: u8,
    /// Confetti when a download over 1 GB or a whole queue finishes.
    pub celebrate: bool,
    /// Continue downloads that stopped because the network went away, once it's back.
    pub auto_resume: bool,
    /// Try downloads that failed on a server error (5xx, rate limited) again a few minutes later.
    pub retry_failed: bool,
    /// How many times (then it stays failed).
    pub retry_max: u32,
    /// Unpack finished archives (.zip, .7z, .tar, .tar.gz) into a folder named after them.
    pub auto_extract: bool,
    /// Delete the archive once it was unpacked.
    pub delete_after_extract: bool,
    pub on_metered: PowerAction,
    pub on_battery: PowerAction,
    /// When a new download's file already exists: replace it (else keep both, renaming).
    pub replace_existing: bool,
    /// Scan finished downloads with Microsoft Defender.
    pub scan_downloads: bool,
    /// Look for a download's published checksum (server headers, GitHub, checksum files next to
    /// it) and check the file against it when it finishes.
    pub find_checksums: bool,
    /// A speed limit for set hours (e.g. while you work). With the overall limit on too, the
    /// lower one applies.
    pub timed_limit: TimedLimit,
    /// Folder names for "sort by type", by the default name ("Video" → "Videos"). Missing or
    /// empty: the default.
    pub type_folders: std::collections::BTreeMap<String, String>,
}

/// A speed limit that applies at set hours on set days.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TimedLimit {
    pub enabled: bool,
    pub from_h: u8,
    pub from_m: u8,
    pub to_h: u8,
    pub to_m: u8,
    pub kbps: u64,
    /// Monday first. For hours past midnight (22:00–06:00), the day it starts on.
    pub days: [bool; 7],
}

impl Default for TimedLimit {
    fn default() -> Self {
        Self { enabled: false, from_h: 9, from_m: 0, to_h: 18, to_m: 0, kbps: 2048, days: [true, true, true, true, true, false, false] }
    }
}

impl TimedLimit {
    /// Whether it applies at `minute` of the day (0–1439) on weekday `day` (Monday = 0).
    pub fn active_at(&self, day: usize, minute: u16) -> bool {
        let from = self.from_h as u16 * 60 + self.from_m as u16;
        let to = self.to_h as u16 * 60 + self.to_m as u16;
        if !self.enabled || from == to {
            return false;
        }
        if from < to {
            self.days[day % 7] && minute >= from && minute < to
        } else {
            // Past midnight: the evening part counts for today, the morning part for yesterday.
            (self.days[day % 7] && minute >= from) || (self.days[(day + 6) % 7] && minute < to)
        }
    }

    /// Whether it applies right now (local time).
    pub fn active_now(&self) -> bool {
        use chrono::{Datelike, Timelike};
        let now = chrono::Local::now();
        self.active_at(now.weekday().num_days_from_monday() as usize, (now.hour() * 60 + now.minute()) as u16)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ColumnPref {
    /// The column's translation key, e.g. "col.size".
    pub key: String,
    pub width: f32,
    pub visible: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct WindowPlacement {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub maximized: bool,
}

impl Default for Settings {
    fn default() -> Self {
        let download_dir = directories::UserDirs::new()
            .and_then(|u| u.download_dir().map(|p| p.to_path_buf()))
            .or_else(|| directories::UserDirs::new().map(|u| u.home_dir().to_path_buf()))
            .unwrap_or_else(|| PathBuf::from("."));
        Self {
            download_dir,
            connections: 8,
            speed_limit_enabled: false,
            speed_limit_kbps: 2048,
            max_retries: 5,
            theme: ThemeId::Graphite,
            accent: 0,
            anim_speed: 1.0,
            reduce_motion: false,
            notify: true,
            integration: true,
            port: 15160,
            language: crate::i18n::Language::System,
            compact_titlebar: false,
            close_action: CloseAction::Ask,
            desktop_notify: true,
            start_with_windows: false,
            start_minimized: true,
            window: None,
            auto_clear_days: 0,
            onboarding_done: false,
            columns: Vec::new(),
            compact_rows: false,
            clipboard_watch: false,
            sort_by_type: false,
            check_updates: true,
            ui_zoom: 1.0,
            details_h: 246.0,
            details_tab: 0,
            collapsed_groups: 0,
            best_speed: 0.0,
            celebrate: false,
            auto_resume: true,
            retry_failed: true,
            retry_max: 3,
            auto_extract: false,
            delete_after_extract: false,
            on_metered: PowerAction::Continue,
            on_battery: PowerAction::Continue,
            replace_existing: false,
            scan_downloads: false,
            find_checksums: true,
            timed_limit: TimedLimit::default(),
            type_folders: Default::default(),
        }
    }
}

impl Settings {
    /// Where a new download named `file_name` goes by default: the download folder, or with
    /// "sort by type" on, its type's subfolder.
    pub fn folder_for(&self, file_name: &str) -> PathBuf {
        match self.type_folder(Category::from_file_name(file_name)) {
            Some(sub) if self.sort_by_type => self.download_dir.join(sub),
            _ => self.download_dir.clone(),
        }
    }

    /// The subfolder "sort by type" uses for `cat`: the user's name for it, or the default.
    /// None for Other, which stays in the download folder.
    pub fn type_folder(&self, cat: Category) -> Option<String> {
        let default = cat.folder()?;
        let custom = self.type_folders.get(default).map(|n| n.trim()).filter(|n| !n.is_empty()).map(crate::util::sanitize_filename);
        Some(custom.unwrap_or_else(|| default.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sort_by_type_folders() {
        let base = PathBuf::from("dl");
        let mut s = Settings { download_dir: base.clone(), ..Default::default() };
        assert_eq!(s.folder_for("movie.mkv"), base);
        s.sort_by_type = true;
        assert_eq!(s.folder_for("movie.MKV"), base.join("Video"));
        assert_eq!(s.folder_for("setup.exe"), base.join("Programs"));
        assert_eq!(s.folder_for("notes.pdf"), base.join("Documents"));
        assert_eq!(s.folder_for("archive.7z"), base.join("Compressed"));
        // Unknown types and names without an extension stay in the download folder.
        assert_eq!(s.folder_for("data.xyz"), base);
        assert_eq!(s.folder_for("download"), base);
    }

    #[test]
    fn timed_limit_hours() {
        let mut t = TimedLimit { enabled: true, ..TimedLimit::default() }; // weekdays 09:00–18:00
        assert!(t.active_at(0, 9 * 60));
        assert!(t.active_at(4, 17 * 60 + 59));
        assert!(!t.active_at(0, 18 * 60));
        assert!(!t.active_at(5, 12 * 60)); // Saturday
        // Overnight on Friday: Friday evening and Saturday morning.
        (t.from_h, t.to_h, t.days) = (22, 6, [false, false, false, false, true, false, false]);
        assert!(t.active_at(4, 23 * 60));
        assert!(t.active_at(5, 5 * 60));
        assert!(!t.active_at(4, 5 * 60));
        assert!(!t.active_at(5, 23 * 60));
        t.enabled = false;
        assert!(!t.active_at(4, 23 * 60));
    }

    #[test]
    fn custom_type_folders() {
        let mut s = Settings { download_dir: PathBuf::from("D:/dl"), sort_by_type: true, ..Settings::default() };
        s.type_folders.insert("Video".into(), "Videos".into());
        s.type_folders.insert("Music".into(), "  ".into());
        assert_eq!(s.folder_for("a.mp4"), PathBuf::from("D:/dl").join("Videos"));
        assert_eq!(s.folder_for("a.mp3"), PathBuf::from("D:/dl").join("Music"));
        assert_eq!(s.type_folder(Category::Other), None);
    }
}

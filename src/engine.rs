//! Download engine: multi-connection segmented downloads with dynamic segment
//! splitting, resume, retries, per-download + global speed limits, queues and
//! a time-based scheduler. All network work runs on a tokio runtime; the UI
//! only reads shared state.

use crate::model::*;
use crate::checksum;
use crate::util;
use anyhow::{anyhow, bail, Context as _, Result};
use futures_util::StreamExt;
use parking_lot::{Mutex, RwLock};
use reqwest::header::{CONTENT_DISPOSITION, CONTENT_RANGE, RANGE};
use reqwest::StatusCode;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use tokio::runtime::Handle;
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

pub const HISTORY_LEN: usize = 90;
/// A running segment is only split if at least this much remains.
const MIN_SPLIT: u64 = 2 * 1024 * 1024;
/// Near the end, when nothing is big enough to split normally, free connections still help
/// with parts down to this size (a slow last connection no longer holds everyone up).
const ENDGAME_SPLIT: u64 = 512 * 1024;
/// Each connection writes what it received in pieces of up to this size, or at least this often.
const WRITE_BUF: usize = 256 * 1024;
const FLUSH_EVERY: Duration = Duration::from_millis(150);
/// Minimum size of an initial part.
const MIN_PART: u64 = 256 * 1024;

pub enum Event {
    Completed { id: u64, name: String, path: std::path::PathBuf },
    /// `retry_minutes`: it will be tried again then (Settings → Retry failed downloads).
    Failed { id: u64, name: String, error: String, retry_minutes: Option<u32> },
    /// `checksum`: one the download page shows for a single link (browser extension).
    /// `checksums`: several links' own ones from the page ("Download all links").
    AddRequest { urls: Vec<String>, name: Option<String>, headers: Headers, checksum: Option<String>, checksums: Vec<(String, String)> },
    QueueFinished(String),
    SchedulerStarted(String),
    SchedulerStopped(String),
    /// The update check found a newer release.
    UpdateAvailable { version: String },
    /// A finished download was checked against its expected checksum (`source`: where that
    /// came from; None = typed in).
    ChecksumChecked { id: u64, name: String, ok: bool, algo: &'static str, source: Option<ChecksumSource> },
    /// Downloads paused because their drive is almost full.
    DiskFull { free: u64 },
    /// Microsoft Defender scanned a finished download.
    Scanned { name: String, result: ScanResult },
    /// A finished .zip was unpacked (Settings → Unpack zip files).
    Extracted { id: u64, name: String, folder: std::path::PathBuf, files: usize },
    ExtractFailed { name: String, error: String },
    /// The network is back: downloads that had stopped because of it continue.
    NetworkResumed { names: Vec<String> },
    /// Metered connection / battery: downloads slowed down, paused, or back to normal.
    Restriction(Restriction),
}

/// What a metered connection or battery power currently does to downloads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Restriction {
    pub action: PowerAction,
    /// The reason is a metered connection (else battery power).
    pub metered: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ScanResult {
    Clean,
    Threat,
    /// Defender isn't there or didn't run (another antivirus, or turned off).
    Unavailable,
}

/// One line of a download's log (details panel → Log). Stored as data and worded when shown,
/// so it follows the interface language. Unfinished downloads keep their last `LOG_KEEP`
/// lines across restarts.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum LogEntry {
    Added,
    Started,
    /// What the server said about the file, and how many parts it was split into.
    Info { size: Option<u64>, resumable: bool, parts: usize },
    /// A connection failed and is trying again (part number, from 1).
    Retry { part: usize, error: String },
    /// The server refused extra connections; this many carry on.
    Throttled { conns: usize },
    Paused,
    Finished,
    Failed(String),
    NetworkLost,
    DiskFull,
    ChecksumFound { hash: String, source: ChecksumSource },
    ChecksumChecked(bool),
    Scanned(ScanResult),
    /// Failed on a server error; tries again in `minutes` (attempt `attempt` of `max`).
    RetryLater { attempt: u32, max: u32, minutes: u32 },
    /// ByteRush closed and opened again (the lines before are from earlier).
    Reopened,
    /// Unpacked (a .zip) into `folder`.
    Extracted { files: usize, folder: String },
    ExtractFailed(String),
    /// Not unpacked: its checksum doesn't match.
    ExtractSkipped,
    /// The archive was deleted after unpacking (Settings).
    ArchiveDeleted,
}

/// Log lines kept per download.
const LOG_MAX: usize = 200;
/// Log lines saved per unfinished download.
const LOG_KEEP: usize = 50;
/// Minutes before each automatic retry (the last one repeats).
const RETRY_MINUTES: [u32; 4] = [2, 5, 10, 20];

/// What an import added.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ImportSummary {
    pub downloads: usize,
    pub queues: usize,
}

/// Below this much free space on its drive, a running download pauses.
const DISK_RESERVE: u64 = 300 * 1024 * 1024;
/// "Slow down" on a metered connection or battery: the overall limit.
const SLOW_RATE: u64 = 1024 * 1024;

/// Result of the update check.
#[derive(Clone, Debug, PartialEq)]
pub enum UpdateState {
    Unknown,
    Checking,
    UpToDate,
    /// `installer` and `sums`: the release's setup exe and checksum file, for "Update now".
    Available { version: String, url: String, installer: Option<String>, sums: Option<String> },
    Failed,
    /// "Update now": downloading and checking the installer.
    Downloading,
    InstallFailed(String),
}

/// One release's notes for the changelog in Settings → About.
#[derive(Clone, Debug)]
pub struct ReleaseNote {
    pub version: String,
    /// "YYYY-MM-DD"
    pub date: String,
    pub body: String,
}

#[derive(Clone, Debug)]
pub enum ReleasesState {
    Loading,
    Done(Vec<ReleaseNote>),
    Failed,
}

const RELEASES_LIST_API: &str = "https://api.github.com/repos/smirsyad/byterush/releases?per_page=10";
const RELEASES_API: &str = "https://api.github.com/repos/smirsyad/byterush/releases/latest";
const RELEASES_PAGE: &str = "https://github.com/smirsyad/byterush/releases/latest";

#[derive(Clone, Debug)]
pub enum IntegrationState {
    Disabled,
    Starting,
    Listening(u16),
    Failed(String),
}

#[derive(Clone, Debug)]
pub struct ProbeInfo {
    pub size: Option<u64>,
    pub resumable: bool,
    pub file_name: Option<String>,
    /// A checksum the server states in its headers.
    pub checksum: Option<String>,
}

/// Looking for a new link's published checksum (`Engine::probe`), for the New download dialog.
#[derive(Clone, Debug, PartialEq)]
pub enum ChecksumLookup {
    Idle,
    Looking(String),
    /// For that link: the checksum and where it was found, or nothing found.
    Done(String, Option<(String, ChecksumSource)>),
}

/// Result of checking a new link for an existing download (`Engine::refresh_link`).
#[derive(Clone, Debug, PartialEq)]
pub enum LinkCheck {
    Idle,
    Checking,
    /// Same file: the download continues from where it stopped.
    Resumed,
    /// A different file (sizes shown) or a server that can't continue; it can start over.
    Different { new_size: Option<u64>, old_size: Option<u64> },
    NotResumable,
    Failed(String),
}

#[derive(Clone, Debug)]
pub enum ProbeState {
    Idle,
    Loading(String),
    Done(String, Result<ProbeInfo, String>),
}

pub struct AddOptions {
    pub url: String,
    pub file_name: Option<String>,
    pub save_dir: PathBuf,
    pub connections: u8,
    pub queue_id: Option<u64>,
    pub start: bool,
    pub size_hint: Option<u64>,
    pub resumable_hint: bool,
    /// Browser session headers (cookie, referer, user-agent) sent with every request.
    pub headers: Headers,
    /// Expected checksum (from `util::parse_checksum`), checked when the download finishes.
    pub checksum: Option<String>,
    /// Where `checksum` was found (None: typed in).
    pub checksum_source: Option<ChecksumSource>,
    /// Without a checksum: look for a published one (if Settings → Find checksums is on).
    pub find_checksum: bool,
    /// A file of that name already in the folder is replaced (else the new one is renamed).
    pub overwrite: bool,
}

fn with_headers(mut req: reqwest::RequestBuilder, headers: &Headers) -> reqwest::RequestBuilder {
    for (k, v) in headers {
        req = req.header(k.as_str(), v.as_str());
    }
    req
}

// ---------------------------------------------------------------------------
// Speed limiter (token bucket that allows short debt)
// ---------------------------------------------------------------------------

pub struct Limiter {
    rate: AtomicU64,
    state: Mutex<(f64, Instant)>,
}

impl Limiter {
    pub fn new(rate: u64) -> Self {
        Self {
            rate: AtomicU64::new(rate),
            state: Mutex::new((0.0, Instant::now())),
        }
    }

    pub fn set_rate(&self, rate: u64) {
        self.rate.store(rate, Relaxed);
    }

    pub async fn acquire(&self, n: usize) {
        let rate = self.rate.load(Relaxed);
        if rate == 0 {
            return;
        }
        let wait = {
            let mut st = self.state.lock();
            let now = Instant::now();
            let elapsed = now.duration_since(st.1).as_secs_f64();
            st.1 = now;
            let burst = (rate as f64 * 0.2).max(32.0 * 1024.0);
            st.0 = (st.0 + elapsed * rate as f64).min(burst);
            st.0 -= n as f64;
            if st.0 < 0.0 {
                -st.0 / rate as f64
            } else {
                0.0
            }
        };
        if wait > 0.0 {
            tokio::time::sleep(Duration::from_secs_f64(wait.min(5.0))).await;
        }
    }
}

// ---------------------------------------------------------------------------
// Items
// ---------------------------------------------------------------------------

#[derive(Default)]
pub struct Stats {
    pub speed: f64,
    pub history: VecDeque<f32>,
    pub samples: u64,
    pub last_sample: Option<Instant>,
    last_total: u64,
}

/// Bumped whenever any download's version or running state changes, so the UI can tell in one
/// read that nothing changed instead of checking every download each frame.
static CHANGES: AtomicU64 = AtomicU64::new(0);

/// See `CHANGES`.
pub fn changes() -> u64 {
    CHANGES.load(Relaxed)
}

pub struct Item {
    pub id: u64,
    pub rec: Mutex<DownloadRecord>,
    pub stats: Mutex<Stats>,
    counter: AtomicU64,
    limiter: Limiter,
    task: Mutex<Option<CancellationToken>>,
    user_paused: AtomicBool,
    /// Failed because the network went away: resumes once it's back (if enabled).
    net_failed: AtomicBool,
    /// Paused because of a metered connection or battery: resumes when that ends.
    policy_paused: AtomicBool,
    /// Mirrors `task.is_some()` so the UI can check it every frame without locking.
    running: AtomicBool,
    /// Bumped whenever the record changes in a way the UI should pick up.
    version: AtomicU64,
    /// What happened to it (unix time, entry), oldest first.
    log: Mutex<std::collections::VecDeque<(i64, LogEntry)>>,
    /// Automatic retries used since it last ran by the user's hand.
    retries: AtomicU32,
    /// When the next automatic retry starts (unix seconds, 0 = none).
    retry_at: AtomicI64,
}

impl Item {
    fn new(rec: DownloadRecord) -> Arc<Self> {
        Arc::new(Self {
            id: rec.id,
            limiter: Limiter::new(rec.speed_limit_kbps.saturating_mul(1024)),
            rec: Mutex::new(rec),
            stats: Mutex::new(Stats::default()),
            counter: AtomicU64::new(0),
            task: Mutex::new(None),
            user_paused: AtomicBool::new(false),
            net_failed: AtomicBool::new(false),
            policy_paused: AtomicBool::new(false),
            running: AtomicBool::new(false),
            version: AtomicU64::new(0),
            log: Mutex::new(std::collections::VecDeque::new()),
            retries: AtomicU32::new(0),
            retry_at: AtomicI64::new(0),
        })
    }

    /// When an automatic retry is due (unix seconds).
    pub fn retry_at(&self) -> Option<i64> {
        Some(self.retry_at.load(Relaxed)).filter(|t| *t > 0)
    }

    /// Forget automatic retries (the user started, paused or restarted it).
    fn clear_retry(&self) {
        self.retries.store(0, Relaxed);
        if self.retry_at.swap(0, Relaxed) != 0 {
            self.touch();
        }
    }

    fn log(&self, e: LogEntry) {
        let mut log = self.log.lock();
        if log.len() >= LOG_MAX {
            log.pop_front();
        }
        log.push_back((util::now_unix(), e));
        drop(log);
        self.touch();
    }

    /// This session's log, oldest first.
    pub fn log_entries(&self) -> Vec<(i64, LogEntry)> {
        self.log.lock().iter().cloned().collect()
    }

    pub fn is_running(&self) -> bool {
        self.running.load(Relaxed)
    }

    pub fn version(&self) -> u64 {
        self.version.load(Relaxed)
    }

    fn touch(&self) {
        self.version.fetch_add(1, Relaxed);
        CHANGES.fetch_add(1, Relaxed);
    }

    pub fn user_paused(&self) -> bool {
        self.user_paused.load(Relaxed)
    }
}

// ---------------------------------------------------------------------------
// Engine
// ---------------------------------------------------------------------------

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Persist {
    next_id: u64,
    downloads: Vec<DownloadRecord>,
    queues: Vec<Queue>,
    settings: Settings,
    /// Bytes downloaded per local day ("YYYY-MM-DD"), for the usage line under the logo.
    usage: std::collections::BTreeMap<String, u64>,
    /// The last lines of each unfinished download's log (id → lines).
    #[serde(skip_serializing_if = "std::collections::HashMap::is_empty")]
    logs: std::collections::HashMap<u64, Vec<(i64, LogEntry)>>,
}

pub struct Inner {
    rt: Handle,
    client: reqwest::Client,
    /// HTTP/1.1 only, for the download connections: over HTTP/2 every part to one server would
    /// share a single connection, which defeats downloading in parallel.
    parts: reqwest::Client,
    items: RwLock<Vec<Arc<Item>>>,
    /// Id → download, rebuilt when `generation` moves (downloads added or removed).
    index: Mutex<(u64, std::collections::HashMap<u64, Arc<Item>>)>,
    queues: RwLock<Vec<Queue>>,
    settings: RwLock<Settings>,
    global: Limiter,
    /// One per queue, shared by its running downloads (rate 0 = no limit).
    queue_limits: RwLock<std::collections::HashMap<u64, Arc<Limiter>>>,
    events: Mutex<Vec<Event>>,
    next_id: AtomicU64,
    dirty: AtomicBool,
    /// Download progress changed but nothing else: saved on a slower cadence.
    progress_dirty: AtomicBool,
    /// Bumped when downloads are added or removed.
    generation: AtomicU64,
    ctx: OnceLock<egui::Context>,
    /// Called when something needs the user (a link sent from the browser), even if the
    /// window is hidden in the tray and receiving no frames.
    attention: OnceLock<Box<dyn Fn() + Send + Sync>>,
    /// Receives a summary of running downloads every tick while any run (tray tooltip).
    status: OnceLock<Box<dyn Fn(TransferSummary) + Send + Sync>>,
    status_active: AtomicBool,
    /// The browser extension has talked to the integration endpoint this session.
    pub(crate) extension_seen: AtomicBool,
    /// Bytes downloaded per local day ("YYYY-MM-DD"), about the last 13 months.
    usage: Mutex<std::collections::BTreeMap<String, u64>>,
    update: Mutex<UpdateState>,
    restriction: Mutex<Restriction>,
    /// A reconnection check is in flight.
    net_probe: AtomicBool,
    /// The timed speed limit (Settings → Network) applies right now.
    timed_on: AtomicBool,
    data_file: PathBuf,
    integration: Mutex<IntegrationState>,
    integration_token: Mutex<Option<CancellationToken>>,
}

#[derive(Clone)]
pub struct Engine(Arc<Inner>);

/// Isolated mode for testing and measuring: `BYTERUSH_DATA_DIR=<folder>` keeps the data there,
/// and the copy runs next to an installed ByteRush without touching it (no single-instance
/// hand-over, no Start with Windows changes).
pub fn isolated() -> bool {
    std::env::var_os("BYTERUSH_DATA_DIR").is_some()
}

/// Where the saved state lives (see `data_dir`).
pub fn data_file() -> PathBuf {
    data_dir().join("state.json")
}

/// Portable mode: a file named `portable` (or `portable.txt`) next to ByteRush.exe keeps all
/// data in a `data` folder beside the exe instead of in AppData, e.g. on a USB stick.
pub fn portable_dir() -> Option<PathBuf> {
    let exe_dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
    ["portable", "portable.txt"].iter().any(|f| exe_dir.join(f).is_file()).then(|| exe_dir.join("data"))
}

fn data_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("BYTERUSH_DATA_DIR") {
        return PathBuf::from(dir);
    }
    if let Some(dir) = portable_dir() {
        return dir;
    }
    directories::ProjectDirs::from("app", "ByteRush", "ByteRush")
        .map(|p| p.data_dir().to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."))
}

impl Engine {
    pub fn new(rt: Handle) -> Self {
        Self::with_data_file(rt, data_dir().join("state.json"))
    }

    pub fn with_data_file(rt: Handle, data_file: PathBuf) -> Self {
        let t0 = Instant::now();
        let bytes = std::fs::read(&data_file).ok();
        let size = bytes.as_ref().map_or(0, |b| b.len());
        let persist: Persist = bytes
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        crate::perf::note(&format!(
            "load: {} records, {:.2} MB state file, {:.1} ms",
            persist.downloads.len(),
            size as f64 / 1_048_576.0,
            t0.elapsed().as_secs_f64() * 1000.0
        ));

        let mut persist = persist;
        // Progress saved after the last full save (see `save_progress`) is newer.
        let progress_file = data_file.with_file_name(PROGRESS_FILE);
        if let Some(parts) = std::fs::read(&progress_file)
            .ok()
            .and_then(|b| serde_json::from_slice::<std::collections::HashMap<u64, Vec<Segment>>>(&b).ok())
        {
            for r in persist.downloads.iter_mut().filter(|r| r.status != Status::Completed) {
                if let Some(segs) = parts.get(&r.id) {
                    r.segments = segs.clone();
                }
            }
        }

        let usage = persist.usage;
        let mut logs = persist.logs;
        let mut queues = persist.queues;
        if !queues.iter().any(|q| q.id == MAIN_QUEUE) {
            queues.insert(0, Queue::new(MAIN_QUEUE, "Main queue"));
        }
        let mut next_id = persist.next_id.max(MAIN_QUEUE + 1);
        for q in &queues {
            next_id = next_id.max(q.id + 1);
        }
        let items: Vec<Arc<Item>> = persist
            .downloads
            .into_iter()
            .map(|mut r| {
                if matches!(r.status, Status::Connecting | Status::Downloading) {
                    r.status = Status::Stopped;
                }
                if r.status == Status::Completed {
                    r.segments.clear();
                }
                next_id = next_id.max(r.id + 1);
                let item = Item::new(r);
                if let Some(mut lines) = logs.remove(&item.id).filter(|l| !l.is_empty()) {
                    // A retry that was planned before ByteRush closed still happens (at the
                    // planned time, or shortly after opening if that has passed).
                    let last = lines.iter().rev().find(|(_, e)| *e != LogEntry::Reopened);
                    if let (Some((at, LogEntry::RetryLater { attempt, minutes, .. })), true) =
                        (last, matches!(item.rec.lock().status, Status::Failed(_)))
                    {
                        let due = (at + *minutes as i64 * 60).max(util::now_unix() + 30);
                        item.retry_at.store(due, Relaxed);
                        item.retries.store(*attempt, Relaxed);
                    }
                    lines.push((util::now_unix(), LogEntry::Reopened));
                    *item.log.lock() = lines.into();
                }
                item
            })
            .collect();
        let queue_limits = queues
            .iter()
            .map(|q| (q.id, Arc::new(Limiter::new(q.speed_limit_kbps.saturating_mul(1024)))))
            .collect();

        let client = reqwest::Client::builder()
            .user_agent(concat!("ByteRush/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(20))
            .read_timeout(Duration::from_secs(40))
            .pool_max_idle_per_host(32)
            .build()
            .expect("failed to build HTTP client");
        let parts = reqwest::Client::builder()
            .user_agent(concat!("ByteRush/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(20))
            .read_timeout(Duration::from_secs(40))
            .pool_max_idle_per_host(32)
            .http1_only()
            .build()
            .expect("failed to build HTTP client");

        let settings = persist.settings;
        let global = Limiter::new(global_rate(&settings));

        Self(Arc::new(Inner {
            rt,
            client,
            parts,
            items: RwLock::new(items),
            queues: RwLock::new(queues),
            usage: Mutex::new(usage),
            update: Mutex::new(UpdateState::Unknown),
            restriction: Mutex::new(Restriction::default()),
            net_probe: AtomicBool::new(false),
            settings: RwLock::new(settings),
            global,
            queue_limits: RwLock::new(queue_limits),
            events: Mutex::new(Vec::new()),
            next_id: AtomicU64::new(next_id),
            dirty: AtomicBool::new(false),
            progress_dirty: AtomicBool::new(false),
            generation: AtomicU64::new(0),
            index: Mutex::new((u64::MAX, std::collections::HashMap::new())),
            timed_on: AtomicBool::new(false),
            ctx: OnceLock::new(),
            attention: OnceLock::new(),
            status: OnceLock::new(),
            status_active: AtomicBool::new(false),
            extension_seen: AtomicBool::new(false),
            data_file,
            integration: Mutex::new(IntegrationState::Disabled),
            integration_token: Mutex::new(None),
        }))
    }

    pub fn attach_ctx(&self, ctx: egui::Context) {
        let _ = self.0.ctx.set(ctx);
    }

    pub fn set_attention_handler(&self, f: impl Fn() + Send + Sync + 'static) {
        let _ = self.0.attention.set(Box::new(f));
    }

    /// Bytes downloaded per day for the last `n` days, oldest first, ending today.
    pub fn usage_days(&self, n: usize) -> Vec<(chrono::NaiveDate, u64)> {
        let today = chrono::Local::now().date_naive();
        let usage = self.0.usage.lock();
        (0..n as i64)
            .rev()
            .map(|k| {
                let d = today - chrono::Duration::days(k);
                (d, usage.get(&d.format("%Y-%m-%d").to_string()).copied().unwrap_or(0))
            })
            .collect()
    }

    /// Bytes downloaded per month for the last `n` months, oldest first, ending this month:
    /// ((year, month), bytes).
    pub fn usage_months(&self, n: usize) -> Vec<((i32, u32), u64)> {
        use chrono::Datelike;
        let today = chrono::Local::now().date_naive();
        let usage = self.0.usage.lock();
        (0..n as i32)
            .rev()
            .map(|k| {
                let m0 = today.year() * 12 + today.month0() as i32 - k;
                let (y, m) = (m0.div_euclid(12), m0.rem_euclid(12) as u32 + 1);
                let prefix = format!("{y:04}-{m:02}");
                let total = usage.range(prefix.clone()..).take_while(|(d, _)| d.starts_with(&prefix)).map(|(_, v)| *v).sum();
                ((y, m), total)
            })
            .collect()
    }

    /// Downloads in the list whose link is one of `urls`: (id, file name).
    pub fn existing(&self, urls: &[String]) -> Vec<(u64, String)> {
        self.0
            .items
            .read()
            .iter()
            .filter_map(|i| {
                let r = i.rec.lock();
                urls.iter().any(|u| *u == r.url).then(|| (r.id, r.file_name.clone()))
            })
            .collect()
    }

    /// The `n` most recently finished downloads: (id, file name), newest first.
    pub fn recent_completed(&self, n: usize) -> Vec<(u64, String)> {
        let mut v: Vec<(i64, u64, String)> = self
            .0
            .items
            .read()
            .iter()
            .filter_map(|i| {
                let r = i.rec.lock();
                (r.status == Status::Completed).then(|| (r.completed_at.unwrap_or(0), r.id, r.file_name.clone()))
            })
            .collect();
        v.sort_by(|a, b| b.0.cmp(&a.0));
        v.into_iter().take(n).map(|(_, id, name)| (id, name)).collect()
    }

    pub fn total_size(&self, id: u64) -> Option<u64> {
        self.0.find(id).and_then(|i| i.rec.lock().total_size)
    }

    pub fn file_path(&self, id: u64) -> Option<std::path::PathBuf> {
        self.0.find(id).map(|i| i.rec.lock().path())
    }

    /// Writes the download list, queues, settings and usage to `path` (a backup, or to move
    /// to another PC).
    pub fn export(&self, path: &std::path::Path) -> Result<()> {
        let inner = &self.0;
        let persist = Persist {
            next_id: inner.next_id.load(Relaxed),
            downloads: inner.items.read().iter().map(|i| i.rec.lock().clone()).collect(),
            queues: inner.queues.read().clone(),
            settings: inner.settings.read().clone(),
            usage: inner.usage.lock().clone(),
            logs: Default::default(),
        };
        std::fs::write(path, serde_json::to_vec_pretty(&persist)?).with_context(|| format!("cannot write {}", path.display()))
    }

    /// Adds what an export file has: downloads not already in the list (same link and file),
    /// queues by name, settings (except this PC's window layout and Start with Windows), and
    /// usage. Downloads that were running come in paused.
    pub fn import(&self, path: &std::path::Path) -> Result<ImportSummary> {
        let bytes = std::fs::read(path).with_context(|| format!("cannot read {}", path.display()))?;
        let p: Persist = serde_json::from_slice(&bytes).context("not a ByteRush export")?;
        let inner = &self.0;
        let mut summary = ImportSummary::default();
        // Queues: same name means the same queue; new ones get new ids.
        let mut queue_map = std::collections::HashMap::new();
        {
            let mut queues = inner.queues.write();
            for q in p.queues {
                let id = match queues.iter().find(|e| e.name == q.name) {
                    Some(e) => e.id,
                    None => {
                        let id = inner.next_id.fetch_add(1, Relaxed);
                        queues.push(Queue { id, active: false, ..q.clone() });
                        summary.queues += 1;
                        id
                    }
                };
                queue_map.insert(q.id, id);
            }
        }
        {
            let mut items = inner.items.write();
            let known: std::collections::HashSet<(String, PathBuf)> =
                items.iter().map(|i| { let r = i.rec.lock(); (r.url.clone(), r.path()) }).collect();
            for mut rec in p.downloads {
                if known.contains(&(rec.url.clone(), rec.path())) {
                    continue;
                }
                rec.id = inner.next_id.fetch_add(1, Relaxed);
                rec.queue_id = rec.queue_id.and_then(|q| queue_map.get(&q).copied());
                if matches!(rec.status, Status::Downloading | Status::Connecting) {
                    rec.status = Status::Stopped;
                }
                items.push(Item::new(rec));
                summary.downloads += 1;
            }
        }
        {
            let mut s = inner.settings.write();
            let keep = s.clone();
            *s = Settings {
                window: keep.window,
                columns: keep.columns.clone(),
                start_with_windows: keep.start_with_windows,
                onboarding_done: true,
                ..p.settings
            };
        }
        {
            let mut usage = inner.usage.lock();
            for (day, bytes) in p.usage {
                let e = usage.entry(day).or_insert(0);
                *e = (*e).max(bytes);
            }
        }
        inner.apply_global_rate();
        inner.generation.fetch_add(1, Relaxed);
        inner.mark_dirty();
        inner.repaint();
        Ok(summary)
    }

    /// What a metered connection or battery power currently does to downloads.
    pub fn restriction(&self) -> Restriction {
        *self.0.restriction.lock()
    }

    /// Hashes a finished download again and compares it with its expected checksum (for example
    /// after the file was copied or moved back). False if there's nothing to check against.
    pub fn verify_again(&self, id: u64) -> bool {
        let Some(item) = self.0.find(id) else { return false };
        {
            let mut r = item.rec.lock();
            if r.status != Status::Completed || r.checksum.is_none() || r.checksum_checking {
                return false;
            }
            r.checksum_ok = None;
        }
        verify_checksum(&self.0, &item);
        true
    }

    /// Sets a speed limit for these downloads (KB/s, 0 for none). Applies at once.
    pub fn set_speed_limit(&self, ids: &[u64], kbps: u64) {
        for id in ids {
            if let Some(item) = self.0.find(*id) {
                item.rec.lock().speed_limit_kbps = kbps;
                item.limiter.set_rate(kbps.saturating_mul(1024));
                item.touch();
            }
        }
        self.0.mark_dirty();
    }

    /// Pauses every running download.
    pub fn pause_all(&self) {
        let ids: Vec<u64> = self.0.items.read().iter().filter(|i| i.is_running()).map(|i| i.rec.lock().id).collect();
        for id in ids {
            self.0.pause(id);
        }
    }

    /// Resumes every paused (stopped, unfinished) download.
    pub fn resume_all(&self) {
        let ids: Vec<u64> = self
            .0
            .items
            .read()
            .iter()
            .filter(|i| !i.is_running())
            .filter_map(|i| {
                let r = i.rec.lock();
                (r.status == Status::Stopped).then_some(r.id)
            })
            .collect();
        for id in ids {
            self.0.start(id);
        }
    }

    pub fn update_state(&self) -> UpdateState {
        self.0.update.lock().clone()
    }

    /// Checks for a newer release shortly after start, then once a day, while "Check for
    /// updates" is on. One request to GitHub's public API; nothing about the user is sent.
    pub fn start_update_checks(&self) {
        let engine = self.clone();
        self.0.rt.spawn(async move {
            tokio::time::sleep(Duration::from_secs(10)).await;
            loop {
                if engine.0.settings.read().check_updates {
                    engine.check_update().await;
                }
                tokio::time::sleep(Duration::from_secs(24 * 3600)).await;
            }
        });
    }

    /// Whether "Update now" can install over this copy: an installed copy (the uninstaller sits
    /// next to the exe) and a release with an installer and checksums. Portable copies open
    /// the release page instead.
    /// The timed speed limit in effect right now (kbps and when it ends), if it is lower than
    /// the overall limit or that is off.
    pub fn timed_limit_now(&self) -> Option<(u64, u8, u8)> {
        if !self.0.timed_on.load(Relaxed) {
            return None;
        }
        let s = self.0.settings.read();
        let t = &s.timed_limit;
        (!s.speed_limit_enabled || t.kbps < s.speed_limit_kbps).then_some((t.kbps, t.to_h, t.to_m))
    }

    pub fn can_self_update(&self) -> bool {
        let installed = std::env::current_exe()
            .ok()
            .and_then(|e| e.parent().map(|d| d.join("unins000.exe").exists()))
            .unwrap_or(false);
        installed && matches!(self.update_state(), UpdateState::Available { installer: Some(_), sums: Some(_), .. })
    }

    /// "Update now": downloads the new installer, checks its SHA-256 against the release's
    /// checksum file, and runs it silently. The installer asks ByteRush to save and quit, and
    /// starts the new version when it is done.
    pub fn install_update(&self) {
        let UpdateState::Available { installer: Some(installer), sums: Some(sums), .. } = self.update_state() else { return };
        let engine = self.clone();
        self.0.rt.spawn(async move {
            let inner = &engine.0;
            let before = std::mem::replace(&mut *inner.update.lock(), UpdateState::Downloading);
            inner.repaint();
            let res = async {
                let path = fetch_installer(&inner.client, &installer, &sums).await?;
                let all_users = std::env::current_exe()
                    .map(|e| e.to_string_lossy().to_lowercase().contains("program files"))
                    .unwrap_or(false);
                let mode = if all_users { "/ALLUSERS" } else { "/CURRENTUSER" };
                std::process::Command::new(&path)
                    .args(["/SILENT", "/SUPPRESSMSGBOXES", "/NORESTART", mode, "/LAUNCH=1"])
                    .spawn()
                    .context("cannot start the installer")?;
                anyhow::Ok(())
            }
            .await;
            match res {
                // The installer takes over from here; keep showing "Downloading" until it closes us.
                Ok(()) => {}
                Err(e) => {
                    crate::perf::note(&format!("update: {e:#}"));
                    *inner.update.lock() = UpdateState::InstallFailed(short_error(&e));
                    let _ = before;
                }
            }
            inner.repaint();
        });
    }

    /// Loads the latest releases' notes from GitHub into `slot` (Settings → About → Changelog).
    pub fn fetch_releases(&self, slot: Arc<Mutex<ReleasesState>>) {
        *slot.lock() = ReleasesState::Loading;
        let inner = self.0.clone();
        self.0.rt.spawn(async move {
            let req = inner
                .client
                .get(RELEASES_LIST_API)
                .header("User-Agent", concat!("ByteRush/", env!("CARGO_PKG_VERSION")))
                .header("Accept", "application/vnd.github+json");
            let body = match tokio::time::timeout(Duration::from_secs(15), req.send()).await {
                Ok(Ok(r)) if r.status().is_success() => r.text().await.ok(),
                _ => None,
            };
            let notes = body.and_then(|b| serde_json::from_str::<serde_json::Value>(&b).ok()).and_then(|v| {
                Some(
                    v.as_array()?
                        .iter()
                        .filter(|r| !r.get("draft").and_then(|d| d.as_bool()).unwrap_or(false))
                        .filter_map(|r| {
                            Some(ReleaseNote {
                                version: r.get("tag_name")?.as_str()?.trim_start_matches('v').to_string(),
                                date: r.get("published_at").and_then(|d| d.as_str()).unwrap_or("").chars().take(10).collect(),
                                body: r.get("body").and_then(|b| b.as_str()).unwrap_or("").to_string(),
                            })
                        })
                        .collect(),
                )
            });
            *slot.lock() = match notes {
                Some(n) => ReleasesState::Done(n),
                None => ReleasesState::Failed,
            };
            inner.repaint();
        });
    }

    /// "Check for updates" in Settings → About.
    pub fn check_update_now(&self) {
        let engine = self.clone();
        self.0.rt.spawn(async move { engine.check_update().await });
    }

    async fn check_update(&self) {
        let inner = &self.0;
        let was = std::mem::replace(&mut *inner.update.lock(), UpdateState::Checking);
        inner.repaint();
        let req = inner
            .client
            .get(RELEASES_API)
            .header("User-Agent", concat!("ByteRush/", env!("CARGO_PKG_VERSION")))
            .header("Accept", "application/vnd.github+json");
        let body = match tokio::time::timeout(Duration::from_secs(15), req.send()).await {
            Ok(Ok(r)) if r.status().is_success() => r.text().await.ok(),
            _ => None,
        };
        let release = body.and_then(|b| serde_json::from_str::<serde_json::Value>(&b).ok()).and_then(|v| {
            let tag = v.get("tag_name")?.as_str()?.trim_start_matches('v').to_string();
            let url = v.get("html_url").and_then(|u| u.as_str()).unwrap_or(RELEASES_PAGE).to_string();
            let asset = |want: &dyn Fn(&str) -> bool| -> Option<String> {
                v.get("assets")?.as_array()?.iter().find_map(|a| {
                    let name = a.get("name")?.as_str()?;
                    if want(name) {
                        a.get("browser_download_url")?.as_str().map(String::from)
                    } else {
                        None
                    }
                })
            };
            let installer = asset(&|n| n.ends_with("-setup-x64.exe"));
            let sums = asset(&|n| n.starts_with("SHA256SUMS") && n.ends_with(".txt"));
            Some((tag, url, installer, sums))
        });
        let state = match release {
            None => UpdateState::Failed,
            Some((tag, url, installer, sums)) if util::is_newer_version(&tag, env!("CARGO_PKG_VERSION")) => {
                UpdateState::Available { version: tag, url, installer, sums }
            }
            Some(_) => UpdateState::UpToDate,
        };
        if let UpdateState::Available { version, .. } = &state {
            if !matches!(&was, UpdateState::Available { version: v, .. } if v == version) {
                inner.push_event(Event::UpdateAvailable { version: version.clone() });
            }
        }
        *inner.update.lock() = state;
        inner.repaint();
    }

    /// Bytes downloaded today and this month (local time).
    pub fn usage(&self) -> (u64, u64) {
        let now = chrono::Local::now();
        let (day, month) = (now.format("%Y-%m-%d").to_string(), now.format("%Y-%m").to_string());
        let usage = self.0.usage.lock();
        let today = usage.get(&day).copied().unwrap_or(0);
        let this_month = usage.range(month.clone()..).take_while(|(k, _)| k.starts_with(&month)).map(|(_, v)| *v).sum();
        (today, this_month)
    }

    /// Whether the browser extension has contacted ByteRush this session.
    pub fn extension_seen(&self) -> bool {
        self.0.extension_seen.load(Relaxed)
    }

    /// Called from the engine's tick (every 500 ms, any thread) while downloads run, and once
    /// more when the last one stops.
    pub fn set_status_handler(&self, f: impl Fn(TransferSummary) + Send + Sync + 'static) {
        let _ = self.0.status.set(Box::new(f));
    }

    pub fn start_background(&self) {
        self.0.rt.spawn(tick_loop(self.0.clone()));
        self.restart_integration();
    }

    /// Tries to start the browser integration again (after an error, e.g. a busy port).
    pub fn retry_integration(&self) {
        self.restart_integration();
    }

    fn restart_integration(&self) {
        if let Some(t) = self.0.integration_token.lock().take() {
            t.cancel();
        }
        let s = self.settings();
        if s.integration {
            let token = CancellationToken::new();
            *self.0.integration_token.lock() = Some(token.clone());
            self.0.set_integration(IntegrationState::Starting);
            self.0
                .rt
                .spawn(crate::integration::serve(self.0.clone(), s.port, token));
        } else {
            self.0.set_integration(IntegrationState::Disabled);
        }
    }

    /// Changes whenever downloads are added or removed.
    pub fn generation(&self) -> u64 {
        self.0.generation.load(Relaxed)
    }

    pub fn items(&self) -> Vec<Arc<Item>> {
        self.0.items.read().clone()
    }
    pub fn queues(&self) -> Vec<Queue> {
        self.0.queues.read().clone()
    }
    pub fn settings(&self) -> Settings {
        self.0.settings.read().clone()
    }
    pub fn integration_state(&self) -> IntegrationState {
        self.0.integration.lock().clone()
    }
    pub fn drain_events(&self) -> Vec<Event> {
        std::mem::take(&mut *self.0.events.lock())
    }

    pub fn update_settings(&self, s: Settings) {
        let old = std::mem::replace(&mut *self.0.settings.write(), s.clone());
        self.0.apply_global_rate();
        if old.integration != s.integration || old.port != s.port {
            self.restart_integration();
        }
        if old.start_with_windows != s.start_with_windows && !isolated() {
            if let Err(e) = crate::autostart::set(s.start_with_windows) {
                crate::perf::note(&format!("start with Windows: {e}"));
            }
        }
        self.0.mark_dirty();
    }

    pub fn add(&self, o: AddOptions) -> u64 {
        let inner = &self.0;
        let base = o
            .file_name
            .filter(|n| !n.trim().is_empty())
            .or_else(|| util::filename_from_url(&o.url))
            .unwrap_or_else(|| "download".into());
        let base = util::sanitize_filename(&base);
        let name = {
            let items = inner.items.read();
            let taken: Vec<String> = items
                .iter()
                .filter_map(|i| {
                    let r = i.rec.lock();
                    (r.save_dir == o.save_dir).then(|| r.file_name.to_lowercase())
                })
                .collect();
            let in_list = taken.contains(&base.to_lowercase());
            if o.overwrite && !in_list {
                // Replacing a file on disk is fine; another download in the list keeps its name.
                base.clone()
            } else {
                util::unique_name(&o.save_dir, &base, |c| taken.contains(&c.to_lowercase()))
            }
        };
        let id = inner.next_id.fetch_add(1, Relaxed);
        // Published checksums are looked for on web servers only.
        let web = !crate::ftp::is_ftp(&o.url);
        let rec = DownloadRecord {
            id,
            url: o.url,
            file_name: name,
            save_dir: o.save_dir,
            total_size: o.size_hint,
            resumable: o.resumable_hint,
            segments: Vec::new(),
            status: Status::Stopped,
            added_at: util::now_unix(),
            completed_at: None,
            connections: o.connections.clamp(1, 32),
            speed_limit_kbps: 0,
            queue_id: o.queue_id,
            headers: o.headers,
            checksum_lookup: o.checksum.is_none() && o.find_checksum && inner.settings.read().find_checksums && web,
            checksum: o.checksum,
            checksum_ok: None,
            checksum_source: o.checksum_source,
            checksum_checking: false,
        };
        let lookup = rec.checksum_lookup.then(|| (rec.url.clone(), rec.file_name.clone()));
        let found = rec.checksum.clone().zip(rec.checksum_source.clone());
        let item = Item::new(rec);
        item.log(LogEntry::Added);
        if let Some((hash, source)) = found {
            item.log(LogEntry::ChecksumFound { hash, source });
        }
        inner.items.write().push(item.clone());
        if let Some((url, name)) = lookup {
            // Published checksum files and GitHub's asset hash; the server's headers are read
            // when the download starts (`download`).
            let (inner2, item) = (inner.clone(), item.clone());
            inner.rt.spawn(async move {
                let found = tokio::time::timeout(Duration::from_secs(25), checksum::lookup(&inner2.client, &url, &[name], GITHUB_API)).await.ok().flatten();
                if let Some((hash, source)) = found {
                    set_found_checksum(&inner2, &item, hash, source);
                }
            });
        }
        inner.generation.fetch_add(1, Relaxed);
        inner.mark_dirty();
        if o.start {
            inner.start(id);
        }
        inner.repaint();
        id
    }

    pub fn start(&self, id: u64) {
        if let Some(i) = self.0.find(id) {
            i.net_failed.store(false, Relaxed);
            i.policy_paused.store(false, Relaxed);
            i.clear_retry();
        }
        self.0.start(id);
    }
    pub fn pause(&self, id: u64) {
        if let Some(i) = self.0.find(id) {
            i.net_failed.store(false, Relaxed);
            i.policy_paused.store(false, Relaxed);
            i.clear_retry();
        }
        self.0.pause(id);
    }
    pub fn restart(&self, id: u64) {
        let Some(item) = self.0.find(id) else { return };
        if item.is_running() {
            return;
        }
        item.clear_retry();
        {
            let mut r = item.rec.lock();
            r.segments.clear();
            r.total_size = None;
            r.status = Status::Stopped;
            r.completed_at = None;
            r.checksum_ok = None;
        }
        item.touch();
        self.0.start(id);
    }

    pub fn remove(&self, ids: &[u64], delete_files: bool) {
        let wanted: std::collections::HashSet<u64> = ids.iter().copied().collect();
        let removed: Vec<Arc<Item>> = {
            let mut items = self.0.items.write();
            let (rm, keep): (Vec<_>, Vec<_>) =
                items.drain(..).partition(|i| wanted.contains(&i.id));
            *items = keep;
            rm
        };
        self.0.generation.fetch_add(1, Relaxed);
        for item in removed {
            if let Some(t) = item.task.lock().as_ref() {
                t.cancel();
            }
            if delete_files {
                let path = item.rec.lock().path();
                let item = item.clone();
                self.0.rt.spawn(async move {
                    for _ in 0..100 {
                        if !item.is_running() {
                            break;
                        }
                        tokio::time::sleep(Duration::from_millis(50)).await;
                    }
                    let _ = std::fs::remove_file(&path);
                });
            }
        }
        self.0.mark_dirty();
    }

    /// Removes downloads from the list (files are kept) and returns what `restore` needs to put
    /// them back: each record, and whether it was running.
    pub fn remove_for_undo(&self, ids: &[u64]) -> Vec<(DownloadRecord, bool)> {
        let wanted: std::collections::HashSet<u64> = ids.iter().copied().collect();
        let snapshot: Vec<(DownloadRecord, bool)> = self
            .0
            .items
            .read()
            .iter()
            .filter(|i| wanted.contains(&i.id))
            .map(|i| {
                let mut rec = i.rec.lock().clone();
                // A running download comes back stopped; its recorded progress is never ahead of
                // the bytes on disk, so resuming from it is safe.
                if matches!(rec.status, Status::Connecting | Status::Downloading) {
                    rec.status = Status::Stopped;
                }
                (rec, i.is_running())
            })
            .collect();
        self.remove(ids, false);
        snapshot
    }

    /// Puts back downloads removed with `remove_for_undo`, resuming those that were running.
    pub fn restore(&self, records: Vec<(DownloadRecord, bool)>) {
        let mut resume = Vec::new();
        {
            let mut items = self.0.items.write();
            for (rec, was_running) in records {
                if items.iter().any(|i| i.id == rec.id) {
                    continue;
                }
                if was_running {
                    resume.push(rec.id);
                }
                items.push(Item::new(rec));
            }
            items.sort_by_key(|i| i.id);
        }
        self.0.generation.fetch_add(1, Relaxed);
        self.0.mark_dirty();
        for id in resume {
            self.start(id);
        }
    }

    pub fn set_queue(&self, ids: &[u64], queue: Option<u64>) {
        let wanted: std::collections::HashSet<u64> = ids.iter().copied().collect();
        for item in self.0.items.read().iter().filter(|i| wanted.contains(&i.id)) {
            item.rec.lock().queue_id = queue;
            item.touch();
        }
        self.0.mark_dirty();
    }

    pub fn add_queue(&self, name: &str) -> u64 {
        let id = self.0.next_id.fetch_add(1, Relaxed);
        self.0.queues.write().push(Queue::new(id, name));
        self.0.sync_queue_limits();
        self.0.mark_dirty();
        id
    }

    pub fn update_queue(&self, q: &Queue) {
        if let Some(e) = self.0.queues.write().iter_mut().find(|e| e.id == q.id) {
            e.name = q.name.clone();
            e.max_concurrent = q.max_concurrent.max(1);
            e.schedule = q.schedule.clone();
            e.speed_limit_kbps = q.speed_limit_kbps;
        }
        self.0.sync_queue_limits();
        self.0.mark_dirty();
    }

    pub fn remove_queue(&self, id: u64) {
        if id == MAIN_QUEUE {
            return;
        }
        self.0.stop_queue(id);
        self.0.queues.write().retain(|q| q.id != id);
        for item in self.0.items.read().iter() {
            let mut r = item.rec.lock();
            if r.queue_id == Some(id) {
                r.queue_id = Some(MAIN_QUEUE);
            }
        }
        self.0.sync_queue_limits();
        self.0.mark_dirty();
    }

    pub fn start_queue(&self, id: u64) {
        self.0.start_queue(id);
    }
    pub fn stop_queue(&self, id: u64) {
        self.0.stop_queue(id);
    }

    /// Checks a new link (name, size, resume support) into `slot`, then, with Settings → Find
    /// checksums on, looks for its published checksum into `lookup`.
    pub fn probe(&self, url: String, headers: Headers, slot: Arc<Mutex<ProbeState>>, lookup: Arc<Mutex<ChecksumLookup>>) {
        *slot.lock() = ProbeState::Loading(url.clone());
        let find = self.0.settings.read().find_checksums;
        *lookup.lock() = if find { ChecksumLookup::Looking(url.clone()) } else { ChecksumLookup::Idle };
        let inner = self.0.clone();
        self.0.rt.spawn(async move {
            let res = tokio::time::timeout(Duration::from_secs(20), probe_adaptive(&inner.client, &url, &headers))
                .await
                .map_err(|_| anyhow!("timed out"))
                .and_then(|r| r)
                .map(|(info, _)| info)
                .map_err(|e| short_error(&e));
            let (header_sum, server_name) = match &res {
                Ok(info) => (info.checksum.clone(), info.file_name.clone()),
                Err(_) => (None, None),
            };
            {
                let mut s = slot.lock();
                if matches!(&*s, ProbeState::Loading(u) if *u == url) {
                    *s = ProbeState::Done(url.clone(), res);
                }
            }
            inner.repaint();
            if !find {
                return;
            }
            let found = match header_sum {
                Some(h) => Some((h, ChecksumSource::Server)),
                None => {
                    let names: Vec<String> = server_name.into_iter().collect();
                    tokio::time::timeout(Duration::from_secs(25), checksum::lookup(&inner.client, &url, &names, GITHUB_API))
                        .await
                        .ok()
                        .flatten()
                }
            };
            {
                let mut l = lookup.lock();
                if matches!(&*l, ChecksumLookup::Looking(u) if *u == url) {
                    *l = ChecksumLookup::Done(url, found);
                }
            }
            inner.repaint();
        });
    }

    /// Points a stopped or failed download at a new link (an expired one, typically) and
    /// continues it, if the new link serves the same file: same size, with range support.
    /// Otherwise `slot` says why, and `replace_link` can start it over from the new link.
    pub fn refresh_link(&self, id: u64, url: String, slot: Arc<Mutex<LinkCheck>>) {
        *slot.lock() = LinkCheck::Checking;
        let engine = self.clone();
        self.0.rt.spawn(async move {
            let inner = engine.0.clone();
            let Some(item) = inner.find(id) else {
                *slot.lock() = LinkCheck::Failed("download not found".into());
                return;
            };
            let (headers, old_size) = {
                let r = item.rec.lock();
                (r.headers.clone(), r.total_size)
            };
            let probe = tokio::time::timeout(Duration::from_secs(20), probe_adaptive(&inner.client, &url, &headers))
                .await
                .map_err(|_| anyhow!("timed out"))
                .and_then(|r| r);
            let outcome = match probe {
                Err(e) => LinkCheck::Failed(short_error(&e)),
                Ok((info, _)) if old_size.is_some() && info.size != old_size => {
                    LinkCheck::Different { new_size: info.size, old_size }
                }
                Ok((info, _)) if !info.resumable => LinkCheck::NotResumable,
                Ok((_, working)) => {
                    if item.is_running() {
                        LinkCheck::Failed("the download is running".into())
                    } else {
                        {
                            let mut r = item.rec.lock();
                            r.url = url;
                            r.headers = working;
                            if matches!(r.status, Status::Failed(_)) {
                                r.status = Status::Stopped;
                            }
                        }
                        item.touch();
                        inner.mark_dirty();
                        engine.start(id);
                        LinkCheck::Resumed
                    }
                }
            };
            *slot.lock() = outcome;
            inner.repaint();
        });
    }

    /// Starts a download over from a new link (when the old file can't be continued).
    pub fn replace_link(&self, id: u64, url: String) {
        let Some(item) = self.0.find(id) else { return };
        if item.is_running() {
            return;
        }
        item.rec.lock().url = url;
        self.restart(id);
    }

    pub fn shutdown(&self) {
        for item in self.0.items.read().iter() {
            if let Some(t) = item.task.lock().as_ref() {
                t.cancel();
            }
        }
        // Running items are persisted as Stopped; recorded progress is always <= bytes on disk.
        self.0.save();
    }
}

impl Inner {
    /// The overall limit: the user's, tightened to 1 MB/s while "Slow down" is in effect.
    fn apply_global_rate(&self) {
        let user = {
            let s = self.settings.read();
            let timed = s.timed_limit.active_now();
            self.timed_on.store(timed, Relaxed);
            let manual = global_rate(&s);
            let timed = if timed { s.timed_limit.kbps.max(1).saturating_mul(1024) } else { 0 };
            match (manual, timed) {
                (0, t) => t,
                (m, 0) => m,
                (m, t) => m.min(t),
            }
        };
        let slow = self.restriction.lock().action == PowerAction::SlowDown;
        self.global.set_rate(match (slow, user) {
            (false, r) => r,
            (true, 0) => SLOW_RATE,
            (true, r) => r.min(SLOW_RATE),
        });
    }

    /// Metered connection / battery: works out what applies now and acts on a change.
    fn tick_restriction(self: &Arc<Self>) {
        let s = self.settings.read().clone();
        let metered = s.on_metered != PowerAction::Continue && crate::win32::is_metered();
        let battery = s.on_battery != PowerAction::Continue && crate::win32::on_battery();
        let m = if metered { s.on_metered } else { PowerAction::Continue };
        let b = if battery { s.on_battery } else { PowerAction::Continue };
        let now = Restriction { action: m.max(b), metered: m >= b && metered };
        let before = std::mem::replace(&mut *self.restriction.lock(), now);
        if before == now {
            return;
        }
        self.apply_global_rate();
        if now.action == PowerAction::Pause && before.action != PowerAction::Pause {
            let running: Vec<Arc<Item>> = self.items.read().iter().filter(|i| i.is_running()).cloned().collect();
            for item in running {
                item.policy_paused.store(true, Relaxed);
                self.pause(item.id);
            }
        }
        if before.action == PowerAction::Pause && now.action != PowerAction::Pause {
            let waiting: Vec<u64> = self.items.read().iter().filter(|i| i.policy_paused.swap(false, Relaxed)).map(|i| i.id).collect();
            for id in waiting {
                self.start(id);
            }
        }
        self.push_event(Event::Restriction(now));
    }

    /// Keeps one limiter per queue, at the queue's rate. Running downloads hold on to theirs,
    /// so a change applies to them straight away.
    fn sync_queue_limits(&self) {
        let queues = self.queues.read();
        let mut limits = self.queue_limits.write();
        limits.retain(|id, _| queues.iter().any(|q| q.id == *id));
        for q in queues.iter() {
            let rate = q.speed_limit_kbps.saturating_mul(1024);
            limits.entry(q.id).or_insert_with(|| Arc::new(Limiter::new(rate))).set_rate(rate);
        }
    }

    /// The limiter of the queue a download belongs to.
    fn queue_limiter(&self, item: &Item) -> Option<Arc<Limiter>> {
        let qid = item.rec.lock().queue_id?;
        self.queue_limits.read().get(&qid).cloned()
    }

    /// Starts downloads whose automatic retry is due (checked every 2 s).
    fn tick_retry(self: &Arc<Self>) {
        if self.restriction.lock().action == PowerAction::Pause {
            return;
        }
        let now = util::now_unix();
        let due: Vec<u64> = self
            .items
            .read()
            .iter()
            .filter(|i| i.retry_at().is_some_and(|t| t <= now) && !i.is_running())
            .map(|i| i.id)
            .collect();
        for id in due {
            if let Some(item) = self.find(id) {
                item.retry_at.store(0, Relaxed);
                if matches!(item.rec.lock().status, Status::Failed(_)) {
                    self.start(id);
                }
            }
        }
    }

    /// Pauses running downloads whose drive is almost full (checked every 2 s).
    fn tick_disk(&self) {
        let running: Vec<Arc<Item>> = self.items.read().iter().filter(|i| i.is_running()).cloned().collect();
        let mut low: Option<u64> = None;
        for item in running {
            let dir = item.rec.lock().save_dir.clone();
            if let Some(free) = crate::win32::disk_free(&dir) {
                if free < DISK_RESERVE {
                    self.pause(item.id);
                    low = Some(low.map_or(free, |l| l.min(free)));
                }
            }
        }
        if let Some(free) = low {
            self.push_event(Event::DiskFull { free });
        }
    }

    /// Downloads that failed because the network went away: once their server answers
    /// again, they continue (checked every 5 s, one check at a time).
    fn tick_reconnect(self: &Arc<Self>) {
        if !self.settings.read().auto_resume || self.net_probe.load(Relaxed) {
            return;
        }
        let failed: Vec<(u64, String, String)> = self
            .items
            .read()
            .iter()
            .filter(|i| i.net_failed.load(Relaxed) && !i.is_running())
            .filter_map(|i| {
                let r = i.rec.lock();
                matches!(r.status, Status::Failed(_)).then(|| (i.id, r.url.clone(), r.file_name.clone()))
            })
            .collect();
        let Some((_, url, _)) = failed.first().cloned() else { return };
        let Ok(u) = url::Url::parse(&url) else { return };
        let (Some(host), Some(port)) = (u.host_str().map(str::to_string), u.port_or_known_default()) else { return };
        self.net_probe.store(true, Relaxed);
        let inner = self.clone();
        self.rt.spawn(async move {
            let ok = matches!(
                tokio::time::timeout(Duration::from_secs(4), tokio::net::TcpStream::connect((host.as_str(), port))).await,
                Ok(Ok(_))
            );
            if ok {
                let mut names = Vec::new();
                for (id, _, name) in failed {
                    if let Some(item) = inner.find(id) {
                        if item.net_failed.swap(false, Relaxed) {
                            inner.start(id);
                            names.push(name);
                        }
                    }
                }
                if !names.is_empty() {
                    inner.push_event(Event::NetworkResumed { names });
                }
            }
            inner.net_probe.store(false, Relaxed);
        });
    }
}

/// Scans one file with Microsoft Defender's command-line scanner (no window, no automatic
/// removal: the user decides). Exit code 0: clean, 2: a threat was found.
fn scan_with_defender(path: &std::path::Path) -> ScanResult {
    let program_files = std::env::var_os("ProgramFiles").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Program Files"));
    let exe = program_files.join("Windows Defender").join("MpCmdRun.exe");
    if !exe.exists() {
        return ScanResult::Unavailable;
    }
    let mut cmd = std::process::Command::new(exe);
    cmd.args(["-Scan", "-ScanType", "3", "-File"]).arg(path).arg("-DisableRemediation");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    match cmd.output().map(|o| o.status.code()) {
        Ok(Some(0)) => ScanResult::Clean,
        Ok(Some(2)) => ScanResult::Threat,
        _ => ScanResult::Unavailable,
    }
}

/// Whether a download failed because the network went away (it can continue once it's back).
fn is_network_error(e: &anyhow::Error) -> bool {
    use std::io::ErrorKind as K;
    let net = e.chain().any(|c| {
        if let Some(r) = c.downcast_ref::<reqwest::Error>() {
            return r.is_connect() || r.is_timeout() || r.is_request() || r.is_body();
        }
        if let Some(io) = c.downcast_ref::<std::io::Error>() {
            return matches!(
                io.kind(),
                K::ConnectionRefused | K::ConnectionReset | K::ConnectionAborted | K::TimedOut | K::NotConnected
                    | K::BrokenPipe | K::UnexpectedEof | K::HostUnreachable | K::NetworkUnreachable | K::NetworkDown
            );
        }
        false
    });
    let text = format!("{e:#}");
    net || ["connection failed", "connection lost", "connection closed early", "timed out"].iter().any(|t| text.contains(t))
}

/// Whether a download failed because of the server (5xx, 408, 429, rate limited): worth trying
/// again later, unlike a missing file (404) or a refused login (403).
fn is_server_error(e: &anyhow::Error) -> bool {
    if e.chain().any(|c| c.downcast_ref::<Throttled>().is_some()) {
        return true;
    }
    let text = format!("{e:#}");
    text.contains("rate limited")
        || text.contains("FTP server replied 4")
        || text.contains("server responded 408")
        || text.contains("server responded 429")
        || text.contains("server responded 5")
}

/// Whether a download failed because its drive is full.
fn is_disk_full(e: &anyhow::Error) -> bool {
    e.chain().any(|c| {
        c.downcast_ref::<std::io::Error>()
            .is_some_and(|io| matches!(io.raw_os_error(), Some(112) | Some(39)) || io.kind() == std::io::ErrorKind::StorageFull)
    })
}

fn global_rate(s: &Settings) -> u64 {
    if s.speed_limit_enabled {
        s.speed_limit_kbps.max(1).saturating_mul(1024)
    } else {
        0
    }
}

fn short_error(e: &anyhow::Error) -> String {
    let mut msg = format!("{e:#}");
    if msg.len() > 180 {
        let mut cut = 180;
        while !msg.is_char_boundary(cut) {
            cut -= 1;
        }
        msg.truncate(cut);
        msg.push('…');
    }
    msg
}

impl Inner {
    /// The HTTP client the download connections use.
    #[cfg(test)]
    pub(crate) fn part_client(&self) -> &reqwest::Client {
        &self.parts
    }

    fn find(&self, id: u64) -> Option<Arc<Item>> {
        let generation = self.generation.load(Relaxed);
        {
            let mut ix = self.index.lock();
            if ix.0 != generation {
                ix.1 = self.items.read().iter().map(|i| (i.id, i.clone())).collect();
                ix.0 = generation;
            }
            if let Some(item) = ix.1.get(&id) {
                return Some(item.clone());
            }
        }
        // Added a moment ago, before `generation` moved on.
        self.items.read().iter().find(|i| i.id == id).cloned()
    }

    pub(crate) fn push_event(&self, e: Event) {
        if matches!(e, Event::AddRequest { .. }) {
            if let Some(f) = self.attention.get() {
                f();
            }
        }
        self.events.lock().push(e);
        self.repaint();
    }

    pub(crate) fn repaint(&self) {
        if let Some(c) = self.ctx.get() {
            c.request_repaint();
        }
    }

    pub(crate) fn set_integration(&self, s: IntegrationState) {
        *self.integration.lock() = s;
        self.repaint();
    }

    fn mark_dirty(&self) {
        self.dirty.store(true, Relaxed);
    }

    fn start(self: &Arc<Self>, id: u64) {
        let Some(item) = self.find(id) else { return };
        let mut task = item.task.lock();
        if task.is_some() {
            return;
        }
        {
            let mut rec = item.rec.lock();
            if rec.status == Status::Completed {
                return;
            }
            rec.status = Status::Connecting;
        }
        item.user_paused.store(false, Relaxed);
        let token = CancellationToken::new();
        *task = Some(token.clone());
        item.running.store(true, Relaxed);
        CHANGES.fetch_add(1, Relaxed);
        item.log(LogEntry::Started);
        drop(task);
        self.rt.spawn(run_download(self.clone(), item, token));
        self.mark_dirty();
        self.repaint();
    }

    fn pause(&self, id: u64) {
        if let Some(item) = self.find(id) {
            item.user_paused.store(true, Relaxed);
            if let Some(t) = item.task.lock().as_ref() {
                t.cancel();
            }
        }
    }

    fn start_queue(self: &Arc<Self>, id: u64) {
        if let Some(q) = self.queues.write().iter_mut().find(|q| q.id == id) {
            q.active = true;
        }
        for item in self.items.read().iter() {
            if item.rec.lock().queue_id == Some(id) {
                item.user_paused.store(false, Relaxed);
            }
        }
        self.tick_queues();
        self.repaint();
    }

    fn stop_queue(&self, id: u64) {
        if let Some(q) = self.queues.write().iter_mut().find(|q| q.id == id) {
            q.active = false;
        }
        for item in self.items.read().iter() {
            if item.rec.lock().queue_id == Some(id) {
                if let Some(t) = item.task.lock().as_ref() {
                    t.cancel();
                }
            }
        }
        self.repaint();
    }

    fn tick_queues(self: &Arc<Self>) {
        if self.restriction.lock().action == PowerAction::Pause {
            return;
        }
        let active: Vec<(u64, usize, String)> = self
            .queues
            .read()
            .iter()
            .filter(|q| q.active)
            .map(|q| (q.id, q.max_concurrent.max(1), q.display_name().to_string()))
            .collect();
        if active.is_empty() {
            return;
        }
        let items = self.items.read().clone();
        for (qid, max, name) in active {
            let mut members: Vec<&Arc<Item>> = items
                .iter()
                .filter(|i| i.rec.lock().queue_id == Some(qid))
                .collect();
            members.sort_by_key(|i| (i.rec.lock().added_at, i.id));
            let running = members.iter().filter(|i| i.is_running()).count();
            let candidates: Vec<u64> = members
                .iter()
                .filter(|i| {
                    !i.is_running() && !i.user_paused() && i.rec.lock().status == Status::Stopped
                })
                .map(|i| i.id)
                .collect();
            if running == 0 && candidates.is_empty() {
                if let Some(q) = self.queues.write().iter_mut().find(|q| q.id == qid) {
                    q.active = false;
                }
                self.push_event(Event::QueueFinished(name));
                continue;
            }
            for id in candidates.into_iter().take(max.saturating_sub(running)) {
                self.start(id);
            }
        }
    }

    /// Adds downloaded bytes to today's usage, keeping about the last 13 months.
    fn add_usage(&self, bytes: u64) {
        if bytes == 0 {
            return;
        }
        let day = chrono::Local::now().format("%Y-%m-%d").to_string();
        let mut usage = self.usage.lock();
        *usage.entry(day).or_insert(0) += bytes;
        while usage.len() > 400 {
            let oldest = usage.keys().next().cloned();
            if let Some(k) = oldest {
                usage.remove(&k);
            }
        }
    }

    fn tick_stats(&self, dt: f64) {
        let mut sum = TransferSummary { sizes_known: true, ..Default::default() };
        let mut received = 0u64;
        for item in self.items.read().iter() {
            // Finished and paused downloads have nothing to measure (their speed was zeroed on stop).
            if !item.is_running() {
                continue;
            }
            {
                let rec = item.rec.lock();
                sum.active += 1;
                sum.done += rec.downloaded();
                match rec.total_size {
                    Some(t) if t > 0 => sum.total += t,
                    _ => sum.sizes_known = false,
                }
            }
            self.progress_dirty.store(true, Relaxed);
            let total = item.counter.load(Relaxed);
            let running = true;
            let mut st = item.stats.lock();
            let delta = total.saturating_sub(st.last_total);
            st.last_total = total;
            received += delta;
            if running {
                let inst = delta as f64 / dt.max(0.05);
                st.speed = if st.samples == 0 {
                    inst
                } else {
                    st.speed * 0.55 + inst * 0.45
                };
                let s = st.speed as f32;
                st.history.push_back(s);
                while st.history.len() > HISTORY_LEN {
                    st.history.pop_front();
                }
                st.samples += 1;
                st.last_sample = Some(Instant::now());
            } else {
                st.speed = 0.0;
            }
            sum.speed += st.speed;
        }
        self.add_usage(received);
        if let Some(f) = self.status.get() {
            let was_active = self.status_active.swap(sum.active > 0, Relaxed);
            if sum.active > 0 || was_active {
                f(sum);
            }
        }
    }

    /// Removes finished downloads older than `auto_clear_days` from the list (files are kept).
    fn tick_cleanup(&self) {
        let days = self.settings.read().auto_clear_days;
        if days == 0 {
            return;
        }
        let cutoff = util::now_unix() - days as i64 * 86_400;
        let removed = {
            let mut items = self.items.write();
            let before = items.len();
            items.retain(|i| {
                let r = i.rec.lock();
                !(r.status == Status::Completed && r.completed_at.is_some_and(|t| t < cutoff))
            });
            before - items.len()
        };
        if removed > 0 {
            crate::perf::note(&format!("auto-cleanup removed {removed} finished downloads"));
            self.generation.fetch_add(1, Relaxed);
            self.mark_dirty();
        }
    }

    fn tick_schedule(self: &Arc<Self>) {
        use chrono::{Datelike, Local, Timelike};
        let now = Local::now();
        let key = now.timestamp() / 60;
        let day = now.weekday().num_days_from_monday() as usize;
        let hm = (now.hour() as u8, now.minute() as u8);
        let mut to_start = Vec::new();
        let mut to_stop = Vec::new();
        for q in self.queues.write().iter_mut() {
            let s = &q.schedule;
            if !s.enabled || !s.days[day] {
                continue;
            }
            if hm == (s.start_h, s.start_m) && q.last_start_key != Some(key) {
                q.last_start_key = Some(key);
                to_start.push((q.id, q.display_name().to_string()));
            }
            if s.stop_enabled && hm == (s.stop_h, s.stop_m) && q.last_stop_key != Some(key) {
                q.last_stop_key = Some(key);
                to_stop.push((q.id, q.display_name().to_string()));
            }
        }
        for (id, name) in to_stop {
            self.stop_queue(id);
            self.push_event(Event::SchedulerStopped(name));
        }
        for (id, name) in to_start {
            self.push_event(Event::SchedulerStarted(name));
            self.start_queue(id);
        }
    }

    fn save(&self) {
        let persist = Persist {
            next_id: self.next_id.load(Relaxed),
            downloads: self.items.read().iter().map(|i| i.rec.lock().clone()).collect(),
            queues: self.queues.read().clone(),
            settings: self.settings.read().clone(),
            usage: self.usage.lock().clone(),
            logs: self
                .items
                .read()
                .iter()
                .filter(|i| i.rec.lock().status != Status::Completed)
                .filter_map(|i| {
                    let log = i.log.lock();
                    (!log.is_empty()).then(|| (i.id, log.iter().skip(log.len().saturating_sub(LOG_KEEP)).cloned().collect()))
                })
                .collect(),
        };
        if let Some(dir) = self.data_file.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(bytes) = serde_json::to_vec(&persist) {
            crate::perf::note(&format!("save: {:.2} MB", bytes.len() as f64 / 1_048_576.0));
            let tmp = self.data_file.with_extension("json.tmp");
            if std::fs::write(&tmp, &bytes).is_ok() && std::fs::rename(&tmp, &self.data_file).is_ok() {
                // The full state now holds everything the progress file had.
                let _ = std::fs::remove_file(self.data_file.with_file_name(PROGRESS_FILE));
            }
        }
    }

    /// Saves just the running downloads' parts (`PROGRESS_FILE`), so a crash loses little
    /// without rewriting the whole history every 15 s. Loading applies it over the state.
    fn save_progress(&self) {
        let parts: std::collections::HashMap<u64, Vec<Segment>> = self
            .items
            .read()
            .iter()
            .filter(|i| i.is_running())
            .filter_map(|i| {
                let r = i.rec.lock();
                (!r.segments.is_empty()).then(|| (r.id, r.segments.clone()))
            })
            .collect();
        if let Ok(bytes) = serde_json::to_vec(&parts) {
            crate::perf::note(&format!("save progress: {} downloads, {:.1} KB", parts.len(), bytes.len() as f64 / 1024.0));
            let path = self.data_file.with_file_name(PROGRESS_FILE);
            let tmp = path.with_extension("json.tmp");
            if std::fs::write(&tmp, &bytes).is_ok() {
                let _ = std::fs::rename(&tmp, &path);
            }
        }
    }
}

/// Running downloads at a glance (tray tooltip).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TransferSummary {
    pub active: usize,
    /// Bytes per second, all running downloads together.
    pub speed: f64,
    pub done: u64,
    pub total: u64,
    /// False when any running download's size is unknown (no overall percentage then).
    pub sizes_known: bool,
}

async fn tick_loop(inner: Arc<Inner>) {
    let mut iv = tokio::time::interval(Duration::from_millis(500));
    let mut last = Instant::now();
    let mut n: u64 = 0;
    loop {
        iv.tick().await;
        let now = Instant::now();
        crate::perf::time("engine.tick_stats", || inner.tick_stats(now.duration_since(last).as_secs_f64()));
        last = now;
        crate::perf::time("engine.tick_queues", || inner.tick_queues());
        n += 1;
        // Automatic cleanup of old finished downloads: shortly after start, then every minute.
        if n % 120 == 6 {
            inner.tick_cleanup();
        }
        if n % 4 == 0 {
            inner.tick_disk();
        }
        if n % 4 == 2 {
            inner.tick_retry();
        }
        if n % 10 == 5 {
            inner.tick_reconnect();
            inner.tick_restriction();
        }
        if n % 4 == 0 {
            inner.tick_schedule();
            // The timed speed limit starting or ending.
            if inner.settings.read().timed_limit.active_now() != inner.timed_on.load(Relaxed) {
                inner.apply_global_rate();
                inner.repaint();
            }
            // Structural changes are saved within 2 s; bare progress every 15 s, so a crash
            // loses little without rewriting the whole history twice a second.
            let structural = inner.dirty.swap(false, Relaxed);
            let progress = n % 30 == 0 && inner.progress_dirty.load(Relaxed);
            if structural {
                inner.progress_dirty.store(false, Relaxed);
                let i = inner.clone();
                let _ = tokio::task::spawn_blocking(move || crate::perf::time("engine.save", || i.save())).await;
            } else if progress {
                // Only the running downloads' parts, in a small file of their own: the whole
                // history isn't rewritten for it.
                inner.progress_dirty.store(false, Relaxed);
                let i = inner.clone();
                let _ = tokio::task::spawn_blocking(move || crate::perf::time("engine.save_progress", || i.save_progress())).await;
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Networking
// ---------------------------------------------------------------------------

/// Probes with the browser's headers. Some servers reject a browser user-agent or referer
/// coming from a non-browser client, so on failure it retries with only the cookie and
/// returns the header set that worked.
pub async fn probe_adaptive(client: &reqwest::Client, url: &str, headers: &Headers) -> Result<(ProbeInfo, Headers)> {
    match probe(client, url, headers).await {
        Ok(info) => Ok((info, headers.clone())),
        Err(e) => {
            let reduced: Headers = headers
                .iter()
                .filter(|(k, _)| k.eq_ignore_ascii_case("cookie"))
                .cloned()
                .collect();
            if reduced.len() == headers.len() {
                return Err(e);
            }
            match probe(client, url, &reduced).await {
                Ok(info) => Ok((info, reduced)),
                Err(_) => Err(e),
            }
        }
    }
}

pub async fn probe(client: &reqwest::Client, url: &str, headers: &Headers) -> Result<ProbeInfo> {
    if crate::ftp::is_ftp(url) {
        let u = crate::ftp::parse(url)?;
        let (size, resumable) = crate::ftp::probe(&u).await?;
        return Ok(ProbeInfo { size, resumable, file_name: util::filename_from_url(url).map(|n| util::sanitize_filename(&n)), checksum: None });
    }
    let resp = with_headers(client.get(url), headers)
        .header(RANGE, "bytes=0-0")
        .send()
        .await
        .context("connection failed")?;
    let status = resp.status();
    if !status.is_success() {
        bail!("server responded {status}");
    }
    let headers = resp.headers();
    let cd_name = headers
        .get(CONTENT_DISPOSITION)
        .and_then(|v| v.to_str().ok())
        .and_then(util::parse_content_disposition);
    let url_name = util::filename_from_url(resp.url().as_str());
    let (size, resumable) = if status == StatusCode::PARTIAL_CONTENT {
        let total = headers
            .get(CONTENT_RANGE)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.rsplit('/').next())
            .and_then(|t| t.trim().parse::<u64>().ok());
        (total, total.is_some())
    } else {
        (resp.content_length(), false)
    };
    Ok(ProbeInfo {
        size,
        resumable,
        file_name: cd_name.or(url_name).map(|n| util::sanitize_filename(&n)),
        checksum: checksum::from_headers(headers),
    })
}

/// Running downloads' parts between full saves, next to the state file.
const PROGRESS_FILE: &str = "progress.json";

/// GitHub's API, for release assets' published checksums.
const GITHUB_API: &str = "https://api.github.com";

/// A checksum found for a download after it was added. If the download has already finished,
/// it is checked right away.
fn set_found_checksum(inner: &Arc<Inner>, item: &Arc<Item>, hash: String, source: ChecksumSource) {
    {
        let mut r = item.rec.lock();
        if r.checksum.is_some() || !r.checksum_lookup {
            return;
        }
        r.checksum = Some(hash.clone());
        r.checksum_source = Some(source.clone());
        r.checksum_lookup = false;
    }
    item.log(LogEntry::ChecksumFound { hash, source });
    inner.mark_dirty();
    inner.repaint();
    verify_checksum(inner, item);
}

/// Hashes a finished download that has an expected checksum (off the async threads) and
/// reports the result. Does nothing if it isn't finished, has no checksum, or was checked.
fn verify_checksum(inner: &Arc<Inner>, item: &Arc<Item>) {
    let (expected, path, name, source) = {
        let mut r = item.rec.lock();
        if r.status != Status::Completed || r.checksum_ok.is_some() || r.checksum_checking {
            return;
        }
        let Some(expected) = r.checksum.clone() else { return };
        r.checksum_checking = true;
        (expected, r.path(), r.file_name.clone(), r.checksum_source.clone())
    };
    item.touch();
    inner.repaint();
    let (inner, item) = (inner.clone(), item.clone());
    std::thread::spawn(move || {
        let ok = util::file_checksum_matches(&path, &expected).unwrap_or(false);
        {
            let mut r = item.rec.lock();
            r.checksum_checking = false;
            r.checksum_ok = Some(ok);
        }
        item.log(LogEntry::ChecksumChecked(ok));
        inner.mark_dirty();
        let id = item.id;
        inner.push_event(Event::ChecksumChecked { id, name, ok, algo: checksum::algo_name(&expected), source });
    });
}

/// Waits for the checksum check to finish, then unpacks the archive next to it (and, with
/// Settings → Delete the archive, removes it once that worked).
fn extract_after_check(inner: &Arc<Inner>, item: &Arc<Item>, name: String, path: &std::path::Path) {
    let deadline = Instant::now() + Duration::from_secs(600);
    while item.rec.lock().checksum_checking && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(200));
    }
    if item.rec.lock().checksum_ok == Some(false) {
        item.log(LogEntry::ExtractSkipped);
        return;
    }
    match extract_archive(path) {
        Ok((folder, files)) => {
            item.log(LogEntry::Extracted { files, folder: folder.display().to_string() });
            if inner.settings.read().delete_after_extract && std::fs::remove_file(path).is_ok() {
                item.log(LogEntry::ArchiveDeleted);
            }
            inner.push_event(Event::Extracted { id: item.id, name, folder, files });
        }
        Err(e) => {
            let error = short_error(&e);
            item.log(LogEntry::ExtractFailed(error.clone()));
            inner.push_event(Event::ExtractFailed { name, error });
        }
    }
}

/// Archives ByteRush can unpack, by file name.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum ArchiveKind {
    Zip,
    Tar,
    TarGz,
    SevenZ,
}

impl ArchiveKind {
    /// The kind, and the name without its archive extension ("data.tar.gz" → "data").
    pub(crate) fn of(name: &str) -> Option<(Self, String)> {
        let lower = name.to_lowercase();
        [(".tar.gz", Self::TarGz), (".tgz", Self::TarGz), (".tar", Self::Tar), (".zip", Self::Zip), (".7z", Self::SevenZ)]
            .into_iter()
            .find(|(ext, _)| lower.ends_with(ext) && lower.len() > ext.len() && name.is_char_boundary(name.len() - ext.len()))
            .map(|(ext, k)| (k, name[..name.len() - ext.len()].to_string()))
    }
}

/// Where an archive entry goes inside `folder`; None for anything that would land outside it
/// ("../", absolute paths, drive letters).
fn inside(folder: &std::path::Path, entry: &str) -> Option<PathBuf> {
    use std::path::Component;
    let mut out = folder.to_path_buf();
    let mut any = false;
    for c in std::path::Path::new(&entry.replace('\\', "/")).components() {
        match c {
            Component::Normal(part) => {
                out.push(part);
                any = true;
            }
            Component::CurDir => {}
            _ => return None,
        }
    }
    any.then_some(out)
}

/// Writes one archive entry's bytes to `out`, making its folders.
fn write_entry(out: &std::path::Path, data: &mut dyn std::io::Read) -> Result<()> {
    if let Some(dir) = out.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut w = std::fs::File::create(out).with_context(|| format!("cannot create {}", out.display()))?;
    std::io::copy(data, &mut w).with_context(|| format!("cannot unpack {}", out.display()))?;
    Ok(())
}

/// Unpacks a .zip, .tar, .tar.gz/.tgz or .7z into a new folder beside it, named after it
/// ("photos.zip" → "photos", or "photos (2)" if that exists). Entries that would land outside
/// the folder are skipped, and so are links (tar). Returns the folder and how many files it
/// wrote. On failure the half-made folder goes.
pub(crate) fn extract_archive(path: &std::path::Path) -> Result<(PathBuf, usize)> {
    const MAX_ENTRIES: usize = 200_000;
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let (kind, stem) = ArchiveKind::of(&name).ok_or_else(|| anyhow!("not an archive ByteRush can unpack"))?;
    let parent = path.parent().map(PathBuf::from).unwrap_or_default();
    let stem = util::sanitize_filename(&stem);
    let open = || std::fs::File::open(path).with_context(|| format!("cannot open {}", path.display()));
    // Room for it, with the same reserve downloads keep (sizes known up front for zip and 7z;
    // for tar, the archive's own size).
    let need: u64 = match kind {
        ArchiveKind::Zip => {
            let mut a = ::zip::ZipArchive::new(std::io::BufReader::new(open()?)).context("not a readable zip file")?;
            if a.len() > MAX_ENTRIES {
                bail!("the archive holds too many files ({})", a.len());
            }
            (0..a.len()).filter_map(|i| a.by_index_raw(i).ok().map(|f| f.size())).sum()
        }
        ArchiveKind::SevenZ => {
            let r = sevenz_rust2::ArchiveReader::new(open()?, sevenz_rust2::Password::empty()).map_err(|e| anyhow!("not a readable 7z file: {e}"))?;
            if r.archive().files.len() > MAX_ENTRIES {
                bail!("the archive holds too many files ({})", r.archive().files.len());
            }
            r.archive().files.iter().map(|f| f.size()).sum()
        }
        ArchiveKind::Tar | ArchiveKind::TarGz => std::fs::metadata(path).map(|m| m.len()).unwrap_or(0),
    };
    if let Some(free) = crate::win32::disk_free(&parent) {
        if need.saturating_add(DISK_RESERVE) > free {
            bail!("not enough disk space to unpack ({} needed)", util::format_size(need));
        }
    }
    let folder = (1..1000)
        .map(|n| if n == 1 { parent.join(&stem) } else { parent.join(format!("{stem} ({n})")) })
        .find(|p| !p.exists())
        .ok_or_else(|| anyhow!("no free folder name for {stem}"))?;
    std::fs::create_dir_all(&folder).with_context(|| format!("cannot create {}", folder.display()))?;
    let result = (|| -> Result<usize> {
        let mut files = 0;
        match kind {
            ArchiveKind::Zip => {
                let mut a = ::zip::ZipArchive::new(std::io::BufReader::new(open()?)).context("not a readable zip file")?;
                for i in 0..a.len() {
                    let mut entry = a.by_index(i).context("damaged zip entry")?;
                    let Some(out) = entry.enclosed_name().and_then(|rel| inside(&folder, &rel.to_string_lossy())) else { continue };
                    if entry.is_dir() {
                        std::fs::create_dir_all(&out)?;
                    } else {
                        write_entry(&out, &mut entry)?;
                        files += 1;
                    }
                }
            }
            ArchiveKind::Tar | ArchiveKind::TarGz => {
                let file = std::io::BufReader::new(open()?);
                let reader: Box<dyn std::io::Read> =
                    if kind == ArchiveKind::TarGz { Box::new(flate2::read::GzDecoder::new(file)) } else { Box::new(file) };
                let mut a = tar::Archive::new(reader);
                for (n, entry) in a.entries().context("not a readable tar file")?.enumerate() {
                    if n >= MAX_ENTRIES {
                        bail!("the archive holds too many files");
                    }
                    let mut entry = entry.context("damaged tar entry")?;
                    let rel = entry.path().context("damaged tar entry")?.to_string_lossy().to_string();
                    let Some(out) = inside(&folder, &rel) else { continue };
                    match entry.header().entry_type() {
                        tar::EntryType::Directory => std::fs::create_dir_all(&out)?,
                        tar::EntryType::Regular | tar::EntryType::Continuous => {
                            write_entry(&out, &mut entry)?;
                            files += 1;
                        }
                        // Links and devices are left out: they could point outside the folder.
                        _ => {}
                    }
                }
            }
            ArchiveKind::SevenZ => {
                let mut r = sevenz_rust2::ArchiveReader::new(open()?, sevenz_rust2::Password::empty()).map_err(|e| anyhow!("not a readable 7z file: {e}"))?;
                let mut failure: Option<anyhow::Error> = None;
                r.for_each_entries(|entry, data| {
                    let Some(out) = inside(&folder, entry.name()) else {
                        std::io::copy(data, &mut std::io::sink())?;
                        return Ok(true);
                    };
                    if entry.is_directory() {
                        std::fs::create_dir_all(&out)?;
                    } else if let Err(e) = write_entry(&out, data) {
                        failure = Some(e);
                        return Ok(false);
                    } else {
                        files += 1;
                    }
                    Ok(true)
                })
                .map_err(|e| anyhow!("cannot unpack the 7z file: {e}"))?;
                if let Some(e) = failure {
                    return Err(e);
                }
            }
        }
        Ok(files)
    })();
    match result {
        Ok(files) => Ok((folder, files)),
        Err(e) => {
            let _ = std::fs::remove_dir_all(&folder);
            Err(e)
        }
    }
}

fn build_segments(size: Option<u64>, resumable: bool, conns: u64) -> Vec<Segment> {
    match size {
        Some(sz) if resumable && sz > 0 => {
            let n = conns.min((sz / MIN_PART).max(1)).max(1);
            let part = sz / n;
            (0..n)
                .map(|i| Segment {
                    start: i * part,
                    end: if i == n - 1 { sz } else { (i + 1) * part },
                    downloaded: 0,
                })
                .collect()
        }
        Some(sz) => vec![Segment { start: 0, end: sz, downloaded: 0 }],
        None => vec![Segment { start: 0, end: OPEN_END, downloaded: 0 }],
    }
}

/// Splits the segment with the most bytes left in half, giving the back half to a new connection.
fn split_largest(item: &Item, min: u64) -> Option<usize> {
    let mut r = item.rec.lock();
    if !r.resumable || r.total_size.is_none() {
        return None;
    }
    let (idx, rem) = r
        .segments
        .iter()
        .enumerate()
        .filter(|(_, s)| !s.is_done() && !s.is_open())
        .map(|(i, s)| (i, s.remaining()))
        .max_by_key(|x| x.1)?;
    if rem < min {
        return None;
    }
    let seg = &mut r.segments[idx];
    let mid = seg.pos() + rem / 2;
    let old_end = seg.end;
    seg.end = mid;
    r.segments.push(Segment { start: mid, end: old_end, downloaded: 0 });
    Some(r.segments.len() - 1)
}

async fn run_download(inner: Arc<Inner>, item: Arc<Item>, token: CancellationToken) {
    let result = download(&inner, &item, &token).await;
    let (name, path) = {
        let rec = item.rec.lock();
        (rec.file_name.clone(), rec.path())
    };
    let event = {
        let mut rec = item.rec.lock();
        match result {
            Ok(()) => {
                rec.status = Status::Completed;
                rec.completed_at = Some(util::now_unix());
                // Session cookies are only needed while downloading; don't keep them on disk.
                rec.headers.retain(|(k, _)| !k.eq_ignore_ascii_case("cookie"));
                // The part map only matters for resuming; finished downloads keep just their size.
                rec.segments.clear();
                // Fully written now: back to an ordinary file.
                if let Ok(f) = std::fs::OpenOptions::new().write(true).open(&path) {
                    util::set_sparse(&f, false);
                }
                Some(Event::Completed { id: item.id, name, path })
            }
            Err(_) if token.is_cancelled() => {
                rec.status = Status::Stopped;
                None
            }
            Err(e) if is_disk_full(&e) => {
                // Not a failure: it can continue once there's space. Paused, with a warning.
                rec.status = Status::Stopped;
                Some(Event::DiskFull { free: crate::win32::disk_free(&rec.save_dir).unwrap_or(0) })
            }
            Err(e) => {
                let msg = short_error(&e);
                rec.status = Status::Failed(msg.clone());
                let net = is_network_error(&e);
                item.net_failed.store(net, Relaxed);
                // Server trouble (or a lost network with auto-resume off): try again later.
                let (retry, max, resume) = {
                    let s = inner.settings.read();
                    (s.retry_failed, s.retry_max, s.auto_resume)
                };
                let retry_minutes = (retry && (is_server_error(&e) || (net && !resume)))
                    .then(|| item.retries.fetch_add(1, Relaxed) + 1)
                    .filter(|attempt| *attempt <= max)
                    .map(|attempt| {
                        let minutes = RETRY_MINUTES[(attempt as usize - 1).min(RETRY_MINUTES.len() - 1)];
                        item.retry_at.store(util::now_unix() + minutes as i64 * 60, Relaxed);
                        (attempt, minutes)
                    });
                if let Some((attempt, minutes)) = retry_minutes {
                    item.log(LogEntry::Failed(msg.clone()));
                    item.log(LogEntry::RetryLater { attempt, max, minutes });
                }
                Some(Event::Failed { id: item.id, name, error: msg, retry_minutes: retry_minutes.map(|r| r.1) })
            }
        }
    };
    {
        let mut task = item.task.lock();
        *task = None;
        item.running.store(false, Relaxed);
        CHANGES.fetch_add(1, Relaxed);
    }
    match &event {
        Some(Event::Completed { .. }) => {
            item.clear_retry();
            item.log(LogEntry::Finished);
        }
        Some(Event::DiskFull { .. }) => item.log(LogEntry::DiskFull),
        // Already logged with its retry.
        Some(Event::Failed { retry_minutes: Some(_), .. }) => {}
        Some(Event::Failed { .. }) if item.net_failed.load(Relaxed) => item.log(LogEntry::NetworkLost),
        Some(Event::Failed { error, .. }) => item.log(LogEntry::Failed(error.clone())),
        _ => item.log(LogEntry::Paused),
    }
    // Count what arrived since the last stats tick (the usage line would miss it otherwise).
    let rest = {
        let mut st = item.stats.lock();
        st.speed = 0.0;
        let total = item.counter.load(Relaxed);
        let rest = total.saturating_sub(st.last_total);
        st.last_total = total;
        rest
    };
    inner.add_usage(rest);
    inner.mark_dirty();
    // Virus scan (optional): Microsoft Defender checks the finished file.
    if let Some(Event::Completed { name, path, .. }) = &event {
        if inner.settings.read().scan_downloads {
            let (inner, item, name, path) = (inner.clone(), item.clone(), name.clone(), path.clone());
            std::thread::spawn(move || {
                let result = scan_with_defender(&path);
                item.log(LogEntry::Scanned(result));
                inner.push_event(Event::Scanned { name, result });
            });
        }
    }
    // An expected checksum: hash the file off the async threads and report the result.
    if matches!(&event, Some(Event::Completed { .. })) {
        verify_checksum(&inner, &item);
    }
    // Unpack a finished archive (optional), once its checksum (if any) has been checked.
    if let Some(Event::Completed { name, path, .. }) = &event {
        if inner.settings.read().auto_extract && ArchiveKind::of(name).is_some() {
            let (inner, item, name, path) = (inner.clone(), item.clone(), name.clone(), path.clone());
            std::thread::spawn(move || extract_after_check(&inner, &item, name, &path));
        }
    }
    match event {
        Some(e) => inner.push_event(e),
        None => inner.repaint(),
    }
    inner.tick_queues();
}

async fn download(inner: &Arc<Inner>, item: &Arc<Item>, token: &CancellationToken) -> Result<()> {
    let (url, path, has_segments, resumable, conns, headers) = {
        let r = item.rec.lock();
        (
            r.url.clone(),
            r.path(),
            !r.segments.is_empty(),
            r.resumable,
            r.connections.max(1) as usize,
            r.headers.clone(),
        )
    };

    let max_retries = inner.settings.read().max_retries;
    if !has_segments || !resumable || !path.exists() {
        let mut attempt = 0u32;
        let (info, working_headers) = loop {
            let res = tokio::select! {
                r = probe_adaptive(&inner.client, &url, &headers) => r,
                _ = token.cancelled() => bail!("cancelled"),
            };
            match res {
                Ok(found) => break found,
                Err(e) => {
                    attempt += 1;
                    if attempt > max_retries {
                        return Err(e);
                    }
                    let delay = Duration::from_millis(400 * (1u64 << attempt.min(5)));
                    tokio::select! {
                        _ = tokio::time::sleep(delay) => {}
                        _ = token.cancelled() => bail!("cancelled"),
                    }
                }
            }
        };
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("cannot create folder {}", parent.display()))?;
        }
        let file = std::fs::File::create(&path)
            .with_context(|| format!("cannot create {}", path.display()))?;
        if let Some(size) = info.size {
            if info.resumable {
                util::set_sparse(&file, true);
            }
            file.set_len(size).context("cannot allocate file")?;
        }
        let mut r = item.rec.lock();
        if r.checksum_lookup && r.checksum.is_none() {
            if let Some(h) = info.checksum.clone() {
                r.checksum = Some(h.clone());
                r.checksum_source = Some(ChecksumSource::Server);
                r.checksum_lookup = false;
                item.log(LogEntry::ChecksumFound { hash: h, source: ChecksumSource::Server });
            }
        }
        r.headers = working_headers;
        r.total_size = info.size;
        r.resumable = info.resumable;
        r.segments = build_segments(info.size, info.resumable, conns as u64);
        let parts = r.segments.len();
        drop(r);
        item.log(LogEntry::Info { size: info.size, resumable: info.resumable, parts });
    }

    item.rec.lock().status = Status::Downloading;
    item.touch();
    inner.mark_dirty();
    inner.repaint();

    let job = token.child_token();
    let mut sched = Scheduler {
        inner: inner.clone(),
        item: item.clone(),
        job: job.clone(),
        max_retries,
        set: JoinSet::new(),
        active: std::collections::HashSet::new(),
        limit: conns,
    };
    sched.refill(Duration::ZERO);

    let mut first_error = None;
    let mut throttle_streak = 0u32;
    while let Some(joined) = sched.set.join_next().await {
        let (idx, res) = match joined {
            Ok(v) => v,
            Err(e) => {
                first_error.get_or_insert_with(|| anyhow!("worker crashed: {e}"));
                job.cancel();
                continue;
            }
        };
        sched.active.remove(&idx);
        match res {
            Ok(Exit::Done) => throttle_streak = 0,
            Ok(Exit::Throttled) => {
                if sched.active.is_empty() {
                    // Even a single connection is refused: back off, and eventually give up.
                    throttle_streak += 1;
                    sched.limit = 1;
                    if throttle_streak > max_retries.max(3) {
                        first_error.get_or_insert_with(|| anyhow!("server keeps refusing connections (rate limited)"));
                        job.cancel();
                        continue;
                    }
                } else {
                    // Too many connections for this server: keep only the ones that work.
                    // The throttled part is picked up again when one of them frees up.
                    sched.limit = sched.active.len();
                    sched.item.log(LogEntry::Throttled { conns: sched.limit });
                }
            }
            Err(e) => {
                if first_error.is_none() && !job.is_cancelled() {
                    first_error = Some(e);
                }
                job.cancel();
                continue;
            }
        }
        if first_error.is_none() && !job.is_cancelled() {
            let delay = if sched.active.is_empty() && throttle_streak > 0 {
                Duration::from_millis(500 * (1u64 << throttle_streak.min(5)))
            } else {
                Duration::ZERO
            };
            sched.refill(delay);
        }
    }

    if token.is_cancelled() {
        bail!("cancelled");
    }
    if let Some(e) = first_error {
        return Err(e);
    }
    let mut r = item.rec.lock();
    if !r.segments.iter().all(|s| s.is_done()) {
        bail!("download incomplete");
    }
    if r.total_size.is_none() {
        r.total_size = Some(r.downloaded());
    }
    Ok(())
}

/// A server answered 429 Too Many Requests or 503 Service Unavailable.
#[derive(Debug)]
struct Throttled(StatusCode);

impl std::fmt::Display for Throttled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "server responded {} (rate limited)", self.0)
    }
}

impl std::error::Error for Throttled {}

enum Exit {
    /// The part is complete.
    Done,
    /// The server refused this connection; the part is left for another one.
    Throttled,
}

/// Hands unfinished parts to connections, up to `limit` at a time.
struct Scheduler {
    inner: Arc<Inner>,
    item: Arc<Item>,
    job: CancellationToken,
    max_retries: u32,
    set: JoinSet<(usize, Result<Exit>)>,
    active: std::collections::HashSet<usize>,
    limit: usize,
}

impl Scheduler {
    fn launch(&mut self, idx: usize, delay: Duration) {
        self.active.insert(idx);
        let (inner, item, job, retries) = (self.inner.clone(), self.item.clone(), self.job.clone(), self.max_retries);
        self.set.spawn(async move { (idx, worker(inner, item, idx, job, retries, delay).await) });
    }

    /// Starts connections until the limit is reached: first for parts nobody is working on,
    /// then by splitting the largest remaining part.
    fn refill(&mut self, delay: Duration) {
        while self.active.len() < self.limit {
            let orphan = self
                .item
                .rec
                .lock()
                .segments
                .iter()
                .enumerate()
                .find(|(i, s)| !s.is_done() && !self.active.contains(i))
                .map(|(i, _)| i);
            let split = || split_largest(&self.item, MIN_SPLIT).or_else(|| split_largest(&self.item, ENDGAME_SPLIT));
            match orphan.or_else(split) {
                Some(idx) => self.launch(idx, delay),
                None => break,
            }
        }
    }
}

async fn worker(
    inner: Arc<Inner>,
    item: Arc<Item>,
    idx: usize,
    token: CancellationToken,
    max_retries: u32,
    start_delay: Duration,
) -> Result<Exit> {
    if !start_delay.is_zero() {
        tokio::select! {
            _ = tokio::time::sleep(start_delay) => {}
            _ = token.cancelled() => bail!("cancelled"),
        }
    }
    let mut attempt = 0u32;
    loop {
        if token.is_cancelled() {
            bail!("cancelled");
        }
        let before = item.rec.lock().segments[idx].downloaded;
        match fetch_segment(&inner, &item, idx, &token).await {
            Ok(()) => return Ok(Exit::Done),
            Err(e) => {
                if token.is_cancelled() {
                    bail!("cancelled");
                }
                if e.is::<Throttled>() {
                    return Ok(Exit::Throttled);
                }
                let (resumable, after) = {
                    let r = item.rec.lock();
                    (r.resumable, r.segments[idx].downloaded)
                };
                if after > before {
                    attempt = 0; // made progress: the connection is flaky, not dead
                }
                attempt += 1;
                if !resumable || attempt > max_retries {
                    return Err(e);
                }
                if !token.is_cancelled() {
                    item.log(LogEntry::Retry { part: idx + 1, error: short_error(&e) });
                }
                let delay = Duration::from_millis(400 * (1u64 << attempt.min(5)));
                tokio::select! {
                    _ = tokio::time::sleep(delay) => {}
                    _ = token.cancelled() => bail!("cancelled"),
                }
            }
        }
    }
}

async fn fetch_segment(
    inner: &Inner,
    item: &Item,
    idx: usize,
    token: &CancellationToken,
) -> Result<()> {
    let (url, path, resumable, pos, end, headers) = {
        let r = item.rec.lock();
        let s = &r.segments[idx];
        (r.url.clone(), r.path(), r.resumable, s.pos(), s.end, r.headers.clone())
    };
    if end != OPEN_END && pos >= end {
        return Ok(());
    }
    if crate::ftp::is_ftp(&url) {
        return fetch_segment_ftp(inner, item, idx, token, &url, &path, pos).await;
    }

    let mut req = with_headers(inner.parts.get(&url), &headers);
    if resumable {
        let range = if end == OPEN_END {
            format!("bytes={pos}-")
        } else {
            format!("bytes={}-{}", pos, end - 1)
        };
        req = req.header(RANGE, range);
    }
    let resp = tokio::select! {
        r = req.send() => r.context("connection failed")?,
        _ = token.cancelled() => bail!("cancelled"),
    };
    let status = resp.status();
    if status == StatusCode::TOO_MANY_REQUESTS || status == StatusCode::SERVICE_UNAVAILABLE {
        return Err(Throttled(status).into());
    }
    if !status.is_success() {
        bail!("server responded {status}");
    }
    if resumable && pos > 0 && status != StatusCode::PARTIAL_CONTENT {
        bail!("server ignored the range request");
    }

    let file = std::fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .with_context(|| format!("cannot open {}", path.display()))?;
    let queue_limit = inner.queue_limiter(item);
    let mut stream = resp.bytes_stream();
    // Received bytes are collected and written in bigger pieces (every 256 KB or 150 ms):
    // far fewer disk writes and lock round-trips than one per network chunk. Whatever is
    // buffered is still written when the connection drops or the download is paused.
    let mut buf: Vec<u8> = Vec::with_capacity(WRITE_BUF);
    let mut last_flush = Instant::now();
    loop {
        let next = tokio::select! {
            c = stream.next() => c,
            _ = token.cancelled() => {
                flush_part(item, idx, &file, &mut buf)?;
                bail!("cancelled");
            }
        };
        let chunk = match next {
            Some(Ok(c)) => c,
            Some(Err(e)) => {
                flush_part(item, idx, &file, &mut buf)?;
                return Err(anyhow::Error::from(e).context("connection lost"));
            }
            None => {
                flush_part(item, idx, &file, &mut buf)?;
                break;
            }
        };
        if chunk.is_empty() {
            continue;
        }
        item.limiter.acquire(chunk.len()).await;
        if let Some(q) = &queue_limit {
            q.acquire(chunk.len()).await;
        }
        inner.global.acquire(chunk.len()).await;
        buf.extend_from_slice(&chunk);
        if (buf.len() >= WRITE_BUF || last_flush.elapsed() >= FLUSH_EVERY) && flush_part(item, idx, &file, &mut buf)? {
            // This part is complete (or another connection took over the rest of it).
            return Ok(());
        }
        if buf.is_empty() {
            last_flush = Instant::now();
        }
    }

    let mut r = item.rec.lock();
    let s = &mut r.segments[idx];
    if s.is_open() {
        s.end = s.pos();
        return Ok(());
    }
    if s.pos() < s.end {
        bail!("connection closed early");
    }
    Ok(())
}

/// `fetch_segment` over FTP: one control and one data connection from `pos`.
async fn fetch_segment_ftp(inner: &Inner, item: &Item, idx: usize, token: &CancellationToken, url: &str, path: &std::path::Path, pos: u64) -> Result<()> {
    use tokio::io::AsyncReadExt;
    let u = crate::ftp::parse(url)?;
    let opened = tokio::select! {
        r = crate::ftp::open_at(&u, pos) => r,
        _ = token.cancelled() => bail!("cancelled"),
    };
    // A connection limit is handled like HTTP 429: carry on with fewer connections.
    let (_control, mut data) = opened.map_err(|e| {
        if e.downcast_ref::<crate::ftp::TooMany>().is_some() {
            anyhow::Error::from(Throttled(StatusCode::SERVICE_UNAVAILABLE))
        } else {
            e
        }
    })?;
    let file = std::fs::OpenOptions::new()
        .write(true)
        .open(path)
        .with_context(|| format!("cannot open {}", path.display()))?;
    let queue_limit = inner.queue_limiter(item);
    let mut chunk = vec![0u8; 64 * 1024];
    let mut buf: Vec<u8> = Vec::with_capacity(WRITE_BUF);
    let mut last_flush = Instant::now();
    loop {
        let read = tokio::select! {
            r = tokio::time::timeout(Duration::from_secs(40), data.read(&mut chunk)) => r,
            _ = token.cancelled() => {
                flush_part(item, idx, &file, &mut buf)?;
                bail!("cancelled");
            }
        };
        let n = match read {
            Err(_) => {
                flush_part(item, idx, &file, &mut buf)?;
                bail!("timed out");
            }
            Ok(Err(e)) => {
                flush_part(item, idx, &file, &mut buf)?;
                return Err(anyhow::Error::from(e).context("connection lost"));
            }
            Ok(Ok(0)) => {
                flush_part(item, idx, &file, &mut buf)?;
                break;
            }
            Ok(Ok(n)) => n,
        };
        item.limiter.acquire(n).await;
        if let Some(q) = &queue_limit {
            q.acquire(n).await;
        }
        inner.global.acquire(n).await;
        buf.extend_from_slice(&chunk[..n]);
        if (buf.len() >= WRITE_BUF || last_flush.elapsed() >= FLUSH_EVERY) && flush_part(item, idx, &file, &mut buf)? {
            return Ok(());
        }
        if buf.is_empty() {
            last_flush = Instant::now();
        }
    }
    let mut r = item.rec.lock();
    let s = &mut r.segments[idx];
    if s.is_open() {
        s.end = s.pos();
        return Ok(());
    }
    if s.pos() < s.end {
        bail!("connection closed early");
    }
    Ok(())
}

/// Writes `buf` at the part's current position and clears it. Returns true when the part is
/// done, including when another connection split it and took over what's left. The write runs
/// with `block_in_place`, so the async runtime moves other tasks off this thread meanwhile.
fn flush_part(item: &Item, idx: usize, file: &std::fs::File, buf: &mut Vec<u8>) -> Result<bool> {
    if buf.is_empty() {
        return Ok(item.rec.lock().segments[idx].is_done());
    }
    let n = buf.len();
    // The part's end can shrink at any time when another connection splits it.
    let (pos, take) = {
        let r = item.rec.lock();
        let s = &r.segments[idx];
        let p = s.pos();
        (p, if s.is_open() { n } else { (s.end.saturating_sub(p) as usize).min(n) })
    };
    if take > 0 {
        tokio::task::block_in_place(|| util::write_all_at(file, &buf[..take], pos)).context("disk write failed")?;
    }
    let done = {
        let mut r = item.rec.lock();
        let s = &mut r.segments[idx];
        s.downloaded += take as u64;
        // A split between reading the end and here can shorten the part below what was just
        // written; the bytes past it are correct but belong to the new part, so cap the count.
        if !s.is_open() {
            s.downloaded = s.downloaded.min(s.end.saturating_sub(s.start));
        }
        s.is_done()
    };
    item.counter.fetch_add(take as u64, Relaxed);
    buf.clear();
    Ok(take < n || done)
}

#[cfg(test)]
#[path = "engine_tests.rs"]
mod tests;

/// Downloads the installer at `url` to a temporary folder after checking it against the
/// release's checksum file (`sums_url`, "sha256  file name" lines).
async fn fetch_installer(client: &reqwest::Client, url: &str, sums_url: &str) -> Result<std::path::PathBuf> {
    let ua = concat!("ByteRush/", env!("CARGO_PKG_VERSION"));
    let name = url.rsplit('/').next().filter(|n| !n.is_empty()).unwrap_or("ByteRush-setup.exe").to_string();
    let sums = client.get(sums_url).header("User-Agent", ua).send().await?.error_for_status()?.text().await?;
    let expected = sums
        .lines()
        .find_map(|l| {
            let (hash, file) = l.split_once(char::is_whitespace)?;
            (file.trim().trim_start_matches('*') == name).then(|| hash.trim().to_lowercase())
        })
        .ok_or_else(|| anyhow!("no checksum for {name}"))?;
    let bytes = client.get(url).header("User-Agent", ua).send().await?.error_for_status()?.bytes().await?;
    if util::sha256_hex(&bytes) != expected {
        bail!("the downloaded installer doesn't match its checksum");
    }
    let dir = std::env::temp_dir().join("ByteRush-update");
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(&name);
    std::fs::write(&path, &bytes)?;
    Ok(path)
}

#[cfg(test)]
mod update_tests {
    /// Needs the network: downloads the real 0.1.7 installer from GitHub.
    #[test]
    #[ignore]
    fn fetches_and_verifies_release_installer() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let client = reqwest::Client::new();
        let base = "https://github.com/smirsyad/byterush/releases/download";
        let exe = format!("{base}/v0.1.7/ByteRush-0.1.7-setup-x64.exe");
        let path = rt.block_on(super::fetch_installer(&client, &exe, &format!("{base}/v0.1.7/SHA256SUMS-0.1.7.txt"))).unwrap();
        assert!(std::fs::metadata(&path).unwrap().len() > 1_000_000);
        // A checksum file without that installer is refused.
        assert!(rt.block_on(super::fetch_installer(&client, &exe, &format!("{base}/v0.1.6/SHA256SUMS-0.1.6.txt"))).is_err());
    }
}

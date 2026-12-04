//! Display rows for the download list, kept incrementally up to date.
//!
//! Rebuilding every row every frame is fine for a few dozen downloads but not for a long
//! history: with 30,000 entries it cost ~25 ms per frame. Instead, the cache copies a row
//! only when its download is running, has just stopped, or its version changed, and it
//! recomputes the filtered/sorted view and the sidebar counts only when something they
//! depend on changed.

use super::anim::lerp_color;
use super::app::{Filter, SortKey};
use super::theme::Palette;
use crate::engine::{Engine, Item};
use crate::i18n::tr;
use crate::model::*;
use egui::Color32;
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

pub(crate) struct RowData {
    pub id: u64,
    pub rec: DownloadRecord,
    pub speed: f64,
    pub running: bool,
    pub waiting: bool,
    /// A failed download's automatic retry is due then (unix seconds).
    pub retry_at: Option<i64>,
    pub downloaded: u64,
    pub category: Category,
    pub host: String,
    lower_name: String,
    lower_url: String,
}

impl RowData {
    fn build(item: &Item, active_queues: &HashSet<u64>) -> Self {
        let rec = item.rec.lock().clone();
        let mut row = Self {
            id: item.id,
            category: rec.category(),
            host: rec.host(),
            lower_name: rec.file_name.to_lowercase(),
            lower_url: rec.url.to_lowercase(),
            downloaded: 0,
            speed: 0.0,
            running: false,
            waiting: false,
            retry_at: None,
            rec,
        };
        row.refresh_live(item, active_queues);
        row
    }

    /// Re-reads the record and live stats; derived text is recomputed only if the name changed.
    fn update(&mut self, item: &Item, active_queues: &HashSet<u64>) {
        let rec = item.rec.lock().clone();
        if rec.file_name != self.rec.file_name {
            self.lower_name = rec.file_name.to_lowercase();
            self.category = rec.category();
        }
        self.rec = rec;
        self.refresh_live(item, active_queues);
    }

    fn refresh_live(&mut self, item: &Item, active_queues: &HashSet<u64>) {
        self.running = item.is_running();
        self.retry_at = item.retry_at().filter(|_| !self.running);
        self.speed = if self.running { item.stats.lock().speed } else { 0.0 };
        self.downloaded = self.rec.downloaded();
        self.waiting = !self.running
            && self.rec.status == Status::Stopped
            && !item.user_paused()
            && self.rec.queue_id.is_some_and(|q| active_queues.contains(&q));
    }

    /// Everything that affects filtering, counts or a non-live sort order.
    fn structural_key(&self) -> (u8, bool, bool, Option<u64>, Option<u64>) {
        (self.status_rank(), self.is_active(), self.running, self.rec.queue_id, self.rec.total_size)
    }

    pub fn progress(&self) -> Option<f32> {
        if self.rec.status == Status::Completed {
            return Some(1.0);
        }
        let total = self.rec.total_size?;
        if total == 0 {
            return Some(0.0);
        }
        Some((self.downloaded as f64 / total as f64).min(1.0) as f32)
    }

    pub fn is_failed(&self) -> bool {
        matches!(self.rec.status, Status::Failed(_))
    }

    pub fn status_text(&self) -> &'static str {
        tr(match &self.rec.status {
            Status::Completed => "st.completed",
            Status::Failed(_) => "st.failed",
            Status::Connecting => "st.connecting",
            Status::Downloading => "st.downloading",
            Status::Stopped if self.running => "st.stopping",
            Status::Stopped if self.waiting => "st.queued",
            Status::Stopped if self.downloaded > 0 => "st.paused",
            Status::Stopped => "st.ready",
        })
    }

    /// `status_text`, except that a download that hasn't started, waiting in a scheduled queue
    /// that isn't running yet, says when it starts ("Starts 02:00") instead of "Ready".
    pub fn status_label(&self, queues: &[Queue]) -> String {
        if self.rec.status == Status::Stopped && !self.running && !self.waiting && self.downloaded == 0 {
            if let Some(q) = self.rec.queue_id.and_then(|id| queues.iter().find(|q| q.id == id)) {
                if q.schedule.enabled && !q.active {
                    let time = format!("{:02}:{:02}", q.schedule.start_h, q.schedule.start_m);
                    return crate::i18n::trf("q.sub_starts", &[("time", &time)]);
                }
            }
        }
        self.status_text().to_string()
    }

    pub fn status_rank(&self) -> u8 {
        match &self.rec.status {
            Status::Downloading => 0,
            Status::Connecting => 1,
            Status::Stopped if self.waiting => 2,
            Status::Stopped => 3,
            Status::Failed(_) => 4,
            Status::Completed => 5,
        }
    }

    pub fn eta(&self) -> Option<f64> {
        let total = self.rec.total_size?;
        if !self.running || self.speed < 1.0 {
            return None;
        }
        Some(total.saturating_sub(self.downloaded) as f64 / self.speed)
    }

    pub fn is_active(&self) -> bool {
        self.running || matches!(self.rec.status, Status::Downloading | Status::Connecting)
    }
}

pub(crate) fn status_color(pal: &Palette, r: &RowData) -> Color32 {
    match &r.rec.status {
        Status::Completed => pal.success,
        Status::Failed(_) => pal.danger,
        Status::Downloading => pal.accent,
        Status::Connecting => lerp_color(pal.accent, pal.text_dim, 0.35),
        Status::Stopped if r.waiting || r.running => pal.text_dim,
        Status::Stopped if r.downloaded > 0 => pal.warning,
        Status::Stopped => pal.text_dim,
    }
}

#[derive(Default)]
pub(crate) struct Counts {
    pub all: usize,
    pub active: usize,
    pub done: usize,
    pub unfinished: usize,
    pub waiting: usize,
    /// Failed downloads waiting for their automatic retry.
    pub retrying: usize,
    pub categories: HashMap<Category, usize>,
    pub queues: HashMap<u64, usize>,
}

#[derive(Default)]
pub(crate) struct RowCache {
    generation: Option<u64>,
    queue_sig: Vec<u64>,
    pub items: Vec<Arc<Item>>,
    versions: Vec<u64>,
    was_running: Vec<bool>,
    /// Indices of the rows that were running at the last full check.
    running_idx: Vec<usize>,
    /// `engine::changes()` at the last full check; while it stays the same, only running rows
    /// need updating (a long history would otherwise cost a pass over every download per frame).
    changes_seen: Option<u64>,
    pub rows: Vec<RowData>,
    pub index: HashMap<u64, usize>,
    /// Bumped by structural changes (status, queue, running state, size, list membership).
    rev: u64,
    /// Bumped by live changes only (progress, speed).
    live_rev: u64,
    counts_rev: Option<u64>,
    /// True on frames where every row was rebuilt (downloads added or removed).
    pub rebuilt: bool,
    pub counts: Counts,
    pub total_speed: f64,
    pub any_running: bool,
    view_key: Option<(u64, Filter, String, SortKey, bool, u8, i32)>,
    view_live_rev: u64,
    view_live_at: f64,
    pub visible: Vec<usize>,
    pub visible_ids: Vec<u64>,
    /// While sorted by date added: each visible row's date group, and how many rows each group
    /// has (folded groups included).
    pub groups: Option<Groups>,
}

#[derive(Default)]
pub(crate) struct Groups {
    pub of_visible: Vec<u8>,
    pub counts: [usize; GROUP_COUNT],
}

pub(crate) const GROUP_COUNT: usize = 4;
pub(crate) const GROUP_KEYS: [&str; GROUP_COUNT] = ["grp.today", "grp.yesterday", "grp.week", "grp.earlier"];

/// Which date group a download added at `ts` falls in: 0 today, 1 yesterday, 2 the 5 days
/// before, 3 earlier.
pub(crate) fn date_group(ts: i64, today: chrono::NaiveDate) -> u8 {
    let Some(d) = chrono::DateTime::from_timestamp(ts, 0).map(|d| d.with_timezone(&chrono::Local).date_naive()) else { return 3 };
    match (today - d).num_days() {
        i64::MIN..=0 => 0,
        1 => 1,
        2..=6 => 2,
        _ => 3,
    }
}

impl RowCache {
    pub fn row(&self, id: u64) -> Option<&RowData> {
        self.index.get(&id).map(|&i| &self.rows[i])
    }

    pub fn item(&self, id: u64) -> Option<&Arc<Item>> {
        self.index.get(&id).map(|&i| &self.items[i])
    }

    pub fn refresh(&mut self, engine: &Engine, queues: &[Queue]) {
        let active: HashSet<u64> = queues.iter().filter(|q| q.active).map(|q| q.id).collect();
        let mut sig: Vec<u64> = active.iter().copied().collect();
        sig.sort_unstable();
        let generation = engine.generation();
        // Read before looking at the rows: a change made while they're read shows next frame.
        let changes = crate::engine::changes();
        let mut full = true;
        self.rebuilt = false;

        let generation_changed = self.generation != Some(generation);
        if generation_changed && self.try_append(engine, &active) {
            // New downloads were appended at the end: only they needed building.
            self.generation = Some(generation);
            self.rev += 1;
            self.rebuilt = true;
        } else if !generation_changed && sig != self.queue_sig {
            // A queue started or stopped: only the "queued" flags change, no records are copied.
            for (row, item) in self.rows.iter_mut().zip(&self.items) {
                row.waiting = !row.running
                    && row.rec.status == Status::Stopped
                    && !item.user_paused()
                    && row.rec.queue_id.is_some_and(|q| active.contains(&q));
            }
            self.queue_sig = sig.clone();
            self.rev += 1;
        }
        if self.generation != Some(generation) || sig != self.queue_sig {
            // Downloads were removed (or the list changed in another way): rebuild everything.
            self.items = engine.items();
            self.rows = self.items.iter().map(|it| RowData::build(it, &active)).collect();
            self.versions = self.items.iter().map(|it| it.version()).collect();
            self.was_running = self.rows.iter().map(|r| r.running).collect();
            self.index = self.rows.iter().enumerate().map(|(i, r)| (r.id, i)).collect();
            self.generation = Some(generation);
            self.queue_sig = sig;
            self.rev += 1;
            self.rebuilt = true;
        } else if self.changes_seen == Some(changes) {
            // Nothing changed anywhere: only running rows move (progress and speed).
            full = false;
            for k in 0..self.running_idx.len() {
                let i = self.running_idx[k];
                let item = &self.items[i];
                let before = self.rows[i].structural_key();
                self.rows[i].update(item, &active);
                if self.rows[i].structural_key() != before {
                    self.rev += 1;
                } else {
                    self.live_rev += 1;
                }
            }
        } else {
            for i in 0..self.items.len() {
                let item = &self.items[i];
                let running = item.is_running();
                let version = item.version();
                // Idle rows (the vast majority of a long history) are skipped entirely.
                if !running && !self.was_running[i] && version == self.versions[i] {
                    continue;
                }
                let before = self.rows[i].structural_key();
                self.rows[i].update(item, &active);
                if self.rows[i].structural_key() != before {
                    self.rev += 1;
                } else {
                    self.live_rev += 1;
                }
                self.versions[i] = version;
                self.was_running[i] = running;
            }
        }

        self.changes_seen = Some(changes);
        if full {
            self.running_idx = self.was_running.iter().enumerate().filter(|(_, r)| **r).map(|(i, _)| i).collect();
        }
        self.total_speed = 0.0;
        self.any_running = !self.running_idx.is_empty();
        for &i in &self.running_idx {
            self.total_speed += self.rows[i].speed;
        }

        if self.counts_rev != Some(self.rev) {
            let mut c = Counts { all: self.rows.len(), ..Default::default() };
            for r in &self.rows {
                if r.is_active() {
                    c.active += 1;
                }
                if r.rec.status == Status::Completed {
                    c.done += 1;
                } else {
                    c.unfinished += 1;
                }
                if r.waiting {
                    c.waiting += 1;
                }
                if r.retry_at.is_some() {
                    c.retrying += 1;
                }
                *c.categories.entry(r.category).or_default() += 1;
                if let Some(q) = r.rec.queue_id {
                    *c.queues.entry(q).or_default() += 1;
                }
            }
            self.counts = c;
            self.counts_rev = Some(self.rev);
        }
    }

    /// Appends rows for downloads added since the last refresh. Returns false (so the caller
    /// rebuilds) unless the engine's list is exactly the cached list plus new entries.
    fn try_append(&mut self, engine: &Engine, active: &HashSet<u64>) -> bool {
        if self.generation.is_none() || self.items.is_empty() {
            return false;
        }
        let items = engine.items();
        let old = self.items.len();
        let same_prefix = items.len() > old
            && items[0].id == self.items[0].id
            && items[old - 1].id == self.items[old - 1].id;
        if !same_prefix {
            return false;
        }
        for item in &items[old..] {
            let row = RowData::build(item, active);
            self.index.insert(row.id, self.rows.len());
            self.versions.push(item.version());
            self.was_running.push(row.running);
            self.rows.push(row);
        }
        self.items = items;
        true
    }

    /// Recomputes the filtered, sorted view only when its inputs changed. Live sort keys
    /// (progress, speed) re-sort at most four times a second so rows don't jitter.
    pub fn update_view(&mut self, filter: Filter, search: &str, sort: (SortKey, bool), collapsed: u8, now: f64) {
        use chrono::Datelike;
        let today = chrono::Local::now().date_naive();
        let key = (self.rev, filter, search.trim().to_lowercase(), sort.0, sort.1, collapsed, today.num_days_from_ce());
        let live_sort = matches!(sort.0, SortKey::Progress | SortKey::Speed);
        let live_stale = live_sort && self.view_live_rev != self.live_rev && now - self.view_live_at > 0.25;
        if self.view_key.as_ref() == Some(&key) && !live_stale {
            return;
        }
        let q = &key.2;
        let rows = &self.rows;
        let mut visible: Vec<usize> = (0..rows.len())
            .filter(|&i| {
                let r = &rows[i];
                matches_filter(filter, r) && (q.is_empty() || r.lower_name.contains(q.as_str()) || r.lower_url.contains(q.as_str()))
            })
            .collect();
        let (sort_key, asc) = sort;
        visible.sort_by(|&a, &b| {
            let (a, b) = (&rows[a], &rows[b]);
            let o = match sort_key {
                SortKey::Name => a.lower_name.cmp(&b.lower_name),
                SortKey::Size => a.rec.total_size.cmp(&b.rec.total_size),
                SortKey::Progress => a.progress().partial_cmp(&b.progress()).unwrap_or(Ordering::Equal),
                SortKey::Speed => a.speed.partial_cmp(&b.speed).unwrap_or(Ordering::Equal),
                SortKey::Status => a.status_rank().cmp(&b.status_rank()),
                SortKey::Added => a.rec.added_at.cmp(&b.rec.added_at),
            }
            .then(a.id.cmp(&b.id));
            if asc {
                o
            } else {
                o.reverse()
            }
        });
        // Sorted by date added: headers for Today, Yesterday… and folded groups left out.
        self.groups = (sort_key == SortKey::Added).then(|| {
            let mut g = Groups::default();
            let of: Vec<u8> = visible.iter().map(|&i| date_group(rows[i].rec.added_at, today)).collect();
            for &x in &of {
                g.counts[x as usize] += 1;
            }
            let mut kept = Vec::with_capacity(visible.len());
            for (k, &i) in visible.iter().enumerate() {
                if collapsed & (1 << of[k]) == 0 {
                    kept.push(i);
                    g.of_visible.push(of[k]);
                }
            }
            visible = kept;
            g
        });
        self.visible_ids = visible.iter().map(|&i| rows[i].id).collect();
        self.visible = visible;
        self.view_key = Some(key);
        self.view_live_rev = self.live_rev;
        self.view_live_at = now;
    }
}

fn matches_filter(filter: Filter, r: &RowData) -> bool {
    match filter {
        Filter::All => true,
        Filter::Active => r.is_active(),
        Filter::Completed => r.rec.status == Status::Completed,
        Filter::Unfinished => r.rec.status != Status::Completed,
        Filter::Category(c) => r.category == c,
        Filter::Queue(q) => r.rec.queue_id == Some(q),
    }
}

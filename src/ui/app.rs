use super::anim;
use super::dialogs::{
    AddDialog, AddRequest, AddResult, CloseChoice, CloseDialog, DeleteDialog, QueueDialog, RefreshDialog,
    RefreshOutcome, SettingsDialog,
};
use super::tray::Tray;
use super::theme::{self, Palette};
use super::toasts::{ToastAction, ToastKind, Toasts};
use crate::engine::{AddOptions, Engine, Event};
use crate::i18n::{self, tr, trf, Language};
use crate::model::*;
use crate::util;
use egui::{pos2, vec2, Color32, Context, Frame, Id, Key, LayerId, Margin, Order, Rect, Stroke, StrokeKind, ViewportCommand};
use std::collections::{HashMap, HashSet};

pub(crate) const SIDEBAR_W: f32 = 228.0;
/// Sidebar width in narrow windows: icons only.
pub(crate) const SIDEBAR_NARROW_W: f32 = 64.0;
/// Below this window width the sidebar folds to icons.
const NARROW_WINDOW: f32 = 900.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Filter {
    All,
    Active,
    Completed,
    Unfinished,
    Category(Category),
    Queue(u64),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum SortKey {
    Name,
    Size,
    Progress,
    Speed,
    Status,
    Added,
}

pub(crate) use super::rows::{status_color, RowCache, RowData};

pub(crate) enum Action {
    /// The keyboard shortcuts list (Ctrl+/).
    ShowShortcuts,
    /// Settings, opened on a tab.
    OpenSettingsTab(usize),
    Start(Vec<u64>),
    Pause(Vec<u64>),
    Restart(Vec<u64>),
    /// Remove from the list right away (files kept), with Undo on a toast.
    Remove(Vec<u64>),
    /// The confirmation dialog, for deleting the files too (true pre-ticks that).
    AskDelete(Vec<u64>, bool),
    /// Give a stopped or failed download a new link.
    RefreshLink(u64),
    ConfirmDelete(Vec<u64>, bool),
    OpenFile(u64),
    OpenFolder(u64),
    CopyLink(Vec<u64>),
    MoveToQueue(Vec<u64>, u64),
    Add(AddRequest),
    OpenAdd,
    OpenSettings,
    OpenQueues,
    StartQueue(u64),
    StopQueue(u64),
    ToggleDetails,
    /// Select it and open the details panel on its Log tab.
    ShowLog(u64),
    /// Hash a finished download again against its checksum.
    CheckAgain(u64),
    /// Copy its expected checksum.
    CopyChecksum(u64),
}

pub struct App {
    pub(crate) engine: Engine,
    pub(crate) settings: Settings,
    pub(crate) queues: Vec<Queue>,
    pub(crate) filter: Filter,
    pub(crate) search: String,
    pub(crate) sort: (SortKey, bool),
    pub(crate) selected: HashSet<u64>,
    pub(crate) anchor: Option<u64>,
    /// Keyboard cursor in the list (arrow keys move it; Shift extends from `anchor`).
    pub(crate) cursor: Option<u64>,
    /// A row the list should scroll into view on the next frame.
    pub(crate) scroll_to: Option<u64>,
    pub(crate) cache: RowCache,
    pub(crate) seen: HashMap<u64, f64>,
    pub(crate) removing: HashMap<u64, (f64, bool)>,
    /// Removed downloads that Undo can still bring back: (batch id, records), newest last.
    undo_batches: Vec<(u64, Vec<(DownloadRecord, bool)>)>,
    next_undo: u64,
    pub(crate) actions: Vec<Action>,
    pub(crate) add_dialog: Option<AddDialog>,
    pub(crate) settings_dialog: Option<SettingsDialog>,
    pub(crate) queue_dialog: Option<QueueDialog>,
    pub(crate) delete_dialog: Option<DeleteDialog>,
    refresh_dialog: Option<RefreshDialog>,
    /// Column layout while a header is being dragged (saved on release).
    pub(crate) col_override: Option<Vec<ColumnPref>>,
    /// A finished row being dragged out of the window (handled after the list is drawn).
    pub(crate) drag_out: Option<u64>,
    /// Windows' icons for finished files.
    pub(crate) file_icons: super::icons::FileIcons,
    /// Where finished zips were unpacked this session (for the notification's button).
    extracted: HashMap<u64, std::path::PathBuf>,
    /// Jump-list tasks and taskbar preview buttons, handed over from the window procedure.
    commands: std::sync::Arc<std::sync::Mutex<Vec<u32>>>,
    /// The language the jump list was last written in.
    jump_lang: Option<Language>,
    /// Downloads were running last frame; when the last one finished (for "all done").
    pub(crate) was_running: bool,
    pub(crate) last_completed_at: f64,
    /// The logo's "all done" moment started then.
    pub(crate) done_at: Option<f64>,
    /// Speed record: since when the total speed has been above the best, the best this
    /// session, and when the "New best" chip last showed (its speed).
    pub(crate) record_since: Option<f64>,
    pub(crate) best_speed: f64,
    pub(crate) record_shown: Option<(f64, f64)>,
    /// Where each visible row was drawn this frame, and the toolbar bin (removals fly there).
    pub(crate) row_rects: HashMap<u64, egui::Rect>,
    pub(crate) bin_rect: Option<egui::Rect>,
    pub(crate) bin_bump_at: f64,
    /// Removed rows flying to the bin: (from, category, start).
    pub(crate) ghosts: Vec<(egui::Rect, crate::model::Category, f64)>,
    /// New downloads flying from the dialog's button into their rows: (id, from, start,
    /// category, name). The row slides in as its card lands.
    pub(crate) launches: Vec<(u64, egui::Rect, f64, crate::model::Category, String)>,
    /// Where a launching row will be drawn (its slot, while it waits for its card).
    pub(crate) launch_targets: HashMap<u64, egui::Rect>,
    /// The add dialog's button, until the next Add action uses it.
    pending_launch: Option<egui::Rect>,
    /// A download just added, to scroll into view once it reaches the list (until the time).
    pub(crate) pending_reveal: Option<(u64, f64)>,
    /// Rows being dragged inside the window (to drop on a queue): the ids, and the row grabbed.
    pub(crate) row_drag: Option<(Vec<u64>, u64)>,
    /// The sidebar queue under a dragged row, if any (set by the sidebar each frame).
    pub(crate) drop_queue: Option<u64>,
    /// The sidebar items' height last frame (the usage card shows only when they fit).
    pub(crate) nav_content_h: f32,
    close_dialog: Option<CloseDialog>,
    tray: Option<Tray>,
    tray_lang: Option<Language>,
    /// Set once the user chose to quit, so the next close request goes through.
    allow_close: bool,
    pub(crate) toasts: Toasts,
    pub(crate) details_open: bool,
    pub(crate) details_id: Option<u64>,
    /// Details panel tab: 0 Info, 1 Connections, 2 Log.
    pub(crate) details_tab: usize,
    pal: Option<Palette>,
    applied_pal: Option<Palette>,
    japanese_fonts: Option<bool>,
    compact_applied: Option<bool>,
    first_frame: bool,
    /// Start in the tray: the window (cloaked meanwhile) moves there once eframe has shown it,
    /// which it does after the first paint (and which would undo an earlier move).
    tray_start_pending: bool,
    /// Windows 11 rounds the window and draws its border (compact mode sets the colour).
    pub(crate) dwm_round: bool,
    pub(crate) dwm_border: Option<Color32>,
    /// Logo easter egg ("Cycle Rush"): (start, end) in egui time.
    pub(crate) rush: Option<(f64, f64)>,
    /// Total speed, sampled twice a second over the last 30 s (brand sparkline), and when the
    /// last sample was taken.
    pub(crate) speed_hist: std::collections::VecDeque<f32>,
    pub(crate) speed_hist_at: f64,
    /// The zoom last applied to egui (keyboard zoom changes it; Settings sets it).
    applied_zoom: f32,
    pub(crate) usage_dialog: Option<super::dialogs::UsageDialog>,
    pub(crate) shortcuts_dialog: Option<super::dialogs::ShortcutsDialog>,
    /// Ctrl+F: focus the search box on the next frame.
    pub(crate) focus_search: bool,
    /// Current sidebar width, and how far it has folded to icons only (0..1).
    pub(crate) nav_w: f32,
    pub(crate) nav_narrow: f32,
    /// Details panel height while its edge is being dragged (saved when released).
    pub(crate) details_drag: Option<f32>,
    /// Free space on the download folder's drive, and when it was last read.
    pub(crate) disk_free: (f64, Option<u64>),
    /// When rows were added (they slide in) and when downloads finished (green sweep, check).
    pub(crate) arrived: HashMap<u64, f64>,
    pub(crate) finished_at: HashMap<u64, f64>,
    /// First frame drawn (the logo intro plays from here).
    pub(crate) intro_at: Option<f64>,
    /// Theme/accent last frame, and the ripple a change sends out (from where, when).
    last_look: Option<(ThemeId, usize)>,
    ripple: Option<(egui::Pos2, f64)>,
    /// Confetti in flight, and finished downloads that should burst when their row is drawn.
    confetti: Vec<Confetto>,
    pub(crate) celebrate_ids: HashSet<u64>,
    /// Perf log only: when the last frame ended, and the gap before it (ms).
    frame_pacing: (Option<std::time::Instant>, f64),
    /// Frames drawn so far (start-up notes in the perf log).
    frames_drawn: u64,
    /// Last text of status bar items, so they can fade out after they're gone.
    pub(crate) sb_texts: HashMap<&'static str, String>,
    scan_unavailable_told: bool,
    /// Links from the command line, waiting for the first frame.
    pending_links: Vec<String>,
    /// A changed window placement waiting to be saved, and when it last changed.
    placement_pending: Option<(WindowPlacement, f64)>,
    /// Perf mode only: which code requested repaints, flushed to the perf log every 5 s.
    repaint_causes: (HashMap<String, usize>, f64),
}

impl App {
    /// `start_in_tray`: launched at sign-in with "Start minimized" on.
    /// `links`: from the command line; they open in the New download dialog once the window is up.
    pub fn new(cc: &eframe::CreationContext<'_>, engine: Engine, start_in_tray: bool, links: Vec<String>) -> Self {
        crate::perf::note("startup: creating the app (window and renderer are up)");
        if let Some(rs) = &cc.wgpu_render_state {
            let i = rs.adapter.get_info();
            crate::perf::note(&format!("startup: GPU {} ({:?}, {:?})", i.name, i.backend, i.device_type));
        }
        engine.attach_ctx(cc.egui_ctx.clone());
        // COM/OLE for the taskbar progress and drag and drop (winit's own drop support is off).
        crate::win32::init_ole();
        setup_style(&cc.egui_ctx);
        let settings = engine.settings();
        let details_tab = settings.details_tab.min(2);
        let settings_best = settings.best_speed;
        // The window handle lets the app check "minimized" and hide/show itself for the tray.
        {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            if let Ok(handle) = cc.window_handle() {
                if let RawWindowHandle::Win32(w) = handle.as_raw() {
                    crate::win32::set_main_window(w.hwnd.get());
                }
            }
        }
        crate::perf::note(&format!("window handle captured: {}", crate::win32::available()));
        if let Some(h) = crate::win32::main_window() {
            let ctx = cc.egui_ctx.clone();
            let ok = crate::dropzone::register(h, move || ctx.request_repaint());
            crate::perf::note(&format!("drop target registered: {ok}"));
        }
        i18n::set_language(settings.language);
        let tray = Tray::create(engine.clone());
        if let Some(t) = &tray {
            t.set_recent(&engine.recent_completed(3));
        }
        let zoom = settings.ui_zoom;
        cc.egui_ctx.set_zoom_factor(zoom);
        engine.start_update_checks();
        // A link sent from the browser while the window is in the tray brings it back.
        engine.set_attention_handler(crate::win32::show);
        // Clipboard watcher (opt-in): offers to download links to files copied in other apps.
        {
            let engine = engine.clone();
            crate::win32::on_clipboard_change(move || crate::dropzone::clipboard_changed(engine.settings().clipboard_watch));
            let ctx = cc.egui_ctx.clone();
            crate::notify::set_offer_wake(move || ctx.request_repaint());
        }
        // Tray tooltip with the download status, kept current even while in the tray.
        crate::win32::on_tray_status(super::tray::apply_status);
        engine.set_status_handler(super::tray::set_status);
        // Windows shutdown/sign-out and installers (Restart Manager) close the app without a
        // close request: save and exit the same way the tray's Quit does.
        {
            let engine = engine.clone();
            crate::win32::on_session_end(move || super::tray::quit_now(&engine));
        }
        // Jump-list tasks (also one this copy was started with) and the taskbar preview buttons.
        let commands = std::sync::Arc::new(std::sync::Mutex::new(crate::cli_command().into_iter().collect::<Vec<u32>>()));
        {
            let (commands, engine, ctx) = (commands.clone(), engine.clone(), cc.egui_ctx.clone());
            crate::win32::on_command(move |c| {
                use crate::win32::command;
                match c {
                    command::PAUSE_ALL => engine.pause_all(),
                    command::RESUME_ALL => engine.resume_all(),
                    _ => commands.lock().unwrap().push(c),
                }
                ctx.request_repaint();
            });
        }
        let dwm_round = crate::win32::round_corners();
        let mut tray_start_pending = false;
        if start_in_tray {
            if tray.is_some() && crate::win32::available() {
                crate::win32::prepare_tray_start();
                tray_start_pending = true;
            } else {
                cc.egui_ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
            }
        }
        Self {
            // The window was created with matching decorations (see main.rs).
            compact_applied: Some(settings.compact_titlebar),
            settings,
            queues: engine.queues(),
            engine,
            filter: Filter::All,
            search: String::new(),
            sort: (SortKey::Added, false),
            selected: HashSet::new(),
            anchor: None,
            cursor: None,
            scroll_to: None,
            cache: RowCache::default(),
            seen: HashMap::new(),
            removing: HashMap::new(),
            undo_batches: Vec::new(),
            next_undo: 0,
            actions: Vec::new(),
            add_dialog: None,
            settings_dialog: None,
            queue_dialog: None,
            delete_dialog: None,
            refresh_dialog: None,
            col_override: None,
            drag_out: None,
            file_icons: super::icons::FileIcons::new(&cc.egui_ctx),
            extracted: HashMap::new(),
            commands,
            jump_lang: None,
            was_running: false,
            last_completed_at: f64::NEG_INFINITY,
            done_at: None,
            record_since: None,
            best_speed: settings_best,
            record_shown: None,
            row_rects: HashMap::new(),
            bin_rect: None,
            bin_bump_at: f64::NEG_INFINITY,
            ghosts: Vec::new(),
            launches: Vec::new(),
            launch_targets: HashMap::new(),
            pending_launch: None,
            pending_reveal: None,
            row_drag: None,
            drop_queue: None,
            nav_content_h: f32::INFINITY,
            close_dialog: None,
            tray,
            tray_lang: Some(i18n::current()),
            allow_close: false,
            toasts: Toasts::default(),
            details_open: true,
            details_id: None,
            details_tab,
            pal: None,
            applied_pal: None,
            japanese_fonts: None,
            first_frame: true,
            tray_start_pending,
            dwm_round,
            dwm_border: None,
            rush: None,
            placement_pending: None,
            speed_hist: std::collections::VecDeque::new(),
            speed_hist_at: 0.0,
            applied_zoom: zoom,
            usage_dialog: None,
            shortcuts_dialog: None,
            focus_search: false,
            nav_w: SIDEBAR_W,
            nav_narrow: 0.0,
            details_drag: None,
            disk_free: (f64::NEG_INFINITY, None),
            arrived: HashMap::new(),
            finished_at: HashMap::new(),
            intro_at: None,
            last_look: None,
            ripple: None,
            confetti: Vec::new(),
            celebrate_ids: HashSet::new(),
            frame_pacing: (None, f64::INFINITY),
            frames_drawn: 0,
            sb_texts: HashMap::new(),
            scan_unavailable_told: false,
            pending_links: links,
            repaint_causes: (HashMap::new(), 0.0),
        }
    }

    /// Current palette, easing towards the selected theme so any theme switch cross-fades.
    fn palette(&mut self, ctx: &Context) -> Palette {
        let system_dark = ctx.system_theme().is_none_or(|t| t == egui::Theme::Dark);
        let accent = theme::accent_color(self.settings.accent, theme::is_dark(self.settings.theme, system_dark));
        let mut target = Palette::for_theme(self.settings.theme, accent, system_dark);
        target.on_accent = theme::on_accent_for(self.settings.accent, accent);
        let cur = match self.pal {
            Some(prev) if anim::enabled() && prev != target => {
                let dt = ctx.input(|i| i.unstable_dt).clamp(0.0, 0.05);
                let k = 1.0 - (-6.0 * anim::speed() * dt).exp();
                let next = Palette::lerp(&prev, &target, k);
                // Rounding to 8-bit can stall the last few steps; finish the transition then.
                if next.distance(&target) <= 2 || next.distance(&prev) == 0 {
                    target
                } else {
                    anim::request_frame(ctx);
                    next
                }
            }
            _ => target,
        };
        self.pal = Some(cur);
        if self.applied_pal != Some(cur) {
            theme::apply(ctx, &cur);
            self.applied_pal = Some(cur);
        }
        cur
    }

    fn sync_language(&mut self, ctx: &Context) {
        i18n::set_language(self.settings.language);
        let japanese = i18n::current() == Language::Ja;
        if self.japanese_fonts != Some(japanese) {
            i18n::install_fonts(ctx, i18n::current());
            self.japanese_fonts = Some(japanese);
        }
        if self.tray_lang != Some(i18n::current()) {
            if let Some(t) = &self.tray {
                t.relabel();
            }
            self.tray_lang = Some(i18n::current());
        }
        // The taskbar's right-click menu, in the interface language. Not for a test copy: the
        // list belongs to the installed app's ID.
        if self.jump_lang != Some(i18n::current()) && !crate::engine::isolated() {
            let tasks = [
                (tr("jump.new").to_string(), "--new"),
                (tr("jump.paste").to_string(), "--paste"),
                (tr("jump.folder").to_string(), "--open-folder"),
            ];
            std::thread::spawn(move || {
                crate::win32::init_ole();
                crate::win32::set_jump_list(&tasks);
            });
            self.jump_lang = Some(i18n::current());
        }
    }

    fn sync_window_chrome(&mut self, ctx: &Context) {
        let compact = self.settings.compact_titlebar;
        if self.compact_applied != Some(compact) {
            ctx.send_viewport_cmd(ViewportCommand::Decorations(!compact));
            self.compact_applied = Some(compact);
        }
    }

    /// Records when each download first appeared (for its entrance animation). Only runs on
    /// frames where the list membership changed.
    fn track_seen(&mut self, cache: &RowCache, now: f64) {
        let rows = &cache.rows;
        let first = self.first_frame;
        if first {
            // On launch, the newest rows cascade in one after another.
            let mut order: Vec<&RowData> = rows.iter().collect();
            order.sort_by_key(|r| std::cmp::Reverse(r.rec.added_at));
            for (i, r) in order.iter().enumerate() {
                self.seen.insert(r.id, now + (i as f64 * 0.035).min(0.6) + 0.1);
            }
        } else {
            for r in rows {
                self.seen.entry(r.id).or_insert(now);
            }
        }
        self.first_frame = false;
        let live: HashSet<u64> = rows.iter().map(|r| r.id).collect();
        self.seen.retain(|id, _| live.contains(id));
        self.selected.retain(|id| live.contains(id));
    }

    pub(crate) fn removal_t(&self, id: u64, now: f64) -> f32 {
        self.removing
            .get(&id)
            .map(|(start, _)| anim::ease_in_out(anim::progress(now, *start, 0.32)))
            .unwrap_or(0.0)
    }

    fn finish_removals(&mut self, now: f64) {
        let done: Vec<(u64, bool)> = self
            .removing
            .iter()
            .filter(|(_, (start, _))| anim::progress(now, *start, 0.32) >= 1.0)
            .map(|(id, (_, del))| (*id, *del))
            .collect();
        // One engine call per batch: removing a large selection one id at a time is quadratic.
        for delete_files in [false, true] {
            let ids: Vec<u64> = done.iter().filter(|(_, d)| *d == delete_files).map(|(id, _)| *id).collect();
            if ids.is_empty() {
                continue;
            }
            for id in &ids {
                self.removing.remove(id);
            }
            if delete_files {
                self.engine.remove(&ids, true);
                continue;
            }
            // Files are kept, so the removal can be undone from the toast.
            let records = self.engine.remove_for_undo(&ids);
            let text = match records.as_slice() {
                [(rec, _)] => trf("toast.removed_one", &[("name", &rec.file_name)]),
                _ => trf("toast.removed_n", &[("n", &records.len())]),
            };
            self.next_undo += 1;
            let batch = self.next_undo;
            self.undo_batches.push((batch, records));
            // Only recent removals can be undone (each toast lives a few seconds).
            if self.undo_batches.len() > 8 {
                self.undo_batches.remove(0);
            }
            self.toasts.push_with(text, ToastKind::Info, now, vec![(tr("toast.undo").into(), ToastAction::Undo(batch))]);
        }
    }

    pub(crate) fn open_add(&mut self, text: String, name: Option<String>, headers: Headers) {
        if let Some(d) = self.add_dialog.as_mut().filter(|d| d.open) {
            d.append(&text);
            return;
        }
        let queue = match self.filter {
            Filter::Queue(q) => q,
            _ => MAIN_QUEUE,
        };
        self.add_dialog = Some(AddDialog::new(text, name, headers, &self.settings, queue));
    }

    /// The queue the toolbar's queue button controls: the one in view, else the main queue.
    pub(crate) fn target_queue(&self) -> Option<&Queue> {
        let id = match self.filter {
            Filter::Queue(q) => q,
            _ => MAIN_QUEUE,
        };
        self.queues.iter().find(|q| q.id == id)
    }

    fn process_events(&mut self, ctx: &Context, now: f64) {
        // Windows notifications only when ByteRush isn't in front (unfocused, minimized or in
        // the tray); otherwise the in-app toasts are enough.
        let in_front = ctx.input(|i| i.viewport().focused.unwrap_or(true))
            && !crate::win32::is_minimized()
            && !crate::win32::in_tray();
        let desktop = self.settings.desktop_notify && !in_front;
        for e in self.engine.drain_events() {
            match e {
                Event::Completed { id, name, path } => {
                    self.last_completed_at = now;
                    self.finished_at.insert(id, now);
                    if self.settings.celebrate && self.engine.total_size(id).unwrap_or(0) > (1 << 30) {
                        self.celebrate_ids.insert(id);
                    }
                    if let Some(t) = &self.tray {
                        t.set_recent(&self.engine.recent_completed(3));
                    }
                    if self.settings.notify {
                        let actions = vec![
                            (tr("toast.open").into(), ToastAction::OpenFile(id)),
                            (tr("menu.folder").into(), ToastAction::OpenFolder(id)),
                        ];
                        let many = vec![(tr("toast.show").to_string(), ToastAction::ShowCompleted)];
                        self.toasts.push_grouped(
                            "finished",
                            trf("toast.finished", &[("name", &name)]),
                            ToastKind::Success,
                            now,
                            actions,
                            |n| trf("toast.finished_n", &[("n", &n)]),
                            many,
                        );
                    }
                    if desktop {
                        let buttons = crate::notify::FileButtons { path, open: tr("toast.open").into(), folder: tr("menu.folder").into() };
                        crate::notify::show_with(tr("notif.done").into(), name, Some(buttons));
                    }
                }
                Event::Scanned { name, result } => {
                    use crate::engine::ScanResult;
                    match result {
                        ScanResult::Clean => self.toasts.push(trf("toast.scan_clean", &[("name", &name)]), ToastKind::Success, now),
                        ScanResult::Threat => {
                            let msg = trf("toast.scan_threat", &[("name", &name)]);
                            self.toasts.push(msg.clone(), ToastKind::Error, now);
                            crate::notify::show(tr("notif.scan_threat").into(), msg);
                        }
                        ScanResult::Unavailable => {
                            // Said once per session, not for every download.
                            if !self.scan_unavailable_told {
                                self.scan_unavailable_told = true;
                                self.toasts.push(tr("toast.scan_unavailable"), ToastKind::Info, now);
                            }
                        }
                    }
                }
                Event::DiskFull { free } => {
                    let msg = trf("toast.disk_full", &[("free", &util::format_size(free))]);
                    self.toasts.push(msg.clone(), ToastKind::Error, now);
                    if desktop {
                        crate::notify::show(tr("notif.disk_full").into(), msg);
                    }
                }
                Event::NetworkResumed { names } => {
                    let msg = if names.len() == 1 {
                        trf("toast.net_back_one", &[("name", &names[0])])
                    } else {
                        trf("toast.net_back_n", &[("n", &names.len())])
                    };
                    self.toasts.push(msg, ToastKind::Success, now);
                }
                Event::Restriction(r) => {
                    use crate::model::PowerAction;
                    let key = match (r.action, r.metered) {
                        (PowerAction::Continue, _) => "toast.policy_off",
                        (PowerAction::SlowDown, true) => "toast.policy_slow_metered",
                        (PowerAction::SlowDown, false) => "toast.policy_slow_battery",
                        (PowerAction::Pause, true) => "toast.policy_pause_metered",
                        (PowerAction::Pause, false) => "toast.policy_pause_battery",
                    };
                    self.toasts.push(tr(key), ToastKind::Info, now);
                }
                Event::ChecksumChecked { id, name, ok, algo, source } => {
                    let what = super::dialogs::checksum_what(algo, source.as_ref());
                    if ok {
                        self.toasts.push(trf("toast.checksum_ok", &[("name", &name)]), ToastKind::Success, now);
                        self.toasts.set_detail(what);
                    } else {
                        let actions = vec![
                            (tr("menu.again").to_string(), ToastAction::Restart(id)),
                            (tr("menu.delete").to_string(), ToastAction::AskDelete(id)),
                        ];
                        self.toasts.push_with(trf("toast.checksum_bad", &[("name", &name)]), ToastKind::Error, now, actions);
                        self.toasts.set_detail(trf("toast.checksum_bad_sub", &[("what", &what)]));
                        if desktop {
                            crate::notify::show(tr("notif.checksum_bad").into(), name);
                        }
                    }
                }
                Event::UpdateAvailable { version } => {
                    let label = if self.engine.can_self_update() { tr("upd.now") } else { tr("upd.get_short") };
                    let actions = vec![(label.into(), ToastAction::OpenUpdate)];
                    self.toasts.push_with(trf("upd.toast", &[("v", &version)]), ToastKind::Info, now, actions);
                }
                Event::Failed { id, name, error, retry_minutes } => {
                    // In plain words; the server's own message stays in the Log.
                    let error = super::widgets::friendly_error(&error);
                    if self.settings.notify {
                        let msg = trf("toast.failed", &[("name", &name), ("error", &error)]);
                        let actions = vec![(tr("menu.log").to_string(), ToastAction::ShowLog(id))];
                        self.toasts.push_with(msg, ToastKind::Error, now, actions);
                        if let Some(m) = retry_minutes {
                            self.toasts.set_detail(trf("toast.retry_in", &[("n", &m)]));
                        }
                    }
                    if desktop {
                        crate::notify::show(tr("notif.failed").into(), format!("{name}
{error}"));
                    }
                }
                Event::Extracted { id, name, folder, files } => {
                    if self.settings.notify {
                        let actions = vec![(tr("menu.folder").to_string(), ToastAction::OpenExtracted(id))];
                        self.toasts.push_with(trf("toast.extracted", &[("name", &name), ("n", &files)]), ToastKind::Success, now, actions);
                    }
                    self.extracted.insert(id, folder);
                }
                Event::ExtractFailed { name, error } => {
                    self.toasts.push(trf("toast.extract_failed", &[("name", &name), ("error", &error)]), ToastKind::Error, now);
                }
                Event::QueueFinished(name) => {
                    if self.settings.celebrate {
                        let c = ctx.screen_rect().center_top() + egui::vec2(0.0, 90.0);
                        self.burst(c, now);
                    }
                    if desktop {
                        crate::notify::show(tr("notif.queue").into(), name.clone());
                    }
                    self.toasts.push(trf("toast.queue_finished", &[("name", &name)]), ToastKind::Info, now)
                }
                Event::SchedulerStarted(name) => {
                    self.toasts.push(trf("toast.sched_started", &[("name", &name)]), ToastKind::Info, now)
                }
                Event::SchedulerStopped(name) => {
                    self.toasts.push(trf("toast.sched_stopped", &[("name", &name)]), ToastKind::Info, now)
                }
                Event::AddRequest { urls, name, headers, checksum, checksums } => {
                    ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(ViewportCommand::Focus);
                    let fresh = !self.add_dialog.as_ref().is_some_and(|d| d.open);
                    self.open_add(urls.join("\n"), name, headers);
                    // The page's checksums belong to these links, so only a new dialog takes them.
                    if let (true, Some(d)) = (fresh, self.add_dialog.as_mut()) {
                        if let Some(hash) = checksum {
                            d.set_found_checksum(hash, crate::model::ChecksumSource::Page);
                        }
                        if !checksums.is_empty() {
                            d.set_page_checksums(checksums);
                        }
                    }
                }
            }
        }
    }

    /// Intercepts the window close (title-bar X, compact close button, Alt+F4).
    fn handle_close(&mut self, ctx: &Context) {
        if self.allow_close || !ctx.input(|i| i.viewport().close_requested()) {
            return;
        }
        match self.settings.close_action {
            CloseAction::Quit => {}
            CloseAction::Tray => {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                self.hide_to_tray(ctx);
            }
            CloseAction::Ask => {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                if !self.close_dialog.as_ref().is_some_and(|d| d.open) {
                    self.close_dialog = Some(CloseDialog::new());
                }
            }
        }
    }

    /// Hides the window to the tray, or just minimizes it if no tray icon could be created.
    fn hide_to_tray(&self, ctx: &Context) {
        if self.tray.is_some() && crate::win32::available() {
            crate::win32::to_tray();
        } else {
            ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
        }
    }

    fn any_dialog_open(&self) -> bool {
        self.add_dialog.as_ref().is_some_and(|d| d.open)
            || self.settings_dialog.as_ref().is_some_and(|d| d.open)
            || self.queue_dialog.as_ref().is_some_and(|d| d.open)
            || self.delete_dialog.as_ref().is_some_and(|d| d.open)
            || self.refresh_dialog.as_ref().is_some_and(|d| d.open)
            || self.close_dialog.as_ref().is_some_and(|d| d.open)
            || self.usage_dialog.as_ref().is_some_and(|d| d.open)
            || self.shortcuts_dialog.as_ref().is_some_and(|d| d.open)
    }

    fn shortcuts(&mut self, ctx: &Context, cache: &RowCache) {
        if self.any_dialog_open() {
            return;
        }
        let typing = ctx.wants_keyboard_input();
        // F1, Ctrl+/ or "?" (when not typing): the shortcuts list. Ctrl+, settings. Ctrl+F search.
        let (details, queues) = ctx.input(|i| (i.modifiers.command && i.key_pressed(Key::D), i.modifiers.command && i.key_pressed(Key::Q)));
        if details {
            self.actions.push(Action::ToggleDetails);
        }
        if queues {
            self.actions.push(Action::OpenQueues);
        }
        let (help, settings, find, copy) = ctx.input(|i| {
            let question = i.events.iter().any(|e| matches!(e, egui::Event::Text(t) if t == "?"));
            (
                // Ctrl+/ by the key's position too: with Ctrl held, Windows turns "/" into a
                // control character, so the logical key isn't always Slash.
                i.events.iter().any(|e| {
                    matches!(e, egui::Event::Key { key, physical_key, pressed: true, modifiers, .. }
                        if modifiers.command && (*key == Key::Slash || *physical_key == Some(Key::Slash)))
                }) || i.key_pressed(Key::F1) || (question && !typing),
                i.modifiers.command && i.key_pressed(Key::Comma),
                i.modifiers.command && i.key_pressed(Key::F),
                i.events.iter().any(|e| matches!(e, egui::Event::Copy)) || (i.modifiers.command && i.key_pressed(Key::C)),
            )
        });
        if help {
            self.actions.push(Action::ShowShortcuts);
        }
        if settings {
            self.actions.push(Action::OpenSettings);
        }
        if find {
            self.focus_search = true;
        }
        if copy && !typing && !self.selected.is_empty() {
            self.actions.push(Action::CopyLink(self.selected.iter().copied().collect()));
        }
        let (paste, cmd_n, del, cmd_a, esc, space) = ctx.input(|i| {
            let paste = i.events.iter().find_map(|e| match e {
                egui::Event::Paste(s) => Some(s.clone()),
                _ => None,
            });
            (
                paste,
                i.modifiers.command && i.key_pressed(Key::N),
                i.key_pressed(Key::Delete),
                i.modifiers.command && i.key_pressed(Key::A),
                i.key_pressed(Key::Escape),
                i.key_pressed(Key::Space),
            )
        });
        if cmd_n {
            self.actions.push(Action::OpenAdd);
        }
        if typing {
            return;
        }
        if let Some(text) = paste {
            if text.contains("http://") || text.contains("https://") || text.contains("ftp://") {
                self.open_add(text, None, Headers::new());
            }
        }
        // A control focused with Tab (button, toggle, tab) gets the keys; the list only takes
        // them when nothing has keyboard focus.
        if ctx.memory(|m| m.focused().is_some()) {
            return;
        }
        self.list_keys(ctx, cache);
        let ids: Vec<u64> = self.selected.iter().copied().collect();
        if del && !ids.is_empty() {
            let shift = ctx.input(|i| i.modifiers.shift);
            self.actions.push(if shift { Action::AskDelete(ids.clone(), true) } else { Action::Remove(ids.clone()) });
        }
        if cmd_a {
            self.selected = cache.visible_ids.iter().copied().collect();
        }
        if esc {
            self.selected.clear();
        }
        if space && !ids.is_empty() {
            let running = ids.iter().any(|id| cache.row(*id).is_some_and(|r| r.running));
            self.actions
                .push(if running { Action::Pause(ids) } else { Action::Start(ids) });
        }
    }

    /// Remembers the window's position, size and maximized state (saved once it has stopped
    /// changing for a moment, so dragging the window doesn't cause a burst of saves).
    fn track_placement(&mut self, ctx: &Context, now: f64) {
        if crate::win32::is_minimized() || crate::win32::in_tray() || self.tray_start_pending {
            return;
        }
        let (outer, inner, maximized) = ctx.input(|i| {
            let v = i.viewport();
            (v.outer_rect, v.inner_rect, v.maximized.unwrap_or(false))
        });
        let mut p = self.settings.window.unwrap_or(WindowPlacement { x: 0.0, y: 0.0, w: 0.0, h: 0.0, maximized: false });
        // While maximized, keep the last normal rectangle so un-maximizing goes back there.
        if !maximized {
            let (Some(o), Some(i)) = (outer, inner) else { return };
            // Saved unzoomed: the window is created before the zoom applies.
            let z = ctx.zoom_factor();
            p = WindowPlacement {
                x: (o.min.x * z).round(),
                y: (o.min.y * z).round(),
                w: (i.width() * z).round(),
                h: (i.height() * z).round(),
                maximized: false,
            };
        }
        p.maximized = maximized;
        if p.w < 1.0 {
            return;
        }
        match self.placement_pending {
            Some((q, _)) if q != p => self.placement_pending = Some((p, now)),
            None if Some(p) != self.settings.window => self.placement_pending = Some((p, now)),
            Some((q, t)) if now - t > 0.8 => {
                let mut s = self.settings.clone();
                s.window = Some(q);
                self.engine.update_settings(s);
                self.placement_pending = None;
            }
            _ => {}
        }
        if self.placement_pending.is_some() {
            anim::request_after(ctx, 0.3);
        }
    }

    /// "Drop to download" overlay while links are dragged over the window.
    fn drop_overlay(&mut self, ctx: &Context, pal: &theme::Palette, now: f64) {
        let t = anim::bool_anim(ctx, Id::new("drop_overlay"), crate::dropzone::hovering(), 14.0);
        if t <= 0.01 {
            return;
        }
        let painter = ctx.layer_painter(LayerId::new(Order::Foreground, Id::new("drop_overlay")));
        let screen = ctx.screen_rect();
        painter.rect_filled(screen, 0.0, anim::fade(pal.bg, 0.82 * t));
        // A dashed border that marches around the window.
        dashed_border(&painter, screen.shrink(12.0), if anim::enabled() { now } else { 0.0 }, Stroke::new(2.0f32, anim::fade(pal.accent, t)));
        let c = screen.center();
        let card = Rect::from_center_size(c, vec2(380.0, 176.0) * anim::mix(0.94, 1.0, t));
        painter.rect_filled(card.translate(vec2(0.0, 6.0)), 18.0, anim::fade(pal.shadow, 0.5 * t));
        painter.rect_filled(card, 16.0, anim::fade(pal.surface, t));
        painter.rect_stroke(card, 16.0, Stroke::new(1.0f32, anim::fade(pal.border, t)), StrokeKind::Inside);
        let bounce = if anim::enabled() { -6.0 * ((now * 3.2).sin().abs() as f32) } else { 0.0 };
        let logo = Rect::from_center_size(pos2(c.x, card.top() + 54.0 + bounce), vec2(52.0, 52.0));
        // The logo streams as if downloading while something hovers over the window.
        super::widgets::paint_logo(&painter, logo, now, t);
        let n = crate::dropzone::hover_count();
        let title = if n > 1 { trf("drop.title_n", &[("n", &n)]) } else { tr("drop.title").to_string() };
        super::widgets::paint_text(&painter, pos2(c.x, card.top() + 108.0), egui::Align2::CENTER_CENTER, &title, 20.0, anim::fade(pal.text, t), card.width() - 32.0);
        super::widgets::paint_text(&painter, pos2(c.x, card.top() + 136.0), egui::Align2::CENTER_CENTER, tr("drop.sub"), 12.5, anim::fade(pal.text_dim, t), card.width() - 32.0);
        anim::request_frame(ctx);
    }

    /// Keyboard navigation in the download list: arrows, Home/End, Page Up/Down (Shift extends
    /// the selection), Enter opens a finished file or pauses/resumes, like a double-click.
    fn list_keys(&mut self, ctx: &Context, cache: &RowCache) {
        let (up, down, home, end, page_up, page_down, enter, shift) = ctx.input(|i| {
            (
                i.key_pressed(Key::ArrowUp),
                i.key_pressed(Key::ArrowDown),
                i.key_pressed(Key::Home),
                i.key_pressed(Key::End),
                i.key_pressed(Key::PageUp),
                i.key_pressed(Key::PageDown),
                i.key_pressed(Key::Enter),
                i.modifiers.shift,
            )
        });
        let visible = &cache.visible_ids;
        let n = visible.len();
        if n > 0 && (up || down || home || end || page_up || page_down) {
            const PAGE: usize = 10;
            let next = match self.cursor.and_then(|c| visible.iter().position(|v| *v == c)) {
                // The first key press lands on the first row (or the last, going up).
                None => if up || end || page_up { n - 1 } else { 0 },
                Some(k) if up => k.saturating_sub(1),
                Some(k) if down => (k + 1).min(n - 1),
                Some(_) if home => 0,
                Some(_) if end => n - 1,
                Some(k) if page_up => k.saturating_sub(PAGE),
                Some(k) => (k + PAGE).min(n - 1),
            };
            let id = visible[next];
            if shift {
                let anchor = self.anchor.filter(|a| visible.contains(a)).unwrap_or(id);
                let a = visible.iter().position(|v| *v == anchor).unwrap_or(next);
                let (lo, hi) = (a.min(next), a.max(next));
                self.selected = visible[lo..=hi].iter().copied().collect();
                self.anchor = Some(anchor);
            } else {
                self.selected = [id].into_iter().collect();
                self.anchor = Some(id);
            }
            self.cursor = Some(id);
            self.scroll_to = Some(id);
        }
        if enter {
            if let Some(row) = self.cursor.and_then(|c| cache.row(c)) {
                self.actions.push(if row.rec.status == Status::Completed {
                    Action::OpenFile(row.id)
                } else if row.running {
                    Action::Pause(vec![row.id])
                } else {
                    Action::Start(vec![row.id])
                });
            }
        }
    }

    fn apply_actions(&mut self, ctx: &Context, cache: &RowCache, now: f64) {
        // egui runs a frame twice when a pass asks to be discarded (e.g. something new laid out
        // for the first time), with the same input: the clicks come again in the next pass.
        // Acting on both would toggle things twice (the details panel wouldn't reopen).
        if ctx.will_discard() {
            self.actions.clear();
            return;
        }
        let find = |id: u64| cache.row(id);
        for action in std::mem::take(&mut self.actions) {
            match action {
                Action::Start(ids) => {
                    for id in ids {
                        if find(id).is_some_and(|r| r.rec.status != Status::Completed) {
                            self.engine.start(id);
                        }
                    }
                }
                Action::Pause(ids) => ids.into_iter().for_each(|id| self.engine.pause(id)),
                Action::Restart(ids) => ids.into_iter().for_each(|id| self.engine.restart(id)),
                Action::Remove(ids) => {
                    // The first few visible rows fly into the toolbar's bin.
                    if anim::enabled() && self.bin_rect.is_some() {
                        for (k, id) in ids.iter().filter(|id| self.row_rects.contains_key(id)).take(6).enumerate() {
                            if let (Some(r), Some(row)) = (self.row_rects.get(id), find(*id)) {
                                self.ghosts.push((*r, row.category, now + k as f64 * 0.05));
                            }
                        }
                    }
                    for id in ids {
                        self.removing.entry(id).or_insert((now, false));
                        self.selected.remove(&id);
                    }
                }
                Action::RefreshLink(id) => {
                    if let Some(r) = find(id) {
                        self.refresh_dialog = Some(RefreshDialog::new(id, r.rec.file_name.clone(), r.rec.url.clone()));
                    }
                }
                Action::AskDelete(ids, delete_files) => {
                    if !ids.is_empty() {
                        let mut d = DeleteDialog::new(ids);
                        d.delete_files = delete_files;
                        self.delete_dialog = Some(d);
                    }
                }
                Action::ConfirmDelete(ids, delete_files) => {
                    for id in ids {
                        self.removing.entry(id).or_insert((now, delete_files));
                        self.selected.remove(&id);
                    }
                }
                Action::OpenFile(id) => {
                    if let Some(r) = find(id) {
                        if open::that(r.rec.path()).is_err() {
                            self.toasts.push(tr("toast.open_failed"), ToastKind::Error, now);
                        }
                    }
                }
                Action::OpenFolder(id) => {
                    if let Some(r) = find(id) {
                        util::reveal_in_folder(&r.rec.path());
                    }
                }
                Action::CopyLink(ids) => {
                    let links: Vec<String> = ids
                        .iter()
                        .filter_map(|id| find(*id).map(|r| r.rec.url.clone()))
                        .collect();
                    if !links.is_empty() {
                        crate::dropzone::ignore_clipboard(&links.join("\n"));
                        ctx.copy_text(links.join("\n"));
                        let msg = if links.len() == 1 {
                            tr("toast.link_copied").to_string()
                        } else {
                            trf("toast.links_copied", &[("n", &links.len())])
                        };
                        self.toasts.push(msg, ToastKind::Info, now);
                    }
                }
                Action::MoveToQueue(ids, q) => self.engine.set_queue(&ids, Some(q)),
                Action::Add(req) => {
                    if !self.settings.onboarding_done {
                        let mut s = self.settings.clone();
                        s.onboarding_done = true;
                        self.engine.update_settings(s);
                    }
                    let single = req.urls.len() == 1;
                    let count = req.urls.len();
                    let mut last_new = None;
                    for url in req.urls {
                        let page_ck = req.page_checksums.get(&url).cloned();
                        let file_name = if single { req.name.clone() } else { None };
                        // Sorting by type: each link goes into its own type's folder.
                        let save_dir = match &req.sort {
                            Some(s) if !single => {
                                s.folder_for(&file_name.clone().or_else(|| util::filename_from_url(&url)).unwrap_or_default())
                            }
                            _ => req.dir.clone(),
                        };
                        let new_id = self.engine.add(AddOptions {
                            url,
                            file_name,
                            save_dir,
                            connections: req.connections,
                            queue_id: if req.start { None } else { Some(req.queue) },
                            start: req.start,
                            size_hint: if single { req.size } else { None },
                            resumable_hint: single && req.resumable,
                            checksum: if single { req.checksum.clone() } else { page_ck.clone() },
                            checksum_source: if single {
                                req.checksum_source.clone()
                            } else {
                                page_ck.is_some().then_some(crate::model::ChecksumSource::Page)
                            },
                            find_checksum: req.find_checksum,
                            overwrite: req.overwrite,
                            headers: req.headers.clone(),
                        });
                        last_new = Some(new_id);
                        // Fresh from the dialog: the first few fly out of its button, and each row
                        // slides in as its card lands.
                        let k = self.launches.len();
                        match self.pending_launch {
                            Some(from) if anim::enabled() && k < 6 => {
                                let start = now + k as f64 * 0.07;
                                let name = self.engine.items().iter().find(|i| i.id == new_id).map(|i| i.rec.lock().file_name.clone()).unwrap_or_default();
                                let cat = crate::model::Category::from_file_name(&name);
                                self.launches.push((new_id, from, start, cat, name));
                                // Lands when the card does (the flight follows the animation speed).
                                self.arrived.insert(new_id, start + (LAUNCH_FLIGHT / anim::speed().max(0.05)) as f64);
                            }
                            _ => {
                                self.arrived.insert(new_id, now);
                            }
                        }
                    }
                    self.pending_launch = None;
                    // Scroll the newest one into view as soon as the list has it (a frame or two).
                    if let Some(id) = last_new {
                        self.pending_reveal = Some((id, now + 2.0));
                    }
                    if count > 1 {
                        self.toasts.push(trf("toast.added_n", &[("n", &count)]), ToastKind::Info, now);
                    } else if !req.start {
                        self.toasts.push(tr("toast.added_queue"), ToastKind::Info, now);
                    }
                }
                Action::OpenAdd => self.open_add(String::new(), None, Headers::new()),
                Action::ShowShortcuts => {
                    if self.shortcuts_dialog.as_ref().is_some_and(|d| d.open) {
                        if let Some(d) = &mut self.shortcuts_dialog {
                            d.open = false;
                        }
                    } else {
                        self.shortcuts_dialog = Some(super::dialogs::ShortcutsDialog::new());
                    }
                }
                Action::OpenSettings => {
                    self.settings_dialog = Some(SettingsDialog::new(self.settings.clone()))
                }
                Action::OpenSettingsTab(tab) => {
                    self.settings_dialog = Some(SettingsDialog::new(self.settings.clone()).at_tab(tab))
                }
                Action::OpenQueues => {
                    let sel = match self.filter {
                        Filter::Queue(q) => q,
                        _ => MAIN_QUEUE,
                    };
                    self.queue_dialog = Some(QueueDialog::new(sel));
                }
                Action::StartQueue(q) => self.engine.start_queue(q),
                Action::StopQueue(q) => self.engine.stop_queue(q),
                Action::ToggleDetails => self.details_open = !self.details_open,
                Action::ShowLog(id) => {
                    if !cache.visible_ids.contains(&id) {
                        self.filter = Filter::All;
                        self.search.clear();
                    }
                    self.selected.clear();
                    self.selected.insert(id);
                    self.anchor = Some(id);
                    self.cursor = Some(id);
                    self.scroll_to = Some(id);
                    self.details_open = true;
                    self.set_details_tab(2);
                }
                Action::CheckAgain(id) => {
                    let exists = self.engine.file_path(id).is_some_and(|p| p.exists());
                    if !exists {
                        self.toasts.push(tr("toast.file_missing"), ToastKind::Error, now);
                    } else if self.engine.verify_again(id) {
                        self.toasts.push(tr("toast.checking"), ToastKind::Info, now);
                    }
                }
                Action::CopyChecksum(id) => {
                    if let Some(hash) = find(id).and_then(|r| r.rec.checksum.clone()) {
                        crate::dropzone::ignore_clipboard(&hash);
                        ctx.copy_text(hash);
                        self.toasts.push(tr("toast.checksum_copied"), ToastKind::Info, now);
                    }
                }
            }
        }
    }

    fn dialogs(&mut self, ctx: &Context, pal: &Palette, cache: &RowCache) {
        if let Some(d) = &mut self.add_dialog {
            match d.show(ctx, pal, &self.engine, &self.queues) {
                AddResult::None => {}
                AddResult::Cancel => d.open = false,
                AddResult::Show(id) => {
                    d.open = false;
                    self.filter = Filter::All;
                    self.selected.clear();
                    self.selected.insert(id);
                    self.scroll_to = Some(id);
                }
                AddResult::Add(req) => {
                    d.open = false;
                    self.pending_launch = d.launched_from.take();
                    self.actions.push(Action::Add(req));
                }
            }
            if !d.open && !d.visible {
                self.add_dialog = None;
            }
        }
        if let Some(d) = &mut self.settings_dialog {
            if d.show(ctx, pal, &self.engine) {
                d.open = false;
            }
            // Values that change outside the dialog; its copy must not overwrite them.
            d.s.window = self.settings.window;
            d.s.onboarding_done = self.settings.onboarding_done;
            d.s.columns = self.settings.columns.clone();
            if d.s != self.settings {
                self.engine.update_settings(d.s.clone());
            }
            if !d.open && !d.visible {
                self.settings_dialog = None;
            }
        }
        if let Some(d) = &mut self.shortcuts_dialog {
            d.show(ctx, pal);
            if !d.open && !d.visible {
                self.shortcuts_dialog = None;
            }
        }
        if let Some(d) = &mut self.usage_dialog {
            d.show(ctx, pal, &self.engine);
            if !d.open && !d.visible {
                self.usage_dialog = None;
            }
        }
        if let Some(d) = &mut self.queue_dialog {
            if d.show(ctx, pal, &self.engine, &self.queues, &cache.counts.queues) {
                d.open = false;
            }
            if !d.open && !d.visible {
                self.queue_dialog = None;
            }
        }
        let mut close_choice = None;
        if let Some(d) = &mut self.close_dialog {
            if let Some(choice) = d.show(ctx, pal, cache.counts.active) {
                d.open = false;
                close_choice = Some((choice, d.remember));
            }
            if !d.open && !d.visible {
                self.close_dialog = None;
            }
        }
        if let Some((choice, remember)) = close_choice {
            if remember && choice != CloseChoice::Cancel {
                let action = if choice == CloseChoice::Tray { CloseAction::Tray } else { CloseAction::Quit };
                let mut s = self.settings.clone();
                s.close_action = action;
                self.engine.update_settings(s);
                // An open Settings dialog pushes its own copy every frame; keep it in step.
                if let Some(sd) = &mut self.settings_dialog {
                    sd.s.close_action = action;
                }
            }
            match choice {
                CloseChoice::Tray => self.hide_to_tray(ctx),
                CloseChoice::Quit => {
                    self.allow_close = true;
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
                CloseChoice::Cancel => {}
            }
        }
        if let Some(d) = &mut self.refresh_dialog {
            match d.show(ctx, pal, &self.engine) {
                Some(RefreshOutcome::Resumed(name)) => {
                    self.toasts.push(trf("toast.link_refreshed", &[("name", &name)]), ToastKind::Success, ctx.input(|i| i.time));
                }
                Some(RefreshOutcome::Restarted(name)) => {
                    self.toasts.push(trf("toast.link_restarted", &[("name", &name)]), ToastKind::Info, ctx.input(|i| i.time));
                }
                _ => {}
            }
            if !d.open && !d.visible {
                self.refresh_dialog = None;
            }
        }
        if let Some(d) = &mut self.delete_dialog {
            if let Some(confirm) = d.show(ctx, pal) {
                d.open = false;
                if confirm {
                    self.actions.push(Action::ConfirmDelete(d.ids.clone(), d.delete_files));
                }
            }
            if !d.open && !d.visible {
                self.delete_dialog = None;
            }
        }
    }
}

fn setup_style(ctx: &Context) {
    ctx.options_mut(|o| o.theme_preference = egui::ThemePreference::Dark);
    ctx.all_styles_mut(|s| {
        use egui::{FontId, TextStyle};
        s.spacing.item_spacing = vec2(8.0, 8.0);
        // Thin scrollbars that show while the pointer is over the list, like Windows 11's.
        s.spacing.scroll = egui::style::ScrollStyle {
            floating: true,
            bar_width: 8.0,
            floating_width: 3.0,
            floating_allocated_width: 0.0,
            dormant_handle_opacity: 0.0,
            dormant_background_opacity: 0.0,
            active_handle_opacity: 0.5,
            active_background_opacity: 0.0,
            interact_handle_opacity: 0.8,
            interact_background_opacity: 0.1,
            ..egui::style::ScrollStyle::floating()
        };
        s.spacing.button_padding = vec2(12.0, 6.0);
        s.spacing.interact_size.y = 28.0;
        s.spacing.slider_width = 220.0;
        s.text_styles.insert(TextStyle::Body, FontId::proportional(14.0));
        s.text_styles.insert(TextStyle::Button, FontId::proportional(14.0));
        s.text_styles.insert(TextStyle::Small, FontId::proportional(12.0));
        s.text_styles.insert(TextStyle::Heading, FontId::proportional(20.0));
        s.text_styles.insert(TextStyle::Monospace, FontId::monospace(12.5));
        s.animation_time = 0.18;
    });
}

impl eframe::App for App {
    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        let frame_start = std::time::Instant::now();
        if self.frames_drawn < 3 {
            crate::perf::note(&format!("startup: frame {} begins", self.frames_drawn + 1));
        }
        self.frames_drawn += 1;
        let now = ctx.input(|i| i.time);
        if self.tray_start_pending {
            if crate::win32::is_visible() {
                // Minimize through egui so winit knows; the tray style follows once it has.
                crate::perf::note("tray start: shown by eframe, minimizing");
                ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
                crate::win32::finish_tray_start();
                self.tray_start_pending = false;
            } else {
                ctx.request_repaint();
            }
        }
        if let Some(p) = ctx.input(|i| i.pointer.any_click().then(|| i.pointer.interact_pos()).flatten()) {
            ctx.data_mut(|d| d.insert_temp(egui::Id::new("last_click"), (p, now)));
        }
        let (kb, mouse) = ctx.input(|i| {
            let keys = [Key::Tab, Key::ArrowUp, Key::ArrowDown, Key::ArrowLeft, Key::ArrowRight, Key::Home, Key::End, Key::PageUp, Key::PageDown];
            (keys.iter().any(|k| i.key_pressed(*k)), i.pointer.any_pressed())
        });
        if mouse {
            super::widgets::set_keyboard_nav(false);
        } else if kb {
            super::widgets::set_keyboard_nav(true);
        }
        self.settings = self.engine.settings();
        super::tray::sync_after_done();
        if !self.pending_links.is_empty() {
            let text = std::mem::take(&mut self.pending_links).join("\n");
            self.open_add(text, None, Headers::new());
        }
        {
            let look = (self.settings.theme, self.settings.accent);
            if self.last_look.is_some_and(|l| l != look) && anim::enabled() {
                let at = ctx.input(|i| i.pointer.latest_pos()).unwrap_or(ctx.screen_rect().center());
                self.ripple = Some((at, ctx.input(|i| i.time)));
            }
            self.last_look = Some(look);
        }
        {
            let t = ctx.input(|i| i.time);
            self.arrived.retain(|_, at| t - *at < 3.0);
            self.finished_at.retain(|_, at| t - *at < 3.0);
        }
        {
            let narrow = ctx.screen_rect().width() < NARROW_WINDOW;
            self.nav_narrow = anim::ease_in_out(anim::bool_anim(ctx, Id::new("nav_narrow"), narrow, 9.0));
            self.nav_w = egui::lerp(SIDEBAR_W..=SIDEBAR_NARROW_W, self.nav_narrow);
        }
        // Zoom: Settings → Appearance sets it; Ctrl + / Ctrl - / Ctrl 0 (egui) change it and
        // are remembered.
        if (self.settings.ui_zoom - self.applied_zoom).abs() > 0.001 {
            ctx.set_zoom_factor(self.settings.ui_zoom);
            self.applied_zoom = self.settings.ui_zoom;
        } else if (ctx.zoom_factor() - self.applied_zoom).abs() > 0.001 {
            let z = ((ctx.zoom_factor() * 10.0).round() / 10.0).clamp(0.7, 1.6);
            ctx.set_zoom_factor(z);
            self.applied_zoom = z;
            if let Some(d) = &mut self.settings_dialog {
                d.s.ui_zoom = z;
            }
            let mut s = self.settings.clone();
            s.ui_zoom = z;
            self.engine.update_settings(s.clone());
            self.settings = s;
        }
        self.queues = self.engine.queues();
        anim::set_speed(if self.settings.reduce_motion { 0.0 } else { self.settings.anim_speed });
        self.sync_language(ctx);
        self.sync_window_chrome(ctx);
        self.handle_close(ctx);
        self.track_placement(ctx, now);
        let pal = self.palette(ctx);
        let compact = self.settings.compact_titlebar;

        self.process_events(ctx, now);
        // Rows whose removal animation has ended leave the engine before the list is read, so the
        // list and the removal agree within this frame. (Done after reading it, the removed row
        // got its height back for one frame and the rows below jumped: a flicker as the "Removed"
        // notification appeared.)
        self.finish_removals(now);
        // The row cache is moved out for the frame so panels can borrow it alongside `self`.
        let mut cache = std::mem::take(&mut self.cache);
        crate::perf::time("ui.snapshot", || cache.refresh(&self.engine, &self.queues));
        // Taskbar preview buttons: Pause all / Resume all, enabled when they'd do something.
        crate::win32::set_thumb_buttons(
            cache.counts.active > 0,
            cache.counts.unfinished > cache.counts.active,
            (tr("tray.pause_all"), tr("tray.resume_all")),
            i18n::current() as u64,
        );
        let pending: Vec<u32> = std::mem::take(&mut *self.commands.lock().unwrap());
        for c in pending {
            use crate::win32::command;
            match c {
                command::NEW => self.actions.push(Action::OpenAdd),
                command::PASTE => {
                    let text = crate::win32::clipboard_text().unwrap_or_default();
                    if text.contains("http://") || text.contains("https://") || text.contains("ftp://") {
                        self.open_add(text, None, Headers::new());
                    } else {
                        self.actions.push(Action::OpenAdd);
                    }
                }
                command::OPEN_FOLDER => {
                    let dir = self.settings.download_dir.clone();
                    let _ = std::fs::create_dir_all(&dir);
                    let _ = open::that_detached(dir);
                }
                _ => {}
            }
        }
        if cache.rebuilt {
            crate::perf::time("ui.track_seen", || self.track_seen(&cache, now));
        }
        crate::perf::time("ui.view", || cache.update_view(self.filter, &self.search, self.sort, self.settings.collapsed_groups, now));
        self.shortcuts(ctx, &cache);

        egui::TopBottomPanel::top("topbar")
            .exact_height(if compact { 46.0 } else { 52.0 })
            .show_separator_line(false)
            .frame(Frame::default().fill(pal.surface))
            .show(ctx, |ui| crate::perf::time("ui.top_bar", || self.top_bar(ui, &pal, &cache, compact)));

        egui::TopBottomPanel::bottom("status")
            .exact_height(30.0)
            .frame(Frame::default().fill(pal.sidebar).inner_margin(Margin::symmetric(14, 0)))
            .show(ctx, |ui| self.status_bar(ui, &pal, &cache, now));

        egui::SidePanel::left("sidebar")
            .exact_width(self.nav_w)
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::default().fill(pal.sidebar).inner_margin(Margin::symmetric(12, 0)))
            .show(ctx, |ui| crate::perf::time("ui.sidebar", || self.sidebar(ui, &pal, &cache)));

        self.details(ctx, &pal, &cache);

        egui::CentralPanel::default()
            .frame(Frame::default().fill(pal.bg).inner_margin(Margin { left: 8, right: 8, top: 8, bottom: 0 }))
            .show(ctx, |ui| crate::perf::time("ui.list", || self.list(ui, &pal, &cache)));

        self.dialogs(ctx, &pal, &cache);
        if let Some(links) = crate::notify::take_offer() {
            self.open_add(links, None, Headers::new());
        }
        if let Some(links) = crate::dropzone::take_dropped() {
            if links.is_empty() {
                self.toasts.push(tr("toast.drop_none"), ToastKind::Error, now);
            } else {
                self.open_add(links.join("\n"), None, Headers::new());
            }
        }
        self.drop_overlay(ctx, &pal, now);
        self.ripple_overlay(ctx, &pal, now);
        self.confetti_overlay(ctx);
        self.ghost_overlay(ctx, &pal, now);
        self.launch_overlay(ctx, &pal, now);
        self.toasts.show(ctx, &pal, now);
        for action in self.toasts.take_triggered() {
            match action {
                ToastAction::Undo(batch) => {
                    if let Some(pos) = self.undo_batches.iter().position(|(b, _)| *b == batch) {
                        let (_, records) = self.undo_batches.remove(pos);
                        self.engine.restore(records);
                    }
                }
                ToastAction::OpenFile(id) => self.actions.push(Action::OpenFile(id)),
                ToastAction::Restart(id) => self.actions.push(Action::Restart(vec![id])),
                ToastAction::ShowLog(id) => self.actions.push(Action::ShowLog(id)),
                ToastAction::OpenExtracted(id) => {
                    if let Some(folder) = self.extracted.get(&id) {
                        let _ = open::that_detached(folder);
                    }
                }
                ToastAction::AskDelete(id) => self.actions.push(Action::AskDelete(vec![id], true)),
                ToastAction::OpenFolder(id) => self.actions.push(Action::OpenFolder(id)),
                ToastAction::ShowCompleted => {
                    self.filter = Filter::Completed;
                    self.search.clear();
                }
                ToastAction::OpenUpdate => {
                    if self.engine.can_self_update() {
                        self.engine.install_update();
                    } else if let crate::engine::UpdateState::Available { url, .. } = self.engine.update_state() {
                        let _ = open::that(url);
                    }
                }
            }
        }
        if compact {
            self.window_frame(ctx, &pal);
        }
        self.apply_actions(ctx, &cache, now);

        // Frame pacing. Focused: transitions (hover, dialogs, panels) at the display's refresh
        // rate, live download data at 60 fps (it moves for as long as downloads run). In the
        // background everything runs at 20 fps; with nothing moving, a 1 s heartbeat; while
        // minimized or in the tray, nothing at all. A sleeping window still wakes for engine
        // events (they request their own repaint) and redraws as soon as it is restored.
        let focused = ctx.input(|i| i.viewport().focused.unwrap_or(true));
        // egui doesn't report "minimized" on Windows, so ask the OS.
        let sleeping = crate::win32::is_minimized() || crate::win32::in_tray()
            || ctx.input(|i| i.viewport().minimized.unwrap_or(false));
        let animating = cache.any_running || !self.removing.is_empty();
        if sleeping {
            // Running animations (anim::smooth) must not schedule frames either.
            anim::set_frame_interval(f32::INFINITY);
            anim::set_live_interval(f32::INFINITY);
        } else {
            // Unfocused: 30 fps, so progress still looks fluid while you work in another window.
            let live = if focused { 1.0 / 60.0 } else { 1.0 / 30.0 };
            anim::set_frame_interval(if focused { 0.0 } else { live });
            anim::set_live_interval(live);
            anim::request_after(ctx, if animating { live } else { 1.0 });
        }
        self.cache = cache;
        if crate::perf::enabled() {
            for c in ctx.repaint_causes() {
                *self.repaint_causes.0.entry(format!("{}:{}", c.file, c.line)).or_default() += 1;
            }
            if now - self.repaint_causes.1 > 5.0 {
                let mut v: Vec<_> = self.repaint_causes.0.drain().collect();
                v.sort_by(|a, b| b.1.cmp(&a.1));
                let top: Vec<String> = v.iter().take(4).map(|(k, n)| format!("{k} x{n}")).collect();
                crate::perf::note(&format!("repaint causes: {}", top.join(", ")));
                let full: Vec<String> = anim::take_full_rate().iter().take(5).map(|(k, n)| format!("{k} x{n}")).collect();
                if !full.is_empty() {
                    crate::perf::note(&format!("full-rate requests: {}", full.join(", ")));
                }
                self.repaint_causes.1 = now;
            }
        }
        crate::perf::record("ui.update (total)", frame_start.elapsed());
        // Frame pacing (perf log only): the time between frames, which includes the GPU and
        // presenting, not just this code. A "hitch" is a late frame in the middle of a smooth
        // run: the previous gap was a normal frame, this one is over 40 ms.
        if crate::perf::enabled() {
            let t = std::time::Instant::now();
            let prev_gap = self.frame_pacing.1;
            if let Some(last) = self.frame_pacing.0 {
                let gap = t.duration_since(last);
                if gap < std::time::Duration::from_millis(500) {
                    crate::perf::record("ui.frame_gap", gap);
                }
                // Over two display frames but too short to be idling (idle frames are ~1 s apart).
                let _ = prev_gap;
                if gap > std::time::Duration::from_millis(34) && gap < std::time::Duration::from_millis(300) {
                    crate::perf::note(&format!(
                        "hitch: {:.0} ms between frames (this frame's update {:.1} ms)",
                        gap.as_secs_f64() * 1000.0,
                        frame_start.elapsed().as_secs_f64() * 1000.0
                    ));
                }
                self.frame_pacing.1 = gap.as_secs_f64() * 1000.0;
            }
            self.frame_pacing.0 = Some(t);
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.engine.shutdown();
    }
}

/// A dashed rectangle whose dashes march along its edge as `time` advances.
fn dashed_border(p: &egui::Painter, r: Rect, time: f64, stroke: Stroke) {
    let (dash, gap) = (14.0f32, 10.0f32);
    let period = dash + gap;
    let offset = ((time * 40.0) as f32) % period;
    let corners = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
    let mut walked = -offset;
    for w in corners.windows(2) {
        let (a, b) = (w[0], w[1]);
        let len = a.distance(b);
        let dir = (b - a) / len;
        let mut s = -(walked.rem_euclid(period));
        while s < len {
            let (from, to) = (s.max(0.0), (s + dash).min(len));
            if to > from {
                p.line_segment([a + dir * from, a + dir * to], stroke);
            }
            s += period;
        }
        walked += len;
    }
}

/// How long a new download's card takes to fly from the dialog to its row (seconds).
pub(crate) const LAUNCH_FLIGHT: f32 = 0.6;

/// One piece of confetti.
pub(crate) struct Confetto {
    pos: egui::Pos2,
    vel: egui::Vec2,
    rot: f32,
    spin: f32,
    color: egui::Color32,
    born: f64,
}

impl App {
    /// New downloads flying from the dialog's button into their rows: a card with the file's
    /// icon and name arcs over to the row's slot, shrinking to the row's icon, and hands over to
    /// the row's own slide-in as it lands.
    fn launch_overlay(&mut self, ctx: &Context, pal: &Palette, now: f64) {
        if self.launches.is_empty() {
            return;
        }
        let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::new("launches")));
        let screen = ctx.screen_rect();
        let targets = &self.launch_targets;
        self.launches.retain(|(id, from, start, cat, name)| {
            if now < *start {
                return true;
            }
            let t = anim::progress(now, *start, LAUNCH_FLIGHT);
            if t >= 1.0 {
                return false;
            }
            let e = anim::ease_in_out(t);
            // Into the row's icon spot; if the row isn't on screen (another view), toward the
            // top of the list.
            let b = targets
                .get(id)
                .map(|r| egui::pos2(r.left() + 42.0, r.center().y))
                .unwrap_or(egui::pos2(screen.center().x, screen.top() + 140.0));
            let a = from.center();
            let c = egui::pos2(a.x + (b.x - a.x) * 0.35, a.y.min(b.y) - 70.0);
            let p = a.lerp(c, e).lerp(c.lerp(b, e), e);
            // From button-sized to the row icon's size; the name fades out on the way.
            let w = egui::lerp(from.width().max(140.0)..=30.0, e);
            let h = egui::lerp(from.height()..=30.0, e);
            let card = egui::Rect::from_center_size(p + egui::vec2((w - 30.0) / 2.0 * (1.0 - e), 0.0), egui::vec2(w, h));
            let r = egui::lerp(10.0..=15.0, e);
            painter.rect_filled(card.translate(egui::vec2(0.0, 4.0)), r, anim::fade(pal.shadow, 0.35 * (1.0 - e * 0.5)));
            painter.rect_filled(card, r, anim::lerp_color(pal.accent, pal.surface2, e));
            let icon_c = egui::pos2(card.left() + 15.0, card.center().y);
            super::widgets::icon_disc(&painter, icon_c, egui::lerp(11.0..=14.0, e), cat.icon(), super::theme::category_color(*cat), 1.0);
            let name_a = (1.0 - e * 1.8).max(0.0);
            if name_a > 0.01 && card.width() > 60.0 {
                let clip = painter.with_clip_rect(card.shrink(4.0));
                super::widgets::paint_text(&clip, egui::pos2(card.left() + 32.0, card.center().y), egui::Align2::LEFT_CENTER, name, 12.5, anim::fade(pal.on_accent, name_a), card.width() - 40.0);
            }
            true
        });
        ctx.request_repaint();
    }

    /// Removed rows flying into the toolbar's bin: a small card with the file's icon follows
    /// an arc, shrinking, and the bin's lid bumps as it lands.
    fn ghost_overlay(&mut self, ctx: &Context, pal: &Palette, now: f64) {
        let Some(bin) = self.bin_rect else {
            self.ghosts.clear();
            return;
        };
        if self.ghosts.is_empty() {
            return;
        }
        let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::new("ghosts")));
        let mut landed = false;
        self.ghosts.retain(|(from, cat, start)| {
            if now < *start {
                return true;
            }
            let t = anim::progress(now, *start, 0.55);
            if t >= 1.0 {
                landed = true;
                return false;
            }
            let e = anim::ease_in_out(t);
            let a = egui::pos2(from.left() + 42.0, from.center().y);
            let b = bin.center();
            // A quadratic arc that rises before it drops into the bin.
            let c = egui::pos2((a.x + b.x) / 2.0, a.y.min(b.y) - 80.0);
            let p = a.lerp(c, e).lerp(c.lerp(b, e), e);
            let scale = 1.0 - 0.65 * e;
            let card = egui::Rect::from_center_size(p, egui::vec2(46.0, 34.0) * scale);
            let alpha = if t > 0.8 { (1.0 - t) / 0.2 } else { 1.0 };
            painter.rect_filled(card.translate(egui::vec2(0.0, 3.0)), 9.0 * scale, anim::fade(pal.shadow, 0.35 * alpha));
            painter.rect_filled(card, 9.0 * scale, anim::fade(pal.surface2, alpha));
            painter.rect_stroke(card, 9.0 * scale, egui::Stroke::new(1.0f32, anim::fade(pal.border, alpha)), egui::StrokeKind::Inside);
            super::widgets::icon_disc(&painter, p, 11.0 * scale, cat.icon(), super::theme::category_color(*cat), alpha);
            true
        });
        if landed {
            self.bin_bump_at = now;
        }
        ctx.request_repaint();
    }

    /// A burst of confetti from `at` (big download or queue finished, when enabled).
    pub(crate) fn burst(&mut self, at: egui::Pos2, now: f64) {
        if !anim::enabled() {
            return;
        }
        use super::theme::{BRAND_A, BRAND_B, BRAND_MID};
        let colors = [BRAND_A, BRAND_MID, BRAND_B, egui::Color32::from_rgb(34, 197, 94), egui::Color32::from_rgb(250, 204, 21)];
        let mut seed = (now * 1e6) as u64 | 1;
        let mut rnd = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % 10_000) as f32 / 10_000.0
        };
        for i in 0..48 {
            let a = -std::f32::consts::PI * (0.12 + 0.76 * rnd());
            let speed = 260.0 + 300.0 * rnd();
            self.confetti.push(Confetto {
                pos: at,
                vel: egui::vec2(a.cos(), a.sin()) * speed,
                rot: rnd() * 6.28,
                spin: (rnd() - 0.5) * 18.0,
                color: colors[i % colors.len()],
                born: now,
            });
        }
    }

    fn confetti_overlay(&mut self, ctx: &Context) {
        if self.confetti.is_empty() {
            return;
        }
        let now = ctx.input(|i| i.time);
        let dt = ctx.input(|i| i.stable_dt).min(0.05);
        self.confetti.retain(|c| now - c.born < 1.8);
        let painter = ctx.layer_painter(LayerId::new(Order::Foreground, Id::new("confetti")));
        for c in &mut self.confetti {
            c.vel.y += 900.0 * dt;
            c.vel *= 0.992;
            c.pos += c.vel * dt;
            c.rot += c.spin * dt;
            let age = (now - c.born) as f32;
            let a = if age > 1.3 { (1.8 - age) / 0.5 } else { 1.0 };
            let (s, co) = c.rot.sin_cos();
            let (hw, hh) = (3.5, 1.8);
            let corner = |x: f32, y: f32| c.pos + egui::vec2(x * co - y * s, x * s + y * co);
            painter.add(egui::Shape::convex_polygon(
                vec![corner(-hw, -hh), corner(hw, -hh), corner(hw, hh), corner(-hw, hh)],
                anim::fade(c.color, a),
                Stroke::NONE,
            ));
        }
        ctx.request_repaint();
    }

    /// Changing the theme or accent sends rings of the new accent out from where you clicked.
    fn ripple_overlay(&mut self, ctx: &Context, pal: &theme::Palette, now: f64) {
        let Some((at, t0)) = self.ripple else { return };
        let t = ((now - t0) / 0.75) as f32;
        if t >= 1.0 {
            self.ripple = None;
            return;
        }
        let screen = ctx.screen_rect();
        let far = [screen.left_top(), screen.right_top(), screen.left_bottom(), screen.right_bottom()]
            .iter()
            .map(|c| c.distance(at))
            .fold(0.0f32, f32::max);
        let painter = ctx.layer_painter(LayerId::new(Order::Foreground, Id::new("theme_ripple")));
        for (k, lag) in [(0, 0.0f32), (1, 0.12)] {
            let tt = ((t - lag) / (1.0 - lag)).clamp(0.0, 1.0);
            if tt <= 0.0 {
                continue;
            }
            let r = anim::ease_out_cubic(tt) * far;
            let width: f32 = if k == 0 { 3.0 } else { 1.5 };
            painter.circle_stroke(at, r, Stroke::new(width, anim::fade(pal.accent, 0.45 * (1.0 - tt))));
        }
        ctx.request_repaint();
    }
}

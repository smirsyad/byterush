use super::anim;
use super::dialogs::{
    AddDialog, AddRequest, AddResult, CloseChoice, CloseDialog, DeleteDialog, QueueDialog, SettingsDialog,
};
use super::tray::Tray;
use super::theme::{self, Palette};
use super::toasts::{ToastKind, Toasts};
use crate::engine::{AddOptions, Engine, Event};
use crate::i18n::{self, tr, trf, Language};
use crate::model::*;
use crate::util;
use egui::{vec2, Color32, Context, Frame, Key, Margin, ViewportCommand};
use std::collections::{HashMap, HashSet};

pub(crate) const SIDEBAR_W: f32 = 228.0;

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
    Start(Vec<u64>),
    Pause(Vec<u64>),
    Restart(Vec<u64>),
    AskDelete(Vec<u64>),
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
    pub(crate) cache: RowCache,
    pub(crate) seen: HashMap<u64, f64>,
    pub(crate) removing: HashMap<u64, (f64, bool)>,
    pub(crate) actions: Vec<Action>,
    pub(crate) add_dialog: Option<AddDialog>,
    pub(crate) settings_dialog: Option<SettingsDialog>,
    pub(crate) queue_dialog: Option<QueueDialog>,
    pub(crate) delete_dialog: Option<DeleteDialog>,
    close_dialog: Option<CloseDialog>,
    tray: Option<Tray>,
    tray_lang: Option<Language>,
    /// Set once the user chose to quit, so the next close request goes through.
    allow_close: bool,
    pub(crate) toasts: Toasts,
    pub(crate) details_open: bool,
    pub(crate) details_id: Option<u64>,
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
    /// Perf mode only: which code requested repaints, flushed to the perf log every 5 s.
    repaint_causes: (HashMap<String, usize>, f64),
}

impl App {
    /// `start_in_tray`: launched at sign-in with "Start minimized" on.
    pub fn new(cc: &eframe::CreationContext<'_>, engine: Engine, start_in_tray: bool) -> Self {
        engine.attach_ctx(cc.egui_ctx.clone());
        setup_style(&cc.egui_ctx);
        let settings = engine.settings();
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
        i18n::set_language(settings.language);
        let tray = Tray::create(engine.clone());
        // A link sent from the browser while the window is in the tray brings it back.
        engine.set_attention_handler(crate::win32::show);
        // Windows shutdown/sign-out and installers (Restart Manager) close the app without a
        // close request: save and exit the same way the tray's Quit does.
        {
            let engine = engine.clone();
            crate::win32::on_session_end(move || super::tray::quit_now(&engine));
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
            cache: RowCache::default(),
            seen: HashMap::new(),
            removing: HashMap::new(),
            actions: Vec::new(),
            add_dialog: None,
            settings_dialog: None,
            queue_dialog: None,
            delete_dialog: None,
            close_dialog: None,
            tray,
            tray_lang: Some(i18n::current()),
            allow_close: false,
            toasts: Toasts::default(),
            details_open: true,
            details_id: None,
            pal: None,
            applied_pal: None,
            japanese_fonts: None,
            first_frame: true,
            tray_start_pending,
            dwm_round,
            dwm_border: None,
            repaint_causes: (HashMap::new(), 0.0),
        }
    }

    /// Current palette, easing towards the selected theme so any theme switch cross-fades.
    fn palette(&mut self, ctx: &Context) -> Palette {
        let system_dark = ctx.system_theme().is_none_or(|t| t == egui::Theme::Dark);
        let accent = theme::ACCENTS[self.settings.accent % theme::ACCENTS.len()].1;
        let target = Palette::for_theme(self.settings.theme, accent, system_dark);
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
            if !ids.is_empty() {
                for id in &ids {
                    self.removing.remove(id);
                }
                self.engine.remove(&ids, delete_files);
            }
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
                Event::Completed { name } => {
                    if self.settings.notify {
                        self.toasts.push(trf("toast.finished", &[("name", &name)]), ToastKind::Success, now);
                    }
                    if desktop {
                        crate::notify::show(tr("notif.done").into(), name);
                    }
                }
                Event::Failed { name, error } => {
                    if self.settings.notify {
                        let msg = trf("toast.failed", &[("name", &name), ("error", &error)]);
                        self.toasts.push(msg, ToastKind::Error, now);
                    }
                    if desktop {
                        crate::notify::show(tr("notif.failed").into(), format!("{name}
{error}"));
                    }
                }
                Event::QueueFinished(name) => {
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
                Event::AddRequest { urls, name, headers } => {
                    ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(ViewportCommand::Focus);
                    self.open_add(urls.join("\n"), name, headers);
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
            || self.close_dialog.as_ref().is_some_and(|d| d.open)
    }

    fn shortcuts(&mut self, ctx: &Context, cache: &RowCache) {
        if self.any_dialog_open() {
            return;
        }
        let typing = ctx.wants_keyboard_input();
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
            if text.contains("http://") || text.contains("https://") {
                self.open_add(text, None, Headers::new());
            }
        }
        let ids: Vec<u64> = self.selected.iter().copied().collect();
        if del && !ids.is_empty() {
            self.actions.push(Action::AskDelete(ids.clone()));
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

    fn apply_actions(&mut self, ctx: &Context, cache: &RowCache, now: f64) {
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
                Action::AskDelete(ids) => {
                    if !ids.is_empty() {
                        self.delete_dialog = Some(DeleteDialog::new(ids));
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
                    let single = req.urls.len() == 1;
                    let count = req.urls.len();
                    for url in req.urls {
                        self.engine.add(AddOptions {
                            url,
                            file_name: if single { req.name.clone() } else { None },
                            save_dir: req.dir.clone(),
                            connections: req.connections,
                            queue_id: if req.start { None } else { Some(req.queue) },
                            start: req.start,
                            size_hint: if single { req.size } else { None },
                            resumable_hint: single && req.resumable,
                            headers: req.headers.clone(),
                        });
                    }
                    if count > 1 {
                        self.toasts.push(trf("toast.added_n", &[("n", &count)]), ToastKind::Info, now);
                    } else if !req.start {
                        self.toasts.push(tr("toast.added_queue"), ToastKind::Info, now);
                    }
                }
                Action::OpenAdd => self.open_add(String::new(), None, Headers::new()),
                Action::OpenSettings => {
                    self.settings_dialog = Some(SettingsDialog::new(self.settings.clone()))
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
            }
        }
    }

    fn dialogs(&mut self, ctx: &Context, pal: &Palette, cache: &RowCache) {
        if let Some(d) = &mut self.add_dialog {
            match d.show(ctx, pal, &self.engine, &self.queues) {
                AddResult::None => {}
                AddResult::Cancel => d.open = false,
                AddResult::Add(req) => {
                    d.open = false;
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
            if d.s != self.settings {
                self.engine.update_settings(d.s.clone());
            }
            if !d.open && !d.visible {
                self.settings_dialog = None;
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
        s.spacing.item_spacing = vec2(8.0, 7.0);
        s.spacing.button_padding = vec2(12.0, 6.0);
        s.spacing.interact_size.y = 28.0;
        s.spacing.slider_width = 220.0;
        s.text_styles.insert(TextStyle::Body, FontId::proportional(14.0));
        s.text_styles.insert(TextStyle::Button, FontId::proportional(14.0));
        s.text_styles.insert(TextStyle::Small, FontId::proportional(11.5));
        s.text_styles.insert(TextStyle::Heading, FontId::proportional(20.0));
        s.text_styles.insert(TextStyle::Monospace, FontId::monospace(12.5));
        s.animation_time = 0.18;
    });
}

impl eframe::App for App {
    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        let frame_start = std::time::Instant::now();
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
        self.settings = self.engine.settings();
        self.queues = self.engine.queues();
        anim::set_speed(if self.settings.reduce_motion { 0.0 } else { self.settings.anim_speed });
        self.sync_language(ctx);
        self.sync_window_chrome(ctx);
        self.handle_close(ctx);
        let pal = self.palette(ctx);
        let compact = self.settings.compact_titlebar;

        self.process_events(ctx, now);
        // The row cache is moved out for the frame so panels can borrow it alongside `self`.
        let mut cache = std::mem::take(&mut self.cache);
        crate::perf::time("ui.snapshot", || cache.refresh(&self.engine, &self.queues));
        if cache.rebuilt {
            crate::perf::time("ui.track_seen", || self.track_seen(&cache, now));
        }
        crate::perf::time("ui.view", || cache.update_view(self.filter, &self.search, self.sort, now));
        self.finish_removals(now);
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
            .exact_width(SIDEBAR_W)
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::default().fill(pal.sidebar).inner_margin(Margin::symmetric(12, 0)))
            .show(ctx, |ui| crate::perf::time("ui.sidebar", || self.sidebar(ui, &pal, &cache)));

        self.details(ctx, &pal, &cache);

        egui::CentralPanel::default()
            .frame(Frame::default().fill(pal.bg).inner_margin(Margin { left: 8, right: 8, top: 8, bottom: 0 }))
            .show(ctx, |ui| crate::perf::time("ui.list", || self.list(ui, &pal, &cache)));

        self.dialogs(ctx, &pal, &cache);
        self.toasts.show(ctx, &pal, now);
        if compact {
            self.window_frame(ctx, &pal);
        }
        self.apply_actions(ctx, &cache, now);

        // Frame pacing: 60 fps while something moves and the window is focused (even on 120+ Hz
        // screens), 20 fps in the background, a 1 s heartbeat when nothing moves, and nothing at
        // all while minimized or hidden in the tray. A sleeping window still wakes for engine
        // events (they request their own repaint) and redraws as soon as it is restored.
        let focused = ctx.input(|i| i.viewport().focused.unwrap_or(true));
        // egui doesn't report "minimized" on Windows, so ask the OS.
        let sleeping = crate::win32::is_minimized() || crate::win32::in_tray()
            || ctx.input(|i| i.viewport().minimized.unwrap_or(false));
        let animating = cache.any_running || !self.removing.is_empty();
        if sleeping {
            // Running animations (anim::smooth) must not schedule frames either.
            anim::set_frame_interval(f32::INFINITY);
        } else {
            let frame = if focused { 1.0 / 60.0 } else { 1.0 / 20.0 };
            anim::set_frame_interval(frame);
            anim::request_after(ctx, if animating { frame } else { 1.0 });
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
                self.repaint_causes.1 = now;
            }
        }
        crate::perf::record("ui.update (total)", frame_start.elapsed());
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.engine.shutdown();
    }
}

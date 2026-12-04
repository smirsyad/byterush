use super::anim;
use super::app::{status_color, Action, App, RowCache, RowData};
use super::theme::{self, Palette};
use super::widgets::{self, icon_button, paint_text, Icon, Kind};
use crate::i18n::{tr, trf};
use crate::model::Status;
use crate::util;
use crate::engine::{LogEntry, ScanResult};
use egui::{pos2, vec2, Align, Align2, Color32, Context, CursorIcon, FontId, Frame, Id, Layout, Rect, RichText, ScrollArea, Sense, Stroke, Ui, UiBuilder};

/// Default and smallest height of the details panel.
const PANEL_H: f32 = 246.0;
const MIN_H: f32 = 200.0;

impl App {
    /// Bottom panel that slides up when exactly one download is selected.
    pub(crate) fn details(&mut self, ctx: &Context, pal: &Palette, cache: &RowCache) {
        if self.selected.len() == 1 {
            self.details_id = self.selected.iter().next().copied();
        }
        let row = self.details_id.and_then(|id| cache.row(id));
        let open = self.details_open && self.selected.len() == 1 && row.is_some();
        let t = anim::bool_anim(ctx, Id::new("details_t"), open, 11.0);
        if t < 0.003 {
            return;
        }
        let Some(row) = row else { return };
        let ease = anim::ease_out_cubic(t);
        // Drag the top edge to resize; the height is remembered (double-click: back to default).
        let max_h = (ctx.screen_rect().height() * 0.55).max(MIN_H + 20.0);
        let panel_h = self.details_drag.unwrap_or(self.settings.details_h).clamp(MIN_H, max_h);

        egui::TopBottomPanel::bottom("details")
            .exact_height((panel_h * ease).max(1.0))
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::default().fill(pal.surface))
            .show(ctx, |ui| {
                let max = ui.max_rect();
                ui.set_clip_rect(max.intersect(ui.clip_rect()));
                ui.painter().hline(max.x_range(), max.top(), Stroke::new(1.0f32, pal.border));
                let full = Rect::from_min_size(max.min, vec2(max.width(), panel_h));
                let grip = Rect::from_min_max(pos2(max.left(), max.top() - 3.0), pos2(max.right(), max.top() + 4.0));
                let g = ui.interact(grip, Id::new("details_grip"), egui::Sense::click_and_drag());
                let g = g.on_hover_cursor(egui::CursorIcon::ResizeVertical);
                if g.hovered() || g.dragged() {
                    let w = 36.0;
                    ui.painter().line_segment(
                        [pos2(max.center().x - w, max.top() + 1.0), pos2(max.center().x + w, max.top() + 1.0)],
                        Stroke::new(3.0f32, pal.accent),
                    );
                }
                if g.dragged() {
                    self.details_drag = Some((panel_h - g.drag_delta().y).clamp(MIN_H, max_h));
                }
                let reset = g.double_clicked();
                if g.drag_stopped() || reset {
                    let mut s = self.settings.clone();
                    s.details_h = if reset { PANEL_H } else { self.details_drag.unwrap_or(panel_h) };
                    self.engine.update_settings(s.clone());
                    self.settings = s;
                    self.details_drag = None;
                }
                let inner = full.shrink2(vec2(22.0, 18.0));
                ui.scope_builder(UiBuilder::new().max_rect(inner), |ui| {
                    ui.multiply_opacity(t);
                    // The speed history is read for this one download only, not copied for every row.
                    let item = cache.item(row.id);
                    let (history, since) = item
                        .map(|it| {
                            let st = it.stats.lock();
                            (st.history.clone(), st.last_sample.map_or(1.0, |t| t.elapsed().as_secs_f32()))
                        })
                        .unwrap_or_default();
                    // The log is only copied while its tab is showing.
                    let log = if self.details_tab == 2 { item.map(|it| it.log_entries()).unwrap_or_default() } else { Vec::new() };
                    self.details_content(ui, pal, row, &history, since, &log);
                });
                let close = Rect::from_min_size(pos2(full.right() - 44.0, full.top() + 8.0), vec2(34.0, 34.0));
                ui.scope_builder(UiBuilder::new().max_rect(close), |ui| {
                    ui.multiply_opacity(t);
                    if icon_button(ui, pal, Id::new("details_close"), Icon::Close, tr("det.hide"), true, false).clicked() {
                        self.actions.push(Action::ToggleDetails);
                    }
                });
            });
    }

    fn details_content(&mut self, ui: &mut Ui, pal: &Palette, row: &RowData, history: &std::collections::VecDeque<f32>, since_sample: f32, log: &[(i64, LogEntry)]) {
        let ctx = ui.ctx().clone();
        let now = ctx.input(|i| i.time);
        let area = ui.max_rect();
        // Room beyond the default height goes to the speed graph and the connection map.
        let extra = (area.height() - (PANEL_H - 36.0)).max(0.0);
        let painter = ui.painter().clone();
        let left_w = (area.width() * 0.36).clamp(300.0, 400.0);
        let completed = row.rec.status == Status::Completed;

        // Identity block
        let cat = row.rec.category();
        let ccol = theme::category_color(cat);
        let ic = pos2(area.left() + 22.0, area.top() + 22.0);
        widgets::icon_disc(&painter, ic, 22.0, cat.icon(), ccol, 1.0);
        let name_r = paint_text(&painter, pos2(ic.x + 34.0, area.top() + 2.0), Align2::LEFT_TOP, &row.rec.file_name, 16.0, pal.text, left_w - 60.0);
        let scol = anim::smooth_color(&ctx, Id::new(("dsc", row.id)), status_color(pal, row), 8.0);
        let pulse = (row.rec.status == Status::Downloading && anim::enabled()).then(|| ((now * 0.9) % 1.0) as f32);
        let badge = widgets::paint_badge(&painter, pos2(ic.x + 34.0, area.top() + 37.0), row.status_text(), scol, 1.0, pulse);
        widgets::a11y_label(ui, name_r.union(badge), Id::new(("a11y_det_name", row.id)), format!("{}, {}", row.rec.file_name, row.status_text()));
        self.details_tabs(ui, pal, badge, area.left() + left_w);

        let y0 = area.top() + 62.0;
        let label_w = 78.0;
        let kv = |ui: &Ui, y: f32, k: &str, v: &str| {
            let a = paint_text(&painter, pos2(area.left(), y), Align2::LEFT_TOP, k, 12.0, pal.text_faint, label_w - 6.0);
            let b = paint_text(&painter, pos2(area.left() + label_w, y), Align2::LEFT_TOP, v, 12.0, pal.text_dim, left_w - label_w - 4.0);
            widgets::a11y_label(ui, a.union(b), Id::new(("a11y_kv", k)), format!("{k}: {v}"));
        };
        kv(ui, y0, tr("det.link"), &row.rec.url);
        kv(ui, y0 + 19.0, tr("det.saved_to"), &row.rec.path().display().to_string());
        if let Status::Failed(e) = &row.rec.status {
            let r = paint_text(&painter, pos2(area.left(), y0 + 38.0), Align2::LEFT_TOP, e, 12.0, pal.danger, left_w);
            widgets::a11y_label(ui, r, Id::new("a11y_det_err"), trf("log.failed", &[("error", e)]));
        } else if let Some((text, col)) = checksum_line(pal, row) {
            paint_text(&painter, pos2(area.left(), y0 + 38.0), Align2::LEFT_TOP, tr("det.checksum"), 12.0, pal.text_faint, label_w - 6.0);
            let mut vx = area.left() + label_w;
            if let Some(ok) = row.rec.checksum_ok.filter(|_| row.rec.checksum.is_some()) {
                // Stamps in when the check finishes (the list's mark does the same).
                let st = widgets::appear_t(&ctx, Id::new(("ck_stamp_det", row.id)), Some(ok), now);
                let scale = if ok && st < 1.0 { anim::ease_out_back(st).max(0.05) } else { 1.0 };
                widgets::paint_mark(&painter, pos2(vx + 4.5, y0 + 38.0 + 8.0), 9.0 * scale, ok, col);
                vx += 15.0;
            }
            let r = paint_text(&painter, pos2(vx, y0 + 38.0), Align2::LEFT_TOP, &text, 12.0, col, left_w - (vx - area.left()) - 4.0);
            let spoken = format!("{}: {text}", tr("det.checksum"));
            let resp = ui.interact(r, Id::new(("det_ck", row.id)), Sense::hover());
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, &spoken));
            if let Some(h) = &row.rec.checksum {
                resp.on_hover_text(trf("det.ck_tip", &[("hash", h)]));
            }
        }

        let btn_rect = Rect::from_min_size(pos2(area.left(), y0 + 58.0), vec2(left_w + 120.0, 36.0));
        ui.scope_builder(UiBuilder::new().max_rect(btn_rect).layout(Layout::left_to_right(Align::Center)), |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if row.running {
                if widgets::icon_text_button(ui, pal, Icon::Pause, tr("det.pause"), Kind::Secondary, true).clicked() {
                    self.actions.push(Action::Pause(vec![row.id]));
                }
            } else if !completed {
                let label = tr(if row.is_failed() { "det.retry" } else { "det.resume" });
                if widgets::icon_text_button(ui, pal, Icon::Play, label, Kind::Primary, true).clicked() {
                    self.actions.push(Action::Start(vec![row.id]));
                }
            } else if widgets::button(ui, pal, tr("det.open"), Kind::Primary, true).clicked() {
                self.actions.push(Action::OpenFile(row.id));
            }
            if widgets::icon_text_button(ui, pal, Icon::Folder, tr("det.folder"), Kind::Secondary, true).clicked() {
                self.actions.push(Action::OpenFolder(row.id));
            }
            if widgets::icon_text_button(ui, pal, Icon::Link, tr("det.copy"), Kind::Ghost, true).clicked() {
                self.actions.push(Action::CopyLink(vec![row.id]));
            }
        });

        // Stats grid
        let sx = area.left() + left_w + 28.0;
        let col_w = 132.0;
        let dl = row.downloaded;
        let parts_left = row.rec.segments.iter().filter(|s| !s.is_done()).count();
        let max = row.rec.connections;
        let seg_top = area.top() + 172.0 + extra;
        match self.details_tab {
            1 => {
                parts_table(ui, pal, row, Rect::from_min_max(pos2(sx, area.top()), pos2(area.right() - 40.0, seg_top - 10.0)));
                self.segment_map(&painter, &ctx, pal, row, area, seg_top, completed, now);
                return;
            }
            2 => {
                log_list(ui, pal, row.id, log, Rect::from_min_max(pos2(sx, area.top()), pos2(area.right() - 40.0, area.bottom())));
                return;
            }
            _ => {}
        }
        let stats = [
            (tr("det.size"), row.rec.total_size.map(util::format_size).unwrap_or_else(|| tr("list.unknown").into())),
            (tr("det.downloaded"), util::format_size(dl)),
            (tr("det.speed"), if row.running { util::format_speed(row.speed) } else { "—".into() }),
            (tr("det.time_left"), row.eta().map(util::format_eta).unwrap_or_else(|| "—".into())),
            (
                tr("det.connections"),
                if row.running {
                    trf("det.conn_active", &[("active", &parts_left), ("max", &max)])
                } else {
                    trf("det.conn_max", &[("max", &max)])
                },
            ),
            (
                tr("det.resume_support"),
                tr(if row.rec.segments.is_empty() && !row.rec.resumable {
                    "det.not_checked"
                } else if row.rec.resumable {
                    "det.supported"
                } else {
                    "det.not_supported"
                })
                .into(),
            ),
        ];
        for (i, (k, v)) in stats.iter().enumerate() {
            let cx = sx + (i % 2) as f32 * col_w;
            let cy = area.top() + (i / 2) as f32 * 42.0;
            let a = paint_text(&painter, pos2(cx, cy), Align2::LEFT_TOP, k, 11.0, pal.text_faint, col_w - 8.0);
            let b = paint_text(&painter, pos2(cx, cy + 15.0), Align2::LEFT_TOP, v, 14.0, pal.text, col_w - 8.0);
            widgets::a11y_label(ui, a.union(b), Id::new(("a11y_stat", i)), format!("{k}: {v}"));
        }

        // Speed graph (leaves room for the hide button in the corner)
        let gx = sx + col_w * 2.0 + 12.0;
        let graph = Rect::from_min_max(pos2(gx, area.top()), pos2(area.right() - 32.0, area.top() + 154.0 + extra));
        if graph.width() > 140.0 {
            widgets::paint_graph(&painter, &ctx, Id::new(("graph", row.id)), graph, history, since_sample, pal, row.running, now);
        }

        self.segment_map(&painter, &ctx, pal, row, area, seg_top, completed, now);
    }

    /// Info · Connections · Log, beside the status badge (ending near `right`).
    fn details_tabs(&mut self, ui: &mut Ui, pal: &Palette, badge: Rect, right: f32) {
        let ctx = ui.ctx().clone();
        let painter = ui.painter().clone();
        let labels = [tr("det.tab_info"), tr("det.tab_parts"), tr("det.tab_log")];
        let font = FontId::proportional(12.5);
        let widths: Vec<f32> = labels.iter().map(|l| painter.layout_no_wrap(l.to_string(), font.clone(), pal.text).size().x).collect();
        let gap = 16.0;
        let total: f32 = widths.iter().sum::<f32>() + gap * (labels.len() - 1) as f32;
        let mut x = (right - total).max(badge.right() + 18.0);
        let y = badge.center().y;
        let mut xs = Vec::new();
        for (i, label) in labels.iter().enumerate() {
            let r = Rect::from_min_size(pos2(x, y - 11.0), vec2(widths[i], 22.0));
            let selected = self.details_tab == i;
            let resp = ui
                .interact(r.expand2(vec2(6.0, 0.0)), Id::new(("det_tab", i)), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand);
            resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, selected, *label));
            if resp.clicked() {
                self.set_details_tab(i);
            }
            let h = anim::bool_anim(&ctx, Id::new(("det_tab_h", i)), resp.hovered(), 18.0);
            let col = if selected { pal.text } else { anim::lerp_color(pal.text_faint, pal.text, h * 0.6) };
            painter.text(pos2(x, y), Align2::LEFT_CENTER, *label, font.clone(), col);
            xs.push(x);
            x += widths[i] + gap;
        }
        // The underline slides to the chosen tab.
        let sel = self.details_tab.min(labels.len() - 1);
        let ux = anim::smooth(&ctx, Id::new("det_tab_ux"), xs[sel], 16.0);
        let uw = anim::smooth(&ctx, Id::new("det_tab_uw"), widths[sel], 16.0);
        painter.rect_filled(Rect::from_min_size(pos2(ux, y + 9.0), vec2(uw, 2.0)), 1.0, pal.accent);
    }

    #[allow(clippy::too_many_arguments)]
    fn segment_map(&self, painter: &egui::Painter, ctx: &Context, pal: &Palette, row: &RowData, area: Rect, seg_top: f32, completed: bool, now: f64) {
        let painter = painter.clone();
        let ctx = ctx.clone();
        paint_text(&painter, pos2(area.left(), seg_top), Align2::LEFT_TOP, tr("det.map"), 12.0, pal.text_faint, 260.0);
        let bar = Rect::from_min_max(pos2(area.left(), seg_top + 20.0), pos2(area.right(), seg_top + 36.0));
        if completed {
            // Finished downloads no longer keep their part map: show a full bar.
            painter.rect_filled(bar, 4.0, pal.success);
            paint_text(&painter, pos2(area.right(), seg_top), Align2::RIGHT_TOP, "100%", 12.0, pal.text_dim, 260.0);
        } else if row.rec.segments.is_empty() && !row.running {
            painter.rect_filled(bar, 4.0, pal.track);
            painter.text(bar.center(), Align2::CENTER_CENTER, tr("det.map_empty"), egui::FontId::proportional(11.0), pal.text_faint);
        } else {
            let pct = row.progress().map(|p| format!("{:.1}%", p * 100.0)).unwrap_or_else(|| "—".into());
            let summary = trf("det.parts", &[("pct", &pct), ("n", &row.rec.segments.len())]);
            paint_text(&painter, pos2(area.right(), seg_top), Align2::RIGHT_TOP, &summary, 12.0, pal.text_dim, 260.0);
            widgets::paint_segments(&painter, &ctx, Id::new(("segs", row.id)), bar, &row.rec.segments, row.rec.total_size, pal, row.running, now);
        }
    }
}

/// The details panel's checksum line: what the file is checked against, and the result.
fn checksum_line(pal: &Palette, row: &RowData) -> Option<(String, Color32)> {
    let r = &row.rec;
    let completed = r.status == Status::Completed;
    let Some(hash) = &r.checksum else {
        return completed.then(|| (tr("det.ck_none").to_string(), pal.text_faint));
    };
    let what = super::dialogs::checksum_what(crate::checksum::algo_name(hash), r.checksum_source.as_ref());
    Some(match r.checksum_ok {
        Some(true) => (trf("det.ck_ok", &[("what", &what)]), pal.success),
        Some(false) => (trf("det.ck_bad", &[("what", &what)]), pal.danger),
        None if r.checksum_checking => (trf("det.ck_checking", &[("what", &what)]), pal.text_dim),
        None => (trf("det.ck_pending", &[("what", &what)]), pal.text_dim),
    })
}

/// Connections tab: one line per part, with its byte range, progress and state.
fn parts_table(ui: &mut Ui, pal: &Palette, row: &RowData, region: Rect) {
    let painter = ui.painter().clone();
    let segs = &row.rec.segments;
    if segs.is_empty() {
        let msg = if row.rec.status == Status::Completed { tr("det.parts_done") } else { tr("det.parts_none") };
        paint_text(&painter, pos2(region.left(), region.top() + 4.0), Align2::LEFT_TOP, msg, 12.0, pal.text_faint, region.width());
        return;
    }
    // Columns: part, range, progress bar + percent, state.
    let cols = [0.0, 52.0, 250.0, 420.0];
    let heads = [tr("det.col_part"), tr("det.col_range"), tr("det.col_progress"), tr("det.col_state")];
    for (x, h) in cols.iter().zip(heads) {
        paint_text(&painter, pos2(region.left() + x, region.top()), Align2::LEFT_TOP, h, 11.0, pal.text_faint, 160.0);
    }
    let list = Rect::from_min_max(pos2(region.left(), region.top() + 20.0), region.max);
    ui.scope_builder(UiBuilder::new().max_rect(list), |ui| {
        ScrollArea::vertical().id_salt(("parts", row.id)).auto_shrink([false, false]).show(ui, |ui| {
            for (i, s) in segs.iter().enumerate() {
                let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
                let p = ui.painter();
                let y = r.center().y;
                let at = |k: usize| pos2(r.left() + cols[k], y);
                paint_text(p, at(0), Align2::LEFT_CENTER, &format!("{}", i + 1), 12.0, pal.text_dim, 44.0);
                let end = if s.is_open() { tr("list.unknown").to_string() } else { util::format_size(s.end) };
                paint_text(p, at(1), Align2::LEFT_CENTER, &format!("{} – {}", util::format_size(s.start), end), 12.0, pal.text_dim, 190.0);
                let len = s.end.saturating_sub(s.start);
                let frac = if s.is_done() { 1.0 } else if len > 0 && !s.is_open() { (s.downloaded as f32 / len as f32).clamp(0.0, 1.0) } else { 0.0 };
                let bar = Rect::from_min_size(pos2(r.left() + cols[2], y - 3.0), vec2(110.0, 6.0));
                p.rect_filled(bar, 3.0, pal.track);
                let col = if s.is_done() { pal.success } else { pal.accent };
                p.rect_filled(Rect::from_min_size(bar.min, vec2(bar.width() * frac, bar.height())), 3.0, col);
                paint_text(p, pos2(bar.right() + 8.0, y), Align2::LEFT_CENTER, &format!("{:.0}%", frac * 100.0), 12.0, pal.text_dim, 44.0);
                let (state, scol) = if s.is_done() {
                    (tr("det.part_done"), pal.success)
                } else if row.running && s.downloaded > 0 {
                    (tr("det.part_active"), pal.accent)
                } else {
                    (tr("det.part_waiting"), pal.text_faint)
                };
                paint_text(p, at(3), Align2::LEFT_CENTER, state, 12.0, scol, 120.0);
                let spoken = trf("det.part_a11y", &[("n", &(i + 1)), ("from", &util::format_size(s.start)), ("to", &end), ("pct", &format!("{:.0}", frac * 100.0)), ("state", &state)]);
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, &spoken));
            }
        });
    });
}

/// Log tab: this session's events for the download, newest at the bottom.
/// Width of the Log tab's time column ("23:59:59" and a gap).
const TIME_W: f32 = 58.0;

fn log_list(ui: &mut Ui, pal: &Palette, id: u64, log: &[(i64, LogEntry)], region: Rect) {
    if log.is_empty() {
        paint_text(ui.painter(), pos2(region.left(), region.top() + 4.0), Align2::LEFT_TOP, tr("det.log_empty"), 12.0, pal.text_faint, region.width());
        return;
    }
    ui.scope_builder(UiBuilder::new().max_rect(region), |ui| {
        ScrollArea::vertical().id_salt(("log", id)).auto_shrink([false, false]).stick_to_bottom(true).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            for (t, e) in log {
                let (text, col) = log_text(pal, e);
                let time = chrono::DateTime::from_timestamp(*t, 0)
                    .map(|d| d.with_timezone(&chrono::Local).format("%H:%M:%S").to_string())
                    .unwrap_or_default();
                // The time in the same font as the message (a monospace font sits on a different
                // baseline), in a fixed-width column so the messages line up.
                ui.horizontal_top(|ui| {
                    ui.allocate_ui_with_layout(vec2(TIME_W, 0.0), Layout::left_to_right(Align::TOP), |ui| {
                        ui.set_min_width(TIME_W);
                        ui.label(RichText::new(time).size(12.0).color(pal.text_faint));
                    });
                    ui.add(egui::Label::new(RichText::new(text).size(12.0).color(col)).wrap());
                });
            }
        });
    });
}

impl App {
    /// Switches the details panel's tab and remembers it.
    pub(crate) fn set_details_tab(&mut self, tab: usize) {
        self.details_tab = tab;
        if self.settings.details_tab != tab {
            let mut s = self.settings.clone();
            s.details_tab = tab;
            self.engine.update_settings(s.clone());
            self.settings = s;
        }
    }
}

/// A log entry in words, and its colour.
fn log_text(pal: &Palette, e: &LogEntry) -> (String, Color32) {
    match e {
        LogEntry::Added => (tr("log.added").into(), pal.text_dim),
        LogEntry::Started => (tr("log.started").into(), pal.text_dim),
        LogEntry::Info { size, resumable, parts } => {
            let size = size.map(util::format_size).unwrap_or_else(|| tr("list.unknown").into());
            let resume = tr(if *resumable { "log.resumable" } else { "log.not_resumable" });
            (trf("log.info", &[("size", &size), ("resume", &resume), ("n", parts)]), pal.text_dim)
        }
        LogEntry::Retry { part, error } => (trf("log.retry", &[("part", part), ("error", error)]), pal.warning),
        LogEntry::Throttled { conns } => (trf("log.throttled", &[("n", conns)]), pal.warning),
        LogEntry::Paused => (tr("log.paused").into(), pal.text_dim),
        LogEntry::Finished => (tr("log.finished").into(), pal.success),
        LogEntry::Failed(err) => (trf("log.failed", &[("error", err)]), pal.danger),
        LogEntry::NetworkLost => (tr("log.network").into(), pal.warning),
        LogEntry::DiskFull => (tr("log.disk_full").into(), pal.warning),
        LogEntry::ChecksumFound { hash, source } => {
            let what = super::dialogs::checksum_what(crate::checksum::algo_name(hash), Some(source));
            (trf("log.ck_found", &[("what", &what)]), pal.text_dim)
        }
        LogEntry::ChecksumChecked(true) => (tr("log.ck_ok").into(), pal.success),
        LogEntry::ChecksumChecked(false) => (tr("log.ck_bad").into(), pal.danger),
        LogEntry::Scanned(ScanResult::Clean) => (tr("log.scan_clean").into(), pal.success),
        LogEntry::Scanned(ScanResult::Threat) => (tr("log.scan_threat").into(), pal.danger),
        LogEntry::Scanned(ScanResult::Unavailable) => (tr("log.scan_na").into(), pal.text_faint),
        LogEntry::RetryLater { attempt, max, minutes } => {
            (trf("log.retry_later", &[("n", minutes), ("k", attempt), ("max", max)]), pal.warning)
        }
        LogEntry::Reopened => (tr("log.reopened").into(), pal.text_faint),
        LogEntry::Extracted { files, folder } => (trf("log.extracted", &[("n", files), ("folder", folder)]), pal.success),
        LogEntry::ExtractFailed(e) => (trf("log.extract_failed", &[("error", e)]), pal.danger),
        LogEntry::ExtractSkipped => (tr("log.extract_skipped").into(), pal.warning),
        LogEntry::ArchiveDeleted => (tr("log.archive_deleted").into(), pal.text_dim),
    }
}

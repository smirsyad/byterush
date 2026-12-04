use super::anim::{self, fade, lerp_color};
use super::app::{status_color, Action, App, Filter, RowCache, RowData, SortKey};
use super::theme::{self, Palette};
use super::widgets::{self, paint_text, Icon, Kind};
use crate::i18n::{tr, trf};
use crate::model::{ColumnPref, Status};
use crate::util;
use egui::{
    pos2, vec2, Align2, CursorIcon, FontId, Id, Modifiers, Pos2, Rect, RichText, ScrollArea, Sense, Shape,
    Stroke, StrokeKind, Ui,
};

/// Where the first-run checklist points for the browser extension.
const EXTENSION_URL: &str = "https://github.com/smirsyad/byterush#browser-extension";

const ROW_H: f32 = 52.0;
/// Row height with Settings → Appearance → Compact list.
const ROW_H_COMPACT: f32 = 38.0;
const HEADER_H: f32 = 30.0;
/// A date group's heading in the list (Today, Yesterday…).
const GROUP_H: f32 = 30.0;

#[derive(Clone, Copy)]
pub(crate) struct Col {
    pub key: Option<SortKey>,
    pub title: &'static str,
    pub x: f32,
    pub w: f32,
    /// 1 when fully shown; between 0 and 1 while the column folds away or comes back as the
    /// window narrows or widens.
    pub vis: f32,
}

/// The columns after Name, in their default order and widths.
const COLUMN_DEFS: [(&str, Option<SortKey>, f32); 6] = [
    ("col.size", Some(SortKey::Size), 108.0),
    ("col.progress", Some(SortKey::Progress), 180.0),
    ("col.speed", Some(SortKey::Speed), 96.0),
    ("col.eta", None, 82.0),
    ("col.status", Some(SortKey::Status), 122.0),
    ("col.added", Some(SortKey::Added), 112.0),
];
const NAME_MIN_W: f32 = 170.0;

/// The user's column layout, completed with any column it doesn't mention.
pub(crate) fn column_prefs(saved: &[ColumnPref]) -> Vec<ColumnPref> {
    let mut out: Vec<ColumnPref> = saved.iter().filter(|p| COLUMN_DEFS.iter().any(|d| d.0 == p.key)).cloned().collect();
    for (key, _, w) in COLUMN_DEFS {
        if !out.iter().any(|p| p.key == key) {
            out.push(ColumnPref { key: key.to_string(), width: w, visible: true });
        }
    }
    out
}

/// Name first (it takes the remaining width), then the visible columns in the user's order.
/// When the window is too narrow, columns are dropped from the end.
fn columns(ctx: &egui::Context, width: f32, prefs: &[ColumnPref]) -> Vec<Col> {
    let all: Vec<(&'static str, Option<SortKey>, f32)> = prefs
        .iter()
        .filter(|p| p.visible)
        .filter_map(|p| COLUMN_DEFS.iter().find(|d| d.0 == p.key).map(|d| (d.0, d.1, p.width)))
        .collect();
    let mut used = all.clone();
    // Too narrow for all of them: drop the least important first (when added, time left,
    // speed…), keeping progress and status to the last.
    const DROP_ORDER: [&str; 6] = ["col.added", "col.eta", "col.speed", "col.size", "col.status", "col.progress"];
    for key in DROP_ORDER {
        if used.iter().map(|c| c.2).sum::<f32>() + 30.0 + NAME_MIN_W <= width {
            break;
        }
        used.retain(|c| c.0 != key);
    }
    // Columns fold away (and come back) smoothly instead of popping as the width changes.
    let shown: Vec<(&'static str, Option<SortKey>, f32, f32)> = all
        .into_iter()
        .filter_map(|(title, key, w)| {
            let keep = used.iter().any(|u| u.0 == title);
            let v = anim::ease_in_out(anim::bool_anim(ctx, egui::Id::new(("col_fit", title)), keep, 9.0));
            (v > 0.005).then_some((title, key, w * v, v))
        })
        .collect();
    let fixed: f32 = shown.iter().map(|c| c.2).sum();
    let name_w = (width - fixed - 30.0).max(NAME_MIN_W);
    let mut cols = vec![Col { key: Some(SortKey::Name), title: "col.name", x: 16.0, w: name_w, vis: 1.0 }];
    let mut x = 16.0 + name_w;
    for (title, key, w, vis) in shown {
        cols.push(Col { key, title, x, w, vis });
        x += w;
    }
    cols
}

/// A checksum mark stamping in: its scale (overshooting, then settling) and, for a mismatch,
/// a sideways shake. `t` from `widgets::appear_t`.
fn stamp(t: f32, ok: bool) -> (f32, f32) {
    if t >= 1.0 {
        return (1.0, 0.0);
    }
    if ok {
        (anim::ease_out_back(t).max(0.05), 0.0)
    } else {
        (1.0, (t * std::f32::consts::PI * 6.0).sin() * (1.0 - t) * 4.0)
    }
}

/// The glint around a mark that just stamped in: a ring that grows and fades.
fn stamp_ring(p: &egui::Painter, at: Pos2, t: f32, ok: bool, col: egui::Color32) {
    if ok && t < 1.0 {
        p.circle_stroke(at, 5.0 + 11.0 * t, Stroke::new(1.5f32 * (1.0 - t), fade(col, 0.7 * (1.0 - t))));
    }
}

impl App {
    pub(crate) fn list(&mut self, ui: &mut Ui, pal: &Palette, cache: &RowCache) {
        let ctx = ui.ctx().clone();
        let now = ctx.input(|i| i.time);
        let prefs = self.col_override.clone().unwrap_or_else(|| column_prefs(&self.settings.columns));
        let cols = columns(&ctx, ui.available_width(), &prefs);
        let row_h = if self.settings.compact_rows { ROW_H_COMPACT } else { ROW_H };
        self.file_icons.poll(&ctx);
        self.row_rects.clear();
        self.header(ui, pal, &cols, &prefs);

        let n = cache.visible.len();
        let any_grouped = cache.groups.as_ref().is_some_and(|g| g.counts.iter().any(|c| *c > 0));
        if n == 0 && !any_grouped {
            self.empty_state(ui, pal, now);
            return;
        }
        let list_rect = ui.available_rect_before_wrap();
        let bar_t = anim::ease_in_out(anim::bool_anim(&ctx, Id::new("selbar"), self.selected.len() >= 2, 10.0));

        ScrollArea::vertical()
            .drag_to_scroll(false)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let width = ui.available_width();
                // Rows only shrink while a removal animates; otherwise every row is row_h tall and
                // the on-screen range can be computed directly instead of walking the whole list.
                let heights: Option<Vec<f32>> = (!self.removing.is_empty()).then(|| {
                    cache.visible.iter().map(|&i| row_h * (1.0 - self.removal_t(cache.rows[i].id, now))).collect()
                });
                let h_of = |k: usize| heights.as_ref().map_or(row_h, |h| h[k]);
                // Sorted by date added: each row's place, with the group headings between them.
                let mut group_heads: Vec<(f32, u8, usize)> = Vec::new();
                let ys: Option<Vec<f32>> = cache.groups.as_ref().map(|g| {
                    let order: [u8; 4] = if self.sort.1 { [3, 2, 1, 0] } else { [0, 1, 2, 3] };
                    let mut ys = Vec::with_capacity(n);
                    let (mut y, mut k) = (0.0, 0);
                    for grp in order {
                        if g.counts[grp as usize] == 0 {
                            continue;
                        }
                        group_heads.push((y, grp, g.counts[grp as usize]));
                        y += GROUP_H;
                        while k < n && g.of_visible[k] == grp {
                            ys.push(y);
                            y += h_of(k);
                            k += 1;
                        }
                    }
                    while k < n {
                        ys.push(y);
                        y += h_of(k);
                        k += 1;
                    }
                    ys
                });
                let content_h = match (&ys, &heights) {
                    (Some(ys), _) if n > 0 => ys[n - 1] + h_of(n - 1),
                    (Some(_), _) => group_heads.len() as f32 * GROUP_H,
                    (None, Some(h)) => h.iter().sum(),
                    (None, None) => n as f32 * row_h,
                };
                // Room for the selection bar, so it never covers the last row.
                let total = content_h + 12.0 + 64.0 * bar_t;
                let (area, bg) = ui.allocate_exact_size(vec2(width, total), Sense::CLICK);
                if bg.clicked() {
                    self.selected.clear();
                }
                // A download just added: reveal it once it's in the list (it isn't hidden by the
                // filter or search; those are left as they are).
                if let Some((id, until)) = self.pending_reveal {
                    if cache.visible_ids.contains(&id) {
                        self.scroll_to = Some(id);
                        self.pending_reveal = None;
                    } else if ui.input(|i| i.time) > until {
                        self.pending_reveal = None;
                    }
                }
                if let Some(target) = self.scroll_to.take() {
                    if let Some(k) = cache.visible_ids.iter().position(|id| *id == target) {
                        let y = ys.as_ref().map_or(k as f32 * row_h, |ys| ys[k]);
                        let row = Rect::from_min_size(area.min + vec2(0.0, y), vec2(width, row_h));
                        ui.scroll_to_rect(row, None);
                    }
                }
                let clip = ui.clip_rect();
                // Rows up to one screen beyond the viewport keep animating; further ones snap.
                let margin = clip.height();
                let (lo, hi) = (clip.top() - area.top() - margin, clip.bottom() - area.top() + margin);
                let max_jump = clip.height() * 1.5;

                let draw = |k: usize, target: f32, h: f32, app: &mut App, ui: &mut Ui| {
                    let row = &cache.rows[cache.visible[k]];
                    // Rows glide to their new position when sorting, filtering or removing.
                    let sy = anim::smooth_near(&ctx, Id::new(("row_y", row.id)), target, 15.0, max_jump);
                    let rect = Rect::from_min_size(area.min + vec2(0.0, sy), vec2(width, h));
                    if rect.height() >= 0.5 && clip.intersects(rect) {
                        let rect = app.arrival(ui, pal, row.id, rect, now);
                        app.row(ui, pal, row, rect, &cols, now, &cache.visible_ids);
                        app.finish_flourish(ui, pal, row.id, rect, now);
                    }
                };
                match (&ys, &heights) {
                    (Some(ys), _) => {
                        // Binary search for the rows near the screen, even with 10 000 of them.
                        let first = ys.partition_point(|y| *y + row_h < lo);
                        let last = ys.partition_point(|y| *y <= hi);
                        for k in first..last {
                            draw(k, ys[k], h_of(k), self, ui);
                        }
                    }
                    (None, None) => {
                        let first = ((lo / row_h).floor().max(0.0) as usize).min(n);
                        let last = ((hi / row_h).ceil().max(0.0) as usize).min(n);
                        for k in first..last {
                            draw(k, k as f32 * row_h, row_h, self, ui);
                        }
                    }
                    (None, Some(h)) => {
                        let mut y = 0.0;
                        for k in 0..n {
                            if y + h[k] >= lo && y <= hi {
                                draw(k, y, h[k], self, ui);
                            }
                            y += h[k];
                        }
                    }
                }
                for (y, grp, count) in group_heads {
                    let rect = Rect::from_min_size(area.min + vec2(0.0, y), vec2(width, GROUP_H));
                    if clip.intersects(rect) {
                        self.group_heading(ui, pal, rect, grp, count);
                    }
                }
            });
        if bar_t > 0.01 {
            self.selection_bar(ui, pal, cache, list_rect, bar_t);
        }
        self.row_drag_step(&ctx, pal, cache);
        // A finished row was dragged out of the window: hand its file to Windows' drag and drop.
        if let Some(id) = self.drag_out.take() {
            self.start_drag_out(id, cache);
        }
    }

    /// Rows being dragged: a small card follows the pointer; let go over a sidebar queue and
    /// they move there; leave the window with a finished one and it becomes a file drag.
    fn row_drag_step(&mut self, ctx: &egui::Context, pal: &Palette, cache: &RowCache) {
        let Some((ids, grabbed)) = self.row_drag.clone() else { return };
        let (pos, released) = ctx.input(|i| (i.pointer.latest_pos(), i.pointer.any_released() || !i.pointer.primary_down()));
        if released {
            crate::perf::note(&format!("row drag: released over queue {:?}", self.drop_queue));
            if let Some(q) = self.drop_queue.take() {
                self.actions.push(Action::MoveToQueue(ids, q));
            }
            self.row_drag = None;
            return;
        }
        let Some(pos) = pos else { return };
        let finished = cache.row(grabbed).is_some_and(|r| r.rec.status == Status::Completed);
        if !ctx.screen_rect().shrink(2.0).contains(pos) {
            if finished {
                self.drag_out = Some(grabbed);
            }
            self.row_drag = None;
            return;
        }
        let label = match ids.as_slice() {
            [one] => cache.row(*one).map(|r| r.rec.file_name.clone()).unwrap_or_default(),
            many => trf("drag.n", &[("n", &many.len())]),
        };
        let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, Id::new("row_drag")));
        let g = p.layout_no_wrap(label, FontId::proportional(12.5), pal.text);
        let w = g.size().x.min(260.0) + 20.0;
        let card = Rect::from_min_size(pos + vec2(14.0, 10.0), vec2(w, 26.0));
        p.rect_filled(card.translate(vec2(0.0, 3.0)), 8.0, fade(pal.shadow, 0.35));
        p.rect_filled(card, 8.0, pal.surface2);
        p.rect_stroke(card, 8.0, Stroke::new(1.0f32, if self.drop_queue.is_some() { pal.accent } else { pal.border }), StrokeKind::Inside);
        let clip = p.with_clip_rect(card.shrink(4.0));
        clip.galley(pos2(card.left() + 10.0, card.center().y - g.size().y / 2.0), g, pal.text);
        ctx.request_repaint();
    }

    /// A date group's heading: click to fold it away or back.
    fn group_heading(&mut self, ui: &mut Ui, pal: &Palette, rect: Rect, grp: u8, count: usize) {
        let id = Id::new(("group_head", grp));
        let resp = ui.interact(rect, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        let folded = self.settings.collapsed_groups & (1 << grp) != 0;
        let label = tr(crate::ui::rows::GROUP_KEYS[grp as usize]);
        let spoken = trf(if folded { "grp.a11y_folded" } else { "grp.a11y_open" }, &[("name", &label), ("n", &count)]);
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &spoken));
        let ctx = ui.ctx();
        let hover = anim::bool_anim(ctx, id.with("h"), resp.hovered(), 16.0);
        let open = anim::ease_in_out(anim::bool_anim(ctx, id.with("o"), !folded, 12.0));
        let p = ui.painter();
        p.rect_filled(rect.shrink2(vec2(6.0, 2.0)), 6.0, fade(pal.row_hover, hover));
        // A chevron that turns from ▸ to ▾.
        let c = pos2(rect.left() + 22.0, rect.center().y);
        let a = open * std::f32::consts::FRAC_PI_2;
        let rot = |x: f32, y: f32| c + vec2(x * a.cos() - y * a.sin(), x * a.sin() + y * a.cos());
        let col = lerp_color(pal.text_faint, pal.text_dim, hover);
        p.add(Shape::line(vec![rot(-2.0, -4.0), rot(2.0, 0.0), rot(-2.0, 4.0)], Stroke::new(1.5f32, col)));
        let lr = paint_text(p, pos2(rect.left() + 36.0, rect.center().y), Align2::LEFT_CENTER, label, 12.5, lerp_color(pal.text_dim, pal.text, hover), 200.0);
        paint_text(p, pos2(lr.right() + 8.0, rect.center().y), Align2::LEFT_CENTER, &count.to_string(), 12.0, pal.text_faint, 80.0);
        p.hline((lr.right() + 34.0)..=(rect.right() - 16.0), rect.center().y, Stroke::new(1.0f32, fade(pal.border, 0.7)));
        if resp.clicked() {
            let mut s = self.settings.clone();
            s.collapsed_groups ^= 1 << grp;
            self.engine.update_settings(s.clone());
            self.settings = s;
        }
    }

    /// Several rows selected: a bar floats up from the bottom of the list with their count and
    /// size, and what can be done to all of them.
    fn selection_bar(&mut self, ui: &mut Ui, pal: &Palette, cache: &RowCache, list: Rect, t: f32) {
        let rows: Vec<&RowData> = self.selected.iter().filter_map(|id| cache.row(*id)).collect();
        let ids: Vec<u64> = rows.iter().map(|r| r.id).collect();
        let id = Id::new("selbar_text");
        // While it slides away the selection may already be gone: keep showing what it said.
        let label = if rows.len() >= 2 {
            let size: u64 = rows.iter().filter_map(|r| r.rec.total_size).sum();
            let text = if size > 0 {
                trf("sel.count_size", &[("n", &rows.len()), ("size", &util::format_size(size))])
            } else {
                trf("sel.count", &[("n", &rows.len())])
            };
            ui.ctx().data_mut(|d| d.insert_temp(id, text.clone()));
            text
        } else {
            ui.ctx().data(|d| d.get_temp::<String>(id)).unwrap_or_default()
        };
        let can_resume = rows.iter().any(|r| !r.running && r.rec.status != Status::Completed);
        let can_pause = rows.iter().any(|r| r.running);
        let w = 470.0f32.min(list.width() - 32.0);
        let rect = Rect::from_center_size(
            pos2(list.center().x, list.bottom() - 34.0 + (1.0 - t) * 60.0),
            vec2(w, 46.0),
        );
        let painter = ui.painter().clone();
        painter.rect_filled(rect.translate(vec2(0.0, 4.0)), 14.0, fade(pal.shadow, 0.3 * t));
        painter.rect_filled(rect, 12.0, fade(pal.surface2, t));
        painter.rect_stroke(rect, 12.0, Stroke::new(1.0f32, fade(pal.border, t)), StrokeKind::Inside);
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(rect.shrink2(vec2(14.0, 4.0)))
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        child.multiply_opacity(t);
        if t < 0.99 {
            child.disable();
        }
        child.label(RichText::new(&label).size(13.5).color(pal.text));
        child.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if widgets::icon_button(ui, pal, Id::new("sel_delete"), Icon::Trash, tr("tb.delete_tip"), !ids.is_empty(), false).clicked() {
                self.actions.push(Action::Remove(ids.clone()));
            }
            let queues = self.queues.clone();
            let pad = widgets::menu_icon_pad(ui);
            let r = ui.menu_button(RichText::new(format!("{pad}{}", tr("menu.move"))).size(13.0), |ui| {
                for q in &queues {
                    if ui.button(q.display_name()).clicked() {
                        self.actions.push(Action::MoveToQueue(ids.clone(), q.id));
                        ui.close_menu();
                    }
                }
            });
            widgets::menu_icon(ui, &r.response, Icon::NavQueue, None);
            if widgets::icon_button(ui, pal, Id::new("sel_pause"), Icon::Pause, tr("tb.pause_tip"), can_pause, false).clicked() {
                self.actions.push(Action::Pause(ids.clone()));
            }
            if widgets::icon_button(ui, pal, Id::new("sel_resume"), Icon::Play, tr("tb.resume_tip"), can_resume, false).clicked() {
                self.actions.push(Action::Start(ids.clone()));
            }
        });
        if t < 1.0 {
            ui.ctx().request_repaint();
        }
    }

    fn header(&mut self, ui: &mut Ui, pal: &Palette, cols: &[Col], prefs: &[ColumnPref]) {
        let ctx = ui.ctx().clone();
        let (rect, bar) = ui.allocate_exact_size(vec2(ui.available_width(), HEADER_H), Sense::CLICK);
        ui.painter()
            .hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0f32, pal.border));
        // Right-click the header: show or hide columns, or reset the layout.
        bar.context_menu(|ui| self.column_menu(ui, prefs));
        let mut new_prefs: Option<Vec<ColumnPref>> = None;
        let mut released = false;
        let mut grips: Vec<(Rect, Col)> = Vec::new();
        for c in cols {
            let r = Rect::from_min_size(pos2(rect.left() + c.x, rect.top()), vec2(c.w, HEADER_H));
            let id = Id::new(("hdr", c.title));
            let movable = c.title != "col.name";
            // Drag a header to reorder it; click it to sort.
            let resp = ui.interact(r, id, if movable { Sense::CLICK | Sense::DRAG } else { Sense::CLICK });
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, tr(c.title)));
            resp.context_menu(|ui| self.column_menu(ui, prefs));
            if let (Some(key), true) = (c.key, resp.clicked()) {
                if self.sort.0 == key {
                    self.sort.1 = !self.sort.1;
                } else {
                    self.sort = (key, key == SortKey::Name);
                }
            }
            if movable && resp.dragged() {
                if let Some(px) = resp.interact_pointer_pos().map(|p| p.x - rect.left()) {
                    // Move this column to where the pointer is among the visible ones.
                    let mut order = new_prefs.clone().unwrap_or_else(|| prefs.to_vec());
                    let from = order.iter().position(|p| p.key == c.title);
                    let target = cols.iter().skip(1).find(|o| px >= o.x && px < o.x + o.w).map(|o| o.title);
                    if let (Some(from), Some(t)) = (from, target) {
                        if t != c.title {
                            if let Some(to) = order.iter().position(|p| p.key == t) {
                                let item = order.remove(from);
                                order.insert(to, item);
                                new_prefs = Some(order);
                            }
                        }
                    }
                }
                ctx.set_cursor_icon(CursorIcon::Grabbing);
            }
            released |= resp.drag_stopped();
            let hover = anim::bool_anim(&ctx, id.with("h"), resp.hovered() || resp.dragged(), 16.0);
            if resp.dragged() {
                ui.painter().rect_filled(r.shrink2(vec2(2.0, 4.0)), 6.0, fade(pal.row_hover, 1.4));
            }
            let Some(key) = c.key else {
                paint_text(ui.painter(), pos2(r.left() + 6.0, r.center().y), Align2::LEFT_CENTER, tr(c.title), 12.0, lerp_color(pal.text_faint, pal.text, hover), c.w);
                if movable {
                    grips.push((r, *c));
                }
                continue;
            };
            let active = self.sort.0 == key;
            let act = anim::bool_anim(&ctx, id.with("a"), active, 12.0);
            let col = lerp_color(pal.text_faint, pal.text, hover.max(act));
            let title_rect = paint_text(ui.painter(), pos2(r.left() + 6.0, r.center().y), Align2::LEFT_CENTER, tr(c.title), 12.0, col, c.w - 20.0);
            if act > 0.01 {
                // Sort arrow rotates between ascending and descending.
                let angle = anim::smooth(&ctx, id.with("ang"), if self.sort.1 { 0.0 } else { std::f32::consts::PI }, 12.0);
                let center = pos2(title_rect.right() + 9.0, r.center().y);
                let (s, c2) = angle.sin_cos();
                let rot = |p: egui::Vec2| center + vec2(p.x * c2 - p.y * s, p.x * s + p.y * c2);
                let pts = vec![rot(vec2(0.0, -3.5)), rot(vec2(4.0, 2.5)), rot(vec2(-4.0, 2.5))];
                ui.painter()
                    .add(Shape::convex_polygon(pts, fade(pal.accent, act), Stroke::NONE));
            }
            if movable {
                grips.push((r, *c));
            }
        }
        // Resize grips last, so they sit above the neighbouring header they overlap.
        for (r, c) in grips {
            released |= self.column_resize_handle(ui, pal, r, &c, prefs, &mut new_prefs);
        }
        if let Some(p) = new_prefs {
            self.col_override = Some(p);
        }
        if released {
            if let Some(p) = self.col_override.take() {
                let mut s = self.settings.clone();
                s.columns = p;
                self.engine.update_settings(s);
            }
        }
    }

    /// The grip on a column's right edge. Returns true when a resize ends.
    fn column_resize_handle(&mut self, ui: &mut Ui, pal: &Palette, r: Rect, c: &Col, prefs: &[ColumnPref], new_prefs: &mut Option<Vec<ColumnPref>>) -> bool {
        let grip = Rect::from_center_size(pos2(r.right(), r.center().y), vec2(8.0, HEADER_H));
        let resp = ui.interact(grip, Id::new(("hdr_resize", c.title)), Sense::DRAG);
        if resp.hovered() || resp.dragged() {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
            ui.painter().vline(r.right(), r.y_range().shrink(7.0), Stroke::new(2.0f32, fade(pal.accent, 0.8)));
        }
        if resp.dragged() {
            let dx = resp.drag_delta().x;
            let mut order = new_prefs.clone().or_else(|| self.col_override.clone()).unwrap_or_else(|| prefs.to_vec());
            if let Some(p) = order.iter_mut().find(|p| p.key == c.title) {
                p.width = (p.width + dx).clamp(56.0, 420.0);
            }
            *new_prefs = Some(order);
        }
        resp.drag_stopped()
    }

    /// Right-click menu of the list header.
    fn column_menu(&mut self, ui: &mut Ui, prefs: &[ColumnPref]) {
        ui.set_min_width(190.0);
        let mut changed = None;
        for (i, p) in prefs.iter().enumerate() {
            let mut on = p.visible;
            if ui.checkbox(&mut on, tr(COLUMN_DEFS.iter().find(|d| d.0 == p.key).map(|d| d.0).unwrap_or("col.name"))).changed() {
                let mut v = prefs.to_vec();
                v[i].visible = on;
                changed = Some(v);
            }
        }
        ui.separator();
        if ui.button(tr("col.reset")).clicked() {
            changed = Some(Vec::new());
            ui.close_menu();
        }
        if let Some(v) = changed {
            let mut s = self.settings.clone();
            s.columns = v;
            self.engine.update_settings(s);
        }
    }

    /// Drags finished files out of the window: the dragged row, plus the other selected
    /// finished rows when it is part of the selection.
    fn start_drag_out(&mut self, id: u64, cache: &RowCache) {
        let ids: Vec<u64> = if self.selected.contains(&id) { self.selected.iter().copied().collect() } else { vec![id] };
        let mut paths: Vec<std::path::PathBuf> = vec![];
        if let Some(r) = cache.row(id) {
            paths.push(r.rec.path());
        }
        for other in ids.into_iter().filter(|o| *o != id) {
            if let Some(r) = cache.row(other).filter(|r| r.rec.status == Status::Completed) {
                paths.push(r.rec.path());
            }
        }
        crate::win32::drag_files_out(&paths);
        // The drag's own input loop swallowed the mouse release; tell egui the button is up.
        crate::win32::post_mouse_release();
    }

    #[allow(clippy::too_many_arguments)]
    fn row(&mut self, ui: &mut Ui, pal: &Palette, row: &RowData, rect: Rect, cols: &[Col], now: f64, visible_ids: &[u64]) {
        let ctx = ui.ctx().clone();
        let id = Id::new(("row", row.id));
        self.row_rects.insert(row.id, rect);
        // Rows can be dragged onto a queue in the sidebar; finished ones also out of the window,
        // as files, once the pointer leaves it.
        let finished = row.rec.status == Status::Completed;
        let resp = ui.interact(rect, id, Sense::CLICK | Sense::DRAG);
        // Read out as "name, status, 45%" (built only when a screen reader asks).
        let is_selected = self.selected.contains(&row.id);
        resp.widget_info(|| {
            let pct = row.progress().map(|p| format!(", {:.0}%", p * 100.0)).unwrap_or_default();
            egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, is_selected, format!("{}, {}{pct}", row.rec.file_name, row.status_label(&self.queues)))
        });
        if resp.drag_started() {
            let ids: Vec<u64> = if self.selected.contains(&row.id) { self.selected.iter().copied().collect() } else { vec![row.id] };
            crate::perf::note(&format!("row drag: started with {} rows", ids.len()));
            self.row_drag = Some((ids, row.id));
        }
        let _ = finished;
        let compact = self.settings.compact_rows;
        let seen = self.seen.get(&row.id).copied().unwrap_or(0.0);
        let appear = anim::ease_out_cubic(anim::progress(now, seen, 0.5));
        if appear < 1.0 {
            anim::request_frame(&ctx);
        }
        let rem = self.removal_t(row.id, now);
        let alpha = appear * (1.0 - rem);
        let selected = self.selected.contains(&row.id);
        let hovered = ui.rect_contains_pointer(rect);
        let hover = anim::bool_anim(&ctx, id.with("h"), hovered, 18.0);
        // Hover actions (drawn after the columns) cover the status column, which fades out.
        let act = anim::bool_anim(&ctx, id.with("act"), hovered && rem == 0.0 && appear >= 1.0, 20.0);
        let sel = anim::bool_anim(&ctx, id.with("s"), selected, 14.0);

        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        let r = rect
            .shrink2(vec2(4.0, 2.0))
            .translate(vec2((1.0 - appear) * 40.0 - rem * 24.0, 0.0));
        let bg = lerp_color(fade(pal.row_hover, hover), pal.row_sel, sel);
        painter.rect_filled(r, 10.0, fade(bg, alpha));
        if sel > 0.01 {
            let bar = Rect::from_center_size(pos2(r.left() + 2.5, r.center().y), vec2(3.0, (r.height() - 18.0) * sel));
            painter.rect_filled(bar, 2.0, fade(pal.accent, alpha * sel));
        }
        // The keyboard cursor's row gets a focus outline while navigating by keyboard.
        if widgets::keyboard_nav() && self.cursor == Some(row.id) {
            painter.rect_stroke(r, 10.0, Stroke::new(2.0f32, fade(pal.accent, alpha)), StrokeKind::Inside);
        }

        let cy = r.center().y;
        let text = fade(pal.text, alpha);
        let dim = fade(pal.text_dim, alpha);
        let faint = fade(pal.text_faint, alpha);
        let x = |c: &Col| r.left() + c.x;
        let at = |c: &Col, dy: f32| pos2(r.left() + c.x + 6.0, cy + dy);

        for c in cols {
            // Each cell stays inside its column, and fades with it while the column folds.
            let painter = {
                let cell = Rect::from_min_max(pos2(r.left() + c.x, r.top()), pos2(r.left() + c.x + c.w, r.bottom()));
                let mut p = painter.with_clip_rect(cell.intersect(painter.clip_rect()));
                p.multiply_opacity(c.vis);
                p
            };
            match c.title {
                "col.name" => {
                    let cat = row.category;
                    let ccol = theme::category_color(cat);
                    let ic = pos2(x(c) + 18.0, cy);
                    let grow = 1.0 + hover * 0.06;
                    // Finished files show Windows' own icon for them; the rest their category.
                    let own = (row.rec.status == Status::Completed).then(|| self.file_icons.get(&row.rec)).flatten();
                    match own {
                        Some(tex) => {
                            let s = if compact { 22.0 } else { 30.0 } * grow;
                            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                            painter.image(tex, Rect::from_center_size(ic, vec2(s, s)), uv, egui::Color32::WHITE.gamma_multiply(alpha));
                        }
                        None => widgets::icon_disc(&painter, ic, if compact { 12.0 } else { 16.0 } * grow, cat.icon(), ccol, alpha),
                    }
                    let tx = x(c) + 44.0;
                    if compact {
                        // One line: the name (a failure shows in the status column).
                        let nr = widgets::paint_text_marked(&painter, pos2(tx, cy), Align2::LEFT_CENTER, &row.rec.file_name, 13.5, text, c.w - 66.0, &self.search, fade(pal.accent, alpha));
                        let st = widgets::appear_t(&ctx, Id::new(("ck_stamp", row.id)), row.rec.checksum_ok, now);
                        if let (Status::Completed, Some(ok)) = (&row.rec.status, row.rec.checksum_ok) {
                            let col = fade(if ok { pal.success } else { pal.danger }, alpha);
                            let (scale, dx) = stamp(st, ok);
                            let at = pos2(nr.right() + 10.0 + dx, cy + 0.5);
                            stamp_ring(&painter, at, st, ok, col);
                            widgets::paint_mark(&painter, at, 9.0 * scale, ok, col);
                        }
                        continue;
                    }
                    widgets::paint_text_marked(&painter, pos2(tx, cy - 9.0), Align2::LEFT_CENTER, &row.rec.file_name, 14.0, text, c.w - 52.0, &self.search, fade(pal.accent, alpha));
                    let (sub, sub_col) = match &row.rec.status {
                        // Waiting for its automatic retry: when, then why it failed.
                        Status::Failed(e) if row.retry_at.is_some() => {
                            let left = row.retry_at.unwrap_or(0) - util::now_unix();
                            let mins = ((left + 59) / 60).max(1);
                            // Redrawn when the minute changes, not every frame.
                            ui.ctx().request_repaint_after(std::time::Duration::from_secs(((left - 1).rem_euclid(60) + 1) as u64));
                            (format!("{} · {}", trf("list.retry_in", &[("n", &mins)]), widgets::friendly_error(e)), fade(pal.warning, alpha))
                        }
                        Status::Failed(e) => (widgets::friendly_error(e), fade(pal.danger, alpha)),
                        Status::Completed if row.rec.checksum_ok == Some(false) => (tr("list.ck_bad").to_string(), fade(pal.danger, alpha)),
                        _ => (row.host.clone(), faint),
                    };
                    let st = widgets::appear_t(&ctx, Id::new(("ck_stamp", row.id)), row.rec.checksum_ok, now);
                    let shake = if row.rec.status == Status::Completed && row.rec.checksum_ok == Some(false) { stamp(st, false).1 } else { 0.0 };
                    let sr = paint_text(&painter, pos2(tx + shake, cy + 10.0), Align2::LEFT_CENTER, &sub, 11.5, sub_col, c.w - 52.0);
                    // A verified download says so after its host.
                    if row.rec.status == Status::Completed && row.rec.checksum_ok == Some(true) {
                        if let Some(h) = &row.rec.checksum {
                            let green = fade(pal.success, alpha);
                            let dot = paint_text(&painter, pos2(sr.right() + 6.0, cy + 10.0), Align2::LEFT_CENTER, "·", 11.5, faint, 10.0);
                            let mx = dot.right() + 11.0;
                            let room = c.w - 52.0 - (mx + 8.0 - tx);
                            if room > 30.0 {
                                let (scale, _) = stamp(st, true);
                                stamp_ring(&painter, pos2(mx, cy + 10.5), st, true, green);
                                widgets::paint_mark(&painter, pos2(mx, cy + 10.5), 8.5 * scale, true, green);
                                let label = trf("list.ck_ok", &[("algo", &crate::checksum::algo_name(h))]);
                                paint_text(&painter, pos2(mx + 8.0, cy + 10.0), Align2::LEFT_CENTER, &label, 11.5, green, room);
                            }
                        }
                    }
                }
                "col.size" => {
                    let dl = row.downloaded;
                    match row.rec.total_size {
                        Some(t) if compact => {
                            paint_text(&painter, at(c, 0.0), Align2::LEFT_CENTER, &util::format_size(t), 13.0, text, c.w - 8.0);
                        }
                        Some(t) => {
                            let two = row.rec.status != Status::Completed && dl > 0;
                            let dy = anim::smooth(&ctx, id.with("size_dy"), if two { -8.0 } else { 0.0 }, 12.0);
                            paint_text(&painter, at(c, dy), Align2::LEFT_CENTER, &util::format_size(t), 13.0, text, c.w - 8.0);
                            if two {
                                // Eases between engine updates instead of jumping every half second.
                                let shown = anim::smooth_live(&ctx, id.with("dl"), dl as f32, 5.0).max(0.0) as u64;
                                paint_text(&painter, at(c, 10.0), Align2::LEFT_CENTER, &trf("list.done", &[("size", &util::format_size(shown))]), 11.0, faint, c.w - 8.0);
                            }
                        }
                        None if dl > 0 => {
                            paint_text(&painter, at(c, 0.0), Align2::LEFT_CENTER, &util::format_size(dl), 13.0, text, c.w - 8.0);
                        }
                        None => {
                            paint_text(&painter, at(c, 0.0), Align2::LEFT_CENTER, tr("list.unknown"), 13.0, faint, c.w - 8.0);
                        }
                    }
                }
                "col.progress" => {
                    let bar_w = c.w - 66.0;
                    let bar = Rect::from_min_size(pos2(x(c) + 6.0, cy - 3.0), vec2(bar_w, 6.0));
                    let scol = anim::smooth_color(&ctx, id.with("pc"), status_color(pal, row), 8.0);
                    widgets::paint_progress(&painter, &ctx, id.with("p"), bar, row.progress(), scol, pal.track, row.running, now, alpha);
                    let pct = row
                        .progress()
                        .map(|p| format!("{:.0}%", anim::smooth_live(&ctx, id.with("pct"), p * 100.0, 5.0).floor()))
                        .unwrap_or_else(|| "—".into());
                    paint_text(&painter, pos2(x(c) + c.w - 14.0, cy), Align2::RIGHT_CENTER, &pct, 12.5, dim, 50.0);
                }
                "col.speed" => {
                    let (s, col) = if row.running && row.speed > 0.0 {
                        (util::format_speed(anim::smooth_live(&ctx, id.with("spd"), row.speed as f32, 4.0) as f64), text)
                    } else {
                        ("—".to_string(), faint)
                    };
                    paint_text(&painter, at(c, 0.0), Align2::LEFT_CENTER, &s, 14.0, col, c.w - 8.0);
                }
                "col.eta" => {
                    let s = row.eta().map(util::format_eta).unwrap_or_else(|| "—".into());
                    paint_text(&painter, at(c, 0.0), Align2::LEFT_CENTER, &s, 13.0, if row.eta().is_some() { text } else { faint }, c.w - 8.0);
                }
                "col.status" => {
                    let scol = anim::smooth_color(&ctx, id.with("sc"), status_color(pal, row), 8.0);
                    let pulse = (row.rec.status == Status::Downloading && anim::enabled())
                        .then(|| ((now * 0.9 + row.id as f64 * 0.13) % 1.0) as f32);
                    widgets::paint_badge(&painter, pos2(x(c) + 4.0, cy), &row.status_label(&self.queues), scol, alpha * (1.0 - act), pulse);
                }
                "col.added" => {
                    let s = chrono::DateTime::from_timestamp(row.rec.added_at, 0)
                        .map(|d| d.with_timezone(&chrono::Local).format(if crate::i18n::current() == crate::i18n::Language::En { "%b %d, %H:%M" } else { "%Y-%m-%d %H:%M" }).to_string())
                        .unwrap_or_default();
                    paint_text(&painter, at(c, 0.0), Align2::LEFT_CENTER, &s, 12.5, dim, c.w - 8.0);
                }
                _ => {}
            }
        }

        // Quick actions on hover: pause/resume (or open), show in folder, remove from list.
        if act > 0.01 {
            let mut buttons: Vec<(Icon, &str, Action, f32)> = Vec::new();
            // Pause and resume share one button whose icon morphs between ▶ and ❚❚.
            let pp = anim::bool_anim(&ctx, id.with("pp"), row.running, 11.0);
            if row.rec.status == Status::Completed {
                buttons.push((Icon::OpenFile, tr("menu.open"), Action::OpenFile(row.id), 0.0));
            } else if row.running {
                buttons.push((Icon::PlayPause, tr("menu.pause"), Action::Pause(vec![row.id]), pp));
            } else {
                let tip = tr(if row.is_failed() { "menu.retry" } else { "menu.resume" });
                buttons.push((Icon::PlayPause, tip, Action::Start(vec![row.id]), pp));
            }
            buttons.push((Icon::Folder, tr("menu.folder"), Action::OpenFolder(row.id), 0.0));
            buttons.push((Icon::Remove, tr("menu.remove"), Action::Remove(vec![row.id]), 0.0));
            let (size, gap) = (if compact { 26.0 } else { 30.0 }, 2.0);
            let inner = buttons.len() as f32 * size + (buttons.len() - 1) as f32 * gap;
            let right = r.right() - 10.0;
            let pad = if compact { 3.0 } else { 4.0 };
            let pill = Rect::from_min_max(pos2(right - inner - 5.0, cy - size / 2.0 - pad), pos2(right + 5.0, cy + size / 2.0 + pad))
                .translate(vec2((1.0 - act) * 10.0, 0.0));
            let a = act * alpha;
            // Under the pill, a fade to the row's own background hides whichever column is there.
            let row_bg = over(fade(bg, alpha), pal.bg);
            let solid = Rect::from_min_max(pos2(pill.left() - 4.0, r.top()), r.max);
            let ramp = Rect::from_min_max(pos2(solid.left() - 32.0, r.top()), pos2(solid.left(), r.bottom()));
            let mut mesh = egui::Mesh::default();
            let (clear, full) = (fade(row_bg, 0.0), fade(row_bg, act));
            mesh.colored_vertex(ramp.left_top(), clear);
            mesh.colored_vertex(ramp.right_top(), full);
            mesh.colored_vertex(ramp.right_bottom(), full);
            mesh.colored_vertex(ramp.left_bottom(), clear);
            mesh.add_triangle(0, 1, 2);
            mesh.add_triangle(0, 2, 3);
            painter.add(Shape::mesh(mesh));
            painter.rect_filled(solid, egui::CornerRadius { nw: 0, sw: 0, ne: 10, se: 10 }, full);
            painter.rect_filled(pill.translate(vec2(0.0, 2.0)), 11.0, fade(pal.shadow, 0.3 * a));
            painter.rect_filled(pill, 11.0, fade(pal.surface2, a));
            painter.rect_stroke(pill, 11.0, Stroke::new(1.0f32, fade(pal.border, a)), StrokeKind::Inside);
            for (k, (icon, tip, action, on)) in buttons.into_iter().enumerate() {
                let br = Rect::from_min_size(pos2(pill.left() + 5.0 + k as f32 * (size + gap), cy - size / 2.0), vec2(size, size));
                let bid = id.with(("quick", k));
                let b = ui.interact(br, bid, Sense::CLICK);
                b.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, tip));
                let bh = anim::bool_anim(&ctx, bid.with("h"), b.hovered(), 20.0);
                if bh > 0.01 {
                    painter.rect_filled(br, 8.0, fade(pal.accent_soft, bh * a));
                }
                widgets::paint_icon_anim(&painter, br.center(), 15.0, icon, fade(lerp_color(pal.text_dim, pal.text, bh), a), bh, on);
                if act > 0.5 {
                    let b = b.on_hover_text(tip).on_hover_cursor(CursorIcon::PointingHand);
                    if b.clicked() {
                        self.actions.push(action);
                    }
                }
            }
        }

        if resp.clicked() {
            let m = ctx.input(|i| i.modifiers);
            self.click_row(row.id, m, visible_ids);
        }
        if resp.double_clicked() {
            self.actions.push(if row.rec.status == Status::Completed {
                Action::OpenFile(row.id)
            } else if row.running {
                Action::Pause(vec![row.id])
            } else {
                Action::Start(vec![row.id])
            });
        }
        if resp.secondary_clicked() && !selected {
            self.selected = [row.id].into_iter().collect();
            self.anchor = Some(row.id);
        }
        resp.context_menu(|ui| self.row_menu(ui, row));
    }

    fn click_row(&mut self, id: u64, m: Modifiers, visible: &[u64]) {
        if m.shift {
            if let Some(a) = self.anchor {
                if let (Some(ia), Some(ib)) = (
                    visible.iter().position(|x| *x == a),
                    visible.iter().position(|x| *x == id),
                ) {
                    if !m.command {
                        self.selected.clear();
                    }
                    let (lo, hi) = (ia.min(ib), ia.max(ib));
                    self.selected.extend(visible[lo..=hi].iter().copied());
                    self.cursor = Some(id);
                    return;
                }
            }
        }
        if m.command {
            if !self.selected.remove(&id) {
                self.selected.insert(id);
            }
        } else {
            self.selected = [id].into_iter().collect();
        }
        self.anchor = Some(id);
        self.cursor = Some(id);
    }

    /// A newly added row slides in from the left over a highlight that fades (plays once).
    fn arrival(&mut self, ui: &Ui, pal: &Palette, id: u64, rect: Rect, now: f64) -> Rect {
        let Some(&t0) = self.arrived.get(&id) else { return rect };
        // Still flying in from the New download dialog: keep the slot empty (the card lands
        // here), and tell the card where that is.
        if now < t0 && anim::enabled() {
            self.launch_targets.insert(id, rect);
            ui.ctx().request_repaint();
            return rect.translate(vec2(0.0, 100_000.0));
        }
        self.launch_targets.remove(&id);
        let t = ((now - t0) / 0.9) as f32;
        if !anim::enabled() || !(0.0..1.0).contains(&t) {
            return rect;
        }
        let e = anim::ease_out_cubic(t);
        ui.painter().rect_filled(rect.shrink2(vec2(2.0, 1.0)), 8.0, fade(pal.accent_soft, 1.4 * (1.0 - t)));
        ui.ctx().request_repaint();
        rect.translate(vec2(-28.0 * (1.0 - e), 0.0))
    }

    /// A download that just finished: a soft green sweep crosses its row and a check pops onto
    /// its icon, then both fade (plays once).
    fn finish_flourish(&mut self, ui: &Ui, pal: &Palette, id: u64, rect: Rect, now: f64) {
        if self.celebrate_ids.remove(&id) {
            self.burst(pos2(rect.left() + 42.0, rect.center().y), now);
        }
        let Some(&t0) = self.finished_at.get(&id) else { return };
        let t = ((now - t0) / 1.3) as f32;
        if !anim::enabled() || !(0.0..1.0).contains(&t) {
            return;
        }
        let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        let x = rect.left() - 140.0 + (rect.width() + 280.0) * anim::ease_in_out(t);
        soft_band(&p, Rect::from_min_max(pos2(x - 140.0, rect.top()), pos2(x + 140.0, rect.bottom())), fade(pal.success, 0.22 * (1.0 - t)));
        // The check: overshoots as it pops in, settles, fades at the end.
        let grow = (t / 0.22).min(1.0);
        let scale = if grow < 1.0 { 1.25 * anim::ease_out_cubic(grow) } else { 1.0 + 0.25 * (1.0 - ((t - 0.22) / 0.12).min(1.0)) };
        let a = if t > 0.7 { (1.0 - t) / 0.3 } else { 1.0 };
        let c = pos2(rect.left() + 42.0, rect.center().y + 9.0);
        let r = 7.0 * scale;
        p.circle_filled(c, r + 1.5, fade(pal.surface, a));
        p.circle_filled(c, r, fade(pal.success, a));
        let k = r / 7.0;
        p.add(egui::Shape::line(
            vec![c + vec2(-3.2, 0.2) * k, c + vec2(-0.9, 2.5) * k, c + vec2(3.4, -2.4) * k],
            Stroke::new(1.6f32, fade(egui::Color32::WHITE, a)),
        ));
        ui.ctx().request_repaint();
    }

    fn row_menu(&mut self, ui: &mut Ui, row: &RowData) {
        let ids: Vec<u64> = if self.selected.contains(&row.id) {
            self.selected.iter().copied().collect()
        } else {
            vec![row.id]
        };
        let completed = row.rec.status == Status::Completed;
        let running = row.running;
        ui.set_min_width(250.0);
        // Items that will apply later (Open file while downloading) keep their place and grey out,
        // with their shortcut on the right, so the menu reads much the same every time. Items
        // that can never apply to this download are left out: Resume and Refresh link on a
        // finished file, the checksum items when it has no checksum.
        // Each item's icon is drawn (not an emoji), in room left before its label.
        let pad = widgets::menu_icon_pad(ui);
        let item = |ui: &mut Ui, enabled: bool, icon: Icon, label: &str, keys: &str| -> bool {
            let mut b = egui::Button::new(format!("{pad}{label}"));
            if !keys.is_empty() {
                b = b.shortcut_text(keys);
            }
            let r = ui.add_enabled(enabled, b);
            widgets::menu_icon(ui, &r, icon, None);
            r.clicked()
        };
        if item(ui, completed, Icon::OpenFile, tr("menu.open"), "Enter") {
            self.actions.push(Action::OpenFile(row.id));
            ui.close_menu();
        }
        if item(ui, true, Icon::Folder, tr("menu.folder"), "") {
            self.actions.push(Action::OpenFolder(row.id));
            ui.close_menu();
        }
        if item(ui, true, Icon::CatDocument, tr("menu.log"), "") {
            self.actions.push(Action::ShowLog(row.id));
            ui.close_menu();
        }
        ui.separator();
        if running {
            if item(ui, true, Icon::Pause, tr("menu.pause"), "Space") {
                self.actions.push(Action::Pause(ids.clone()));
                ui.close_menu();
            }
        } else if !completed && item(ui, true, Icon::Play, tr(if row.is_failed() { "menu.retry" } else { "menu.resume" }), "Space") {
            self.actions.push(Action::Start(ids.clone()));
            ui.close_menu();
        }
        if !completed && item(ui, !running, Icon::Edit, tr("menu.refresh"), "") {
            self.actions.push(Action::RefreshLink(row.id));
            ui.close_menu();
        }
        if item(ui, !running, Icon::Refresh, tr("menu.again"), "") {
            self.actions.push(Action::Restart(ids.clone()));
            ui.close_menu();
        }
        ui.separator();
        let queues = self.queues.clone();
        let r = ui.menu_button(format!("{pad}{}", tr("menu.move")), |ui| {
            for q in &queues {
                let current = row.rec.queue_id == Some(q.id);
                if ui.selectable_label(current, q.display_name()).clicked() {
                    self.actions.push(Action::MoveToQueue(ids.clone(), q.id));
                    ui.close_menu();
                }
            }
        });
        widgets::menu_icon(ui, &r.response, Icon::NavQueue, None);
        // Speed limit for these downloads (KB/s).
        let current = row.rec.speed_limit_kbps;
        let r = ui.menu_button(format!("{pad}{}", tr("menu.limit")), |ui| {
            let presets: [(u64, String); 7] = [
                (0, tr("menu.limit_none").to_string()),
                (256, "256 KB/s".into()),
                (512, "512 KB/s".into()),
                (1024, "1 MB/s".into()),
                (2 * 1024, "2 MB/s".into()),
                (5 * 1024, "5 MB/s".into()),
                (10 * 1024, "10 MB/s".into()),
            ];
            for (kbps, label) in presets {
                if ui.selectable_label(current == kbps, label).clicked() {
                    self.engine.set_speed_limit(&ids, kbps);
                    ui.close_menu();
                }
            }
        });
        widgets::menu_icon(ui, &r.response, Icon::Gauge, None);
        if item(ui, true, Icon::Link, tr("menu.copy"), "Ctrl+C") {
            self.actions.push(Action::CopyLink(ids.clone()));
            ui.close_menu();
        }
        let has_ck = row.rec.checksum.is_some();
        if has_ck && item(ui, completed && !row.rec.checksum_checking, Icon::NavDone, tr("menu.check_again"), "") {
            self.actions.push(Action::CheckAgain(row.id));
            ui.close_menu();
        }
        if has_ck && item(ui, true, Icon::Hash, tr("menu.copy_checksum"), "") {
            self.actions.push(Action::CopyChecksum(row.id));
            ui.close_menu();
        }
        ui.separator();
        if item(ui, true, Icon::Remove, tr("menu.remove"), "Del") {
            self.actions.push(Action::Remove(ids.clone()));
            ui.close_menu();
        }
        let danger = ui.visuals().error_fg_color;
        let delete = egui::Button::new(egui::RichText::new(format!("{pad}{}", tr("menu.delete"))).color(danger)).shortcut_text("Shift+Del");
        let dr = ui.add(delete);
        widgets::menu_icon(ui, &dr, Icon::Trash, Some(danger));
        if dr.clicked() {
            self.actions.push(Action::AskDelete(ids, true));
            ui.close_menu();
        }
        ui.separator();
        if item(ui, true, Icon::Keyboard, tr("keys.title"), "F1") {
            self.actions.push(Action::ShowShortcuts);
            ui.close_menu();
        }
    }

    /// First run, while the list is empty: a short, optional setup checklist.
    fn onboarding(&mut self, ui: &mut Ui, pal: &Palette, now: f64) {
        let area = ui.available_rect_before_wrap();
        let card = Rect::from_center_size(area.center(), vec2(540.0f32.min(area.width() - 32.0), 404.0));
        let painter = ui.painter().clone();
        painter.rect_filled(card.translate(vec2(0.0, 6.0)), 18.0, fade(pal.shadow, 0.35));
        painter.rect_filled(card, 16.0, pal.surface);
        painter.rect_stroke(card, 16.0, Stroke::new(1.0f32, pal.border), StrokeKind::Inside);
        let t = if anim::enabled() { now } else { 0.0 };
        widgets::paint_logo(&painter, Rect::from_center_size(pos2(card.center().x, card.top() + 50.0), vec2(52.0, 52.0)), t, 0.0);
        painter.text(pos2(card.center().x, card.top() + 96.0), Align2::CENTER_CENTER, tr("ob.title"), FontId::proportional(20.0), pal.text);
        painter.text(pos2(card.center().x, card.top() + 122.0), Align2::CENTER_CENTER, tr("ob.sub"), FontId::proportional(14.0), pal.text_dim);

        let ext = self.engine.extension_seen();
        let mut s = self.settings.clone();
        let mut changed = false;
        let (rows_top, row_h) = (card.top() + 148.0, 62.0);
        for k in 0..3 {
            let r = Rect::from_min_size(pos2(card.left() + 20.0, rows_top + k as f32 * row_h), vec2(card.width() - 40.0, row_h - 8.0));
            painter.rect_filled(r, 10.0, pal.surface2);
            let done = match k {
                0 => ext,
                1 => false,
                _ => s.start_with_windows,
            };
            let mc = pos2(r.left() + 24.0, r.center().y);
            widgets::dot(&painter, mc, 12.0, if done { fade(pal.success, 0.2) } else { pal.accent_soft });
            let mark = if done { "✔".to_string() } else { (k + 1).to_string() };
            painter.text(mc, Align2::CENTER_CENTER, mark, FontId::proportional(12.0), if done { pal.success } else { pal.accent });
            let (title, sub) = match k {
                0 => (tr("ob.ext"), tr("ob.ext_sub").to_string()),
                1 => (tr("ob.folder"), s.download_dir.display().to_string()),
                _ => (tr("set.startup"), tr("ob.startup_sub").to_string()),
            };
            // Room for the row's control: a button, or just a toggle.
            let ctl_w = match k {
                0 if ext => 90.0,
                0 => 150.0,
                1 => 110.0,
                _ => 64.0,
            };
            let (tx, text_w) = (r.left() + 48.0, r.width() - 48.0 - ctl_w - 12.0);
            paint_text(&painter, pos2(tx, r.center().y - 9.0), Align2::LEFT_CENTER, title, 14.0, pal.text, text_w);
            paint_text(&painter, pos2(tx, r.center().y + 10.0), Align2::LEFT_CENTER, &sub, 12.0, pal.text_dim, text_w);
            let ctl = Rect::from_min_max(pos2(r.right() - 12.0 - ctl_w, r.top()), pos2(r.right() - 12.0, r.bottom()));
            ui.scope_builder(egui::UiBuilder::new().max_rect(ctl).layout(egui::Layout::right_to_left(egui::Align::Center)), |ui| match k {
                0 if ext => {
                    ui.label(RichText::new(tr("ob.ext_ok")).size(12.0).color(pal.success));
                }
                0 => {
                    if widgets::button(ui, pal, tr("ob.ext_get"), Kind::Secondary, true).clicked() {
                        let _ = open::that(EXTENSION_URL);
                    }
                }
                1 => {
                    if widgets::button(ui, pal, tr("add.browse"), Kind::Secondary, true).clicked() {
                        if let Some(p) = rfd::FileDialog::new().set_directory(&s.download_dir).pick_folder() {
                            s.download_dir = p;
                            changed = true;
                        }
                    }
                }
                _ => {
                    if widgets::toggle(ui, pal, &mut s.start_with_windows).changed() {
                        changed = true;
                    }
                }
            });
        }
        let fy = rows_top + 3.0 * row_h + 18.0;
        let footer = Rect::from_min_max(pos2(card.left() + 20.0, fy), pos2(card.right() - 20.0, fy + 36.0));
        ui.scope_builder(egui::UiBuilder::new().max_rect(footer).layout(egui::Layout::right_to_left(egui::Align::Center)), |ui| {
            if widgets::icon_text_button(ui, pal, Icon::Plus, tr("ob.add"), Kind::Primary, true).clicked() {
                self.actions.push(Action::OpenAdd);
            }
            if widgets::button(ui, pal, tr("ob.skip"), Kind::Ghost, true).clicked() {
                s.onboarding_done = true;
                changed = true;
            }
        });
        if changed {
            self.engine.update_settings(s);
        }
    }

    fn empty_state(&mut self, ui: &mut Ui, pal: &Palette, now: f64) {
        if !self.settings.onboarding_done && self.filter == Filter::All && self.search.is_empty() {
            self.onboarding(ui, pal, now);
            return;
        }
        let rect = ui.available_rect_before_wrap();
        let ctx = ui.ctx().clone();
        let c = rect.center() - vec2(0.0, 50.0);
        let painter = ui.painter();
        let anim_on = anim::enabled();
        let t = if anim_on { now } else { 0.0 };
        for k in 0..2 {
            let ph = ((t * 0.55 + k as f64 * 0.5) % 1.0) as f32;
            if anim_on {
                widgets::dot_stroke(painter, c, 40.0 + ph * 46.0, Stroke::new(2.0f32, fade(pal.accent, 0.35 * (1.0 - ph))));
            }
        }
        let bob = (t * 2.2).sin() as f32 * 4.0;
        let logo = Rect::from_center_size(c + vec2(0.0, bob), vec2(76.0, 76.0));
        widgets::paint_logo(painter, logo, t, 0.0);
        // Each view says what would be there, and offers the one useful next step.
        let searching = !self.search.trim().is_empty();
        let (title, sub): (String, &str) = if searching {
            (trf("empty.search", &[("q", &self.search.trim())]), tr("empty.no_match_sub"))
        } else {
            match self.filter {
                Filter::All => (tr("empty.none").into(), tr("empty.none_sub")),
                Filter::Active => (tr("empty.active").into(), tr("empty.active_sub")),
                Filter::Completed => (tr("empty.done").into(), tr("empty.done_sub")),
                Filter::Unfinished => (tr("empty.unfinished").into(), tr("empty.unfinished_sub")),
                Filter::Category(cat) => (trf("empty.category", &[("cat", &cat.label())]), tr("empty.category_sub")),
                Filter::Queue(_) => (tr("empty.queue").into(), tr("empty.queue_sub")),
            }
        };
        let wrap = rect.width() - 48.0;
        widgets::paint_text(painter, c + vec2(0.0, 72.0), Align2::CENTER_CENTER, &title, 20.0, pal.text, wrap);
        widgets::paint_text(painter, c + vec2(0.0, 100.0), Align2::CENTER_CENTER, sub, 14.0, pal.text_dim, wrap);
        let btn = Rect::from_center_size(c + vec2(0.0, 144.0), vec2(360.0, 36.0));
        let clicked = ui
            .scope_builder(egui::UiBuilder::new().max_rect(btn).layout(egui::Layout::top_down(egui::Align::Center)), |ui| {
                if searching {
                    widgets::button(ui, pal, tr("empty.clear_search"), Kind::Secondary, true).clicked()
                } else {
                    widgets::icon_text_button(ui, pal, Icon::Plus, tr("empty.add"), Kind::Primary, true).clicked()
                }
            })
            .inner;
        if clicked {
            if searching {
                self.search.clear();
            } else {
                self.actions.push(Action::OpenAdd);
            }
        }
        if anim_on && anim::awake() {
            // 30 fps is plenty for this gentle loop and keeps an empty, idle app cheap.
            // (anim::request_after compensates egui's shortening; a plain 33 ms request ran
            // at about 60 fps.)
            anim::request_after(&ctx, 1.0 / 30.0);
        }
        let _: Pos2 = c;
    }
}

/// `top` drawn over `bottom` (both premultiplied), as one opaque-equivalent colour.
fn over(top: egui::Color32, bottom: egui::Color32) -> egui::Color32 {
    let k = 1.0 - top.a() as f32 / 255.0;
    let ch = |t: u8, b: u8| (t as f32 + b as f32 * k).round().min(255.0) as u8;
    egui::Color32::from_rgba_premultiplied(ch(top.r(), bottom.r()), ch(top.g(), bottom.g()), ch(top.b(), bottom.b()), ch(top.a(), bottom.a()))
}

/// A horizontal band of `color` that fades out towards both ends.
fn soft_band(p: &egui::Painter, r: Rect, color: egui::Color32) {
    let clear = egui::Color32::TRANSPARENT;
    let mut mesh = egui::Mesh::default();
    for (i, (x, c)) in [(r.left(), clear), (r.center().x, color), (r.right(), clear)].into_iter().enumerate() {
        mesh.colored_vertex(pos2(x, r.top()), c);
        mesh.colored_vertex(pos2(x, r.bottom()), c);
        if i > 0 {
            let k = (i * 2) as u32;
            mesh.add_triangle(k - 2, k - 1, k);
            mesh.add_triangle(k - 1, k + 1, k);
        }
    }
    p.add(egui::Shape::mesh(mesh));
}

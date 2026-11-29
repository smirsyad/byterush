use super::anim::{self, fade, lerp_color};
use super::app::{status_color, Action, App, Filter, RowCache, RowData, SortKey};
use super::theme::{self, Palette};
use super::widgets::{self, paint_text, Icon, Kind};
use crate::i18n::{tr, trf};
use crate::model::Status;
use crate::util;
use egui::{
    pos2, vec2, Align2, CursorIcon, FontId, Id, Modifiers, Pos2, Rect, ScrollArea, Sense, Shape, Stroke,
    StrokeKind, Ui,
};

const ROW_H: f32 = 52.0;
const HEADER_H: f32 = 30.0;

#[derive(Clone, Copy)]
pub(crate) struct Col {
    pub key: Option<SortKey>,
    pub title: &'static str,
    pub x: f32,
    pub w: f32,
}

fn columns(width: f32) -> Vec<Col> {
    let fixed: [(Option<SortKey>, &str, f32); 6] = [
        (Some(SortKey::Size), "col.size", 108.0),
        (Some(SortKey::Progress), "col.progress", 180.0),
        (Some(SortKey::Speed), "col.speed", 96.0),
        (None, "col.eta", 82.0),
        (Some(SortKey::Status), "col.status", 122.0),
        (Some(SortKey::Added), "col.added", 112.0),
    ];
    let show_added = width > 1000.0;
    let fixed_sum: f32 = fixed
        .iter()
        .filter(|c| show_added || c.1 != "col.added")
        .map(|c| c.2)
        .sum();
    let name_w = (width - fixed_sum - 30.0).max(170.0);
    let mut cols = vec![Col { key: Some(SortKey::Name), title: "col.name", x: 16.0, w: name_w }];
    let mut x = 16.0 + name_w;
    for (key, title, w) in fixed {
        if !show_added && title == "col.added" {
            continue;
        }
        cols.push(Col { key, title, x, w });
        x += w;
    }
    cols
}

impl App {
    pub(crate) fn list(&mut self, ui: &mut Ui, pal: &Palette, cache: &RowCache) {
        let ctx = ui.ctx().clone();
        let now = ctx.input(|i| i.time);
        let cols = columns(ui.available_width());
        self.header(ui, pal, &cols);

        let n = cache.visible.len();
        if n == 0 {
            self.empty_state(ui, pal, now);
            return;
        }

        ScrollArea::vertical()
            .drag_to_scroll(false)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let width = ui.available_width();
                // Rows only shrink while a removal animates; otherwise every row is ROW_H tall and
                // the on-screen range can be computed directly instead of walking the whole list.
                let heights: Option<Vec<f32>> = (!self.removing.is_empty()).then(|| {
                    cache.visible.iter().map(|&i| ROW_H * (1.0 - self.removal_t(cache.rows[i].id, now))).collect()
                });
                let total = heights.as_ref().map_or(n as f32 * ROW_H, |h| h.iter().sum()) + 12.0;
                let (area, bg) = ui.allocate_exact_size(vec2(width, total), Sense::CLICK);
                if bg.clicked() {
                    self.selected.clear();
                }
                if let Some(target) = self.scroll_to.take() {
                    if let Some(k) = cache.visible_ids.iter().position(|id| *id == target) {
                        let row = Rect::from_min_size(area.min + vec2(0.0, k as f32 * ROW_H), vec2(width, ROW_H));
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
                        app.row(ui, pal, row, rect, &cols, now, &cache.visible_ids);
                    }
                };
                match &heights {
                    None => {
                        let first = ((lo / ROW_H).floor().max(0.0) as usize).min(n);
                        let last = ((hi / ROW_H).ceil().max(0.0) as usize).min(n);
                        for k in first..last {
                            draw(k, k as f32 * ROW_H, ROW_H, self, ui);
                        }
                    }
                    Some(h) => {
                        let mut y = 0.0;
                        for k in 0..n {
                            if y + h[k] >= lo && y <= hi {
                                draw(k, y, h[k], self, ui);
                            }
                            y += h[k];
                        }
                    }
                }
            });
    }

    fn header(&mut self, ui: &mut Ui, pal: &Palette, cols: &[Col]) {
        let ctx = ui.ctx().clone();
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), HEADER_H), Sense::hover());
        ui.painter()
            .hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0f32, pal.border));
        for c in cols {
            let r = Rect::from_min_size(pos2(rect.left() + c.x, rect.top()), vec2(c.w, HEADER_H));
            let Some(key) = c.key else {
                paint_text(ui.painter(), pos2(r.left() + 6.0, r.center().y), Align2::LEFT_CENTER, tr(c.title), 12.0, pal.text_faint, c.w);
                continue;
            };
            let id = Id::new(("hdr", c.title));
            let resp = ui.interact(r, id, Sense::click());
            if resp.clicked() {
                if self.sort.0 == key {
                    self.sort.1 = !self.sort.1;
                } else {
                    self.sort = (key, key == SortKey::Name);
                }
            }
            let active = self.sort.0 == key;
            let hover = anim::bool_anim(&ctx, id.with("h"), resp.hovered(), 16.0);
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
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn row(&mut self, ui: &mut Ui, pal: &Palette, row: &RowData, rect: Rect, cols: &[Col], now: f64, visible_ids: &[u64]) {
        let ctx = ui.ctx().clone();
        let id = Id::new(("row", row.id));
        let resp = ui.interact(rect, id, Sense::CLICK);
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
            match c.title {
                "col.name" => {
                    let cat = row.category;
                    let ccol = theme::category_color(cat);
                    let ic = pos2(x(c) + 18.0, cy);
                    let grow = 1.0 + hover * 0.06;
                    widgets::icon_disc(&painter, ic, 16.0 * grow, cat.icon(), ccol, alpha);
                    let tx = x(c) + 44.0;
                    paint_text(&painter, pos2(tx, cy - 9.0), Align2::LEFT_CENTER, &row.rec.file_name, 14.0, text, c.w - 52.0);
                    let (sub, sub_col) = match &row.rec.status {
                        Status::Failed(e) => (e.clone(), fade(pal.danger, alpha)),
                        _ => (row.host.clone(), faint),
                    };
                    paint_text(&painter, pos2(tx, cy + 10.0), Align2::LEFT_CENTER, &sub, 11.5, sub_col, c.w - 52.0);
                }
                "col.size" => {
                    let dl = row.downloaded;
                    match row.rec.total_size {
                        Some(t) => {
                            paint_text(&painter, at(c, -8.0), Align2::LEFT_CENTER, &util::format_size(t), 13.0, text, c.w - 8.0);
                            if row.rec.status != Status::Completed && dl > 0 {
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
                    paint_text(&painter, at(c, 0.0), Align2::LEFT_CENTER, &s, 13.0, col, c.w - 8.0);
                }
                "col.eta" => {
                    let s = row.eta().map(util::format_eta).unwrap_or_else(|| "—".into());
                    paint_text(&painter, at(c, 0.0), Align2::LEFT_CENTER, &s, 13.0, if row.eta().is_some() { text } else { faint }, c.w - 8.0);
                }
                "col.status" => {
                    let scol = anim::smooth_color(&ctx, id.with("sc"), status_color(pal, row), 8.0);
                    let pulse = (row.rec.status == Status::Downloading && anim::enabled())
                        .then(|| ((now * 0.9 + row.id as f64 * 0.13) % 1.0) as f32);
                    widgets::paint_badge(&painter, pos2(x(c) + 4.0, cy), row.status_text(), scol, alpha * (1.0 - act), pulse);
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
            let mut buttons: Vec<(Icon, &str, Action)> = Vec::new();
            if row.rec.status == Status::Completed {
                buttons.push((Icon::OpenFile, tr("menu.open"), Action::OpenFile(row.id)));
            } else if row.running {
                buttons.push((Icon::Pause, tr("menu.pause"), Action::Pause(vec![row.id])));
            } else {
                let tip = tr(if row.is_failed() { "menu.retry" } else { "menu.resume" });
                buttons.push((Icon::Play, tip, Action::Start(vec![row.id])));
            }
            buttons.push((Icon::Folder, tr("menu.folder"), Action::OpenFolder(row.id)));
            buttons.push((Icon::Remove, tr("menu.remove"), Action::Remove(vec![row.id])));
            let (size, gap) = (30.0, 2.0);
            let inner = buttons.len() as f32 * size + (buttons.len() - 1) as f32 * gap;
            let right = r.right() - 10.0;
            let pill = Rect::from_min_max(pos2(right - inner - 5.0, cy - size / 2.0 - 4.0), pos2(right + 5.0, cy + size / 2.0 + 4.0))
                .translate(vec2((1.0 - act) * 10.0, 0.0));
            let a = act * alpha;
            painter.rect_filled(pill.translate(vec2(0.0, 2.0)), 11.0, fade(pal.shadow, 0.3 * a));
            painter.rect_filled(pill, 11.0, fade(pal.surface2, a));
            painter.rect_stroke(pill, 11.0, Stroke::new(1.0f32, fade(pal.border, a)), StrokeKind::Inside);
            for (k, (icon, tip, action)) in buttons.into_iter().enumerate() {
                let br = Rect::from_min_size(pos2(pill.left() + 5.0 + k as f32 * (size + gap), cy - size / 2.0), vec2(size, size));
                let bid = id.with(("quick", k));
                let b = ui.interact(br, bid, Sense::CLICK);
                let bh = anim::bool_anim(&ctx, bid.with("h"), b.hovered(), 20.0);
                if bh > 0.01 {
                    painter.rect_filled(br, 8.0, fade(pal.accent_soft, bh * a));
                }
                widgets::paint_icon(&painter, br.center(), 15.0, icon, fade(lerp_color(pal.text_dim, pal.text, bh), a));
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

    fn row_menu(&mut self, ui: &mut Ui, row: &RowData) {
        let ids: Vec<u64> = if self.selected.contains(&row.id) {
            self.selected.iter().copied().collect()
        } else {
            vec![row.id]
        };
        let completed = row.rec.status == Status::Completed;
        ui.set_min_width(190.0);
        if completed {
            if ui.button(format!("📂  {}", tr("menu.open"))).clicked() {
                self.actions.push(Action::OpenFile(row.id));
                ui.close_menu();
            }
        }
        if ui.button(format!("📁  {}", tr("menu.folder"))).clicked() {
            self.actions.push(Action::OpenFolder(row.id));
            ui.close_menu();
        }
        ui.separator();
        if !completed && !row.running && ui.button(format!("▶  {}", tr(if row.is_failed() { "menu.retry" } else { "menu.resume" }))).clicked() {
            self.actions.push(Action::Start(ids.clone()));
            ui.close_menu();
        }
        if row.running && ui.button(format!("⏸  {}", tr("menu.pause"))).clicked() {
            self.actions.push(Action::Pause(ids.clone()));
            ui.close_menu();
        }
        if !row.running && ui.button(format!("🔄  {}", tr("menu.again"))).clicked() {
            self.actions.push(Action::Restart(ids.clone()));
            ui.close_menu();
        }
        let queues = self.queues.clone();
        ui.menu_button(format!("☰  {}", tr("menu.move")), |ui| {
            for q in &queues {
                let current = row.rec.queue_id == Some(q.id);
                if ui.selectable_label(current, q.display_name()).clicked() {
                    self.actions.push(Action::MoveToQueue(ids.clone(), q.id));
                    ui.close_menu();
                }
            }
        });
        if ui.button(format!("🔗  {}", tr("menu.copy"))).clicked() {
            self.actions.push(Action::CopyLink(ids.clone()));
            ui.close_menu();
        }
        ui.separator();
        if ui.button(format!("✖  {}", tr("menu.remove"))).clicked() {
            self.actions.push(Action::Remove(ids.clone()));
            ui.close_menu();
        }
        if ui.button(format!("🗑  {}", tr("menu.delete"))).clicked() {
            self.actions.push(Action::AskDelete(ids, true));
            ui.close_menu();
        }
    }

    fn empty_state(&mut self, ui: &mut Ui, pal: &Palette, now: f64) {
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
        let (title, sub) = if !self.search.is_empty() {
            (tr("empty.no_match"), tr("empty.no_match_sub"))
        } else if self.filter != Filter::All {
            (tr("empty.nothing"), tr("empty.nothing_sub"))
        } else {
            (tr("empty.none"), tr("empty.none_sub"))
        };
        painter.text(c + vec2(0.0, 72.0), Align2::CENTER_CENTER, title, FontId::proportional(18.0), pal.text);
        painter.text(c + vec2(0.0, 98.0), Align2::CENTER_CENTER, sub, FontId::proportional(13.0), pal.text_dim);
        let btn = Rect::from_center_size(c + vec2(0.0, 140.0), vec2(360.0, 36.0));
        let clicked = ui
            .scope_builder(egui::UiBuilder::new().max_rect(btn).layout(egui::Layout::top_down(egui::Align::Center)), |ui| {
                widgets::button(ui, pal, &format!("+  {}", tr("empty.add")), Kind::Primary, true).clicked()
            })
            .inner;
        if clicked {
            self.actions.push(Action::OpenAdd);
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

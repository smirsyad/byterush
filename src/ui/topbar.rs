//! Top bar (brand, actions, search, window controls in compact mode) and status bar.

use super::anim::{self, fade, lerp_color, mix};
use super::app::{Action, App, RowCache, RowData};
use super::theme::Palette;
use super::widgets::{self, icon_button, paint_icon, Icon};
use crate::engine::IntegrationState;
use crate::i18n::{tr, trf};
use crate::model::Status;
use crate::util;
use egui::{
    pos2, vec2, Align, Align2, Color32, Context, CursorIcon, FontId, Id, LayerId, Layout, Order, Rect,
    ResizeDirection, Sense, Stroke, StrokeKind, TextEdit, Ui, ViewportCommand,
};


const CLOSE_RED: Color32 = Color32::from_rgb(232, 17, 35);

impl App {
    pub(crate) fn top_bar(&mut self, ui: &mut Ui, pal: &Palette, cache: &RowCache, compact: bool) {
        let ctx = ui.ctx().clone();
        let now = ctx.input(|i| i.time);
        let bar = ui.max_rect();
        let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));

        // In compact mode the empty parts of the bar move the window. Registered first, so
        // every widget placed afterwards takes priority over it.
        if compact {
            let drag = ui.interact(bar, Id::new("titlebar_drag"), Sense::CLICK | Sense::DRAG);
            if drag.drag_started_by(egui::PointerButton::Primary) {
                ctx.send_viewport_cmd(ViewportCommand::StartDrag);
            }
            if drag.double_clicked() {
                ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
            }
        }

        // Brand zone, aligned with the sidebar below it.
        let brand = Rect::from_min_max(bar.min, pos2(bar.left() + self.nav_w, bar.bottom()));
        // Narrow window: the brand folds to the logo, like the sidebar below it.
        let wide = 1.0 - self.nav_narrow;
        {
            let p = &ui.painter().with_clip_rect(brand.intersect(ui.clip_rect()));
            p.rect_filled(brand, 0.0, pal.sidebar);
            p.vline(brand.right(), bar.y_range(), Stroke::new(1.0f32, pal.border));
            p.hline(bar.x_range(), bar.bottom() - 0.5, Stroke::new(1.0f32, pal.border));
            let active = cache.any_running;
            let act = anim::bool_anim(&ctx, Id::new("brand_act"), active, 4.0);
            let logo = Rect::from_center_size(pos2(brand.left() + 30.0, brand.center().y), vec2(28.0, 28.0));
            if wide > 0.01 {
                self.brand_sparkline(&ctx, p, brand, pal, cache, now);
            }
            let tint = self.rush_tint(now);
            widgets::paint_logo_tinted(p, logo, now, act, tint);
            // Wordmark above, a small status line below.
            let text_x = logo.right() + 10.0;
            let mut text_p = p.clone();
            text_p.multiply_opacity(wide);
            let wm = widgets::paint_wordmark_tinted(&text_p, pos2(text_x, brand.center().y - 19.0), 16.5, pal.text, tint);
            if wide > 0.01 {
                self.brand_status(&ctx, &text_p, pos2(text_x, brand.center().y + 9.0), brand.right() - 12.0 - text_x, pal, cache, now);
            }
            // Easter egg: clicking the logo or wordmark starts a "Cycle Rush". Click-only, so
            // dragging the window by this area still works.
            let hit = Rect::from_min_max(logo.min - vec2(4.0, 4.0), pos2(wm.right() + 4.0, logo.max.y + 4.0));
            if ui.interact(hit, Id::new("brand_rush"), Sense::CLICK).clicked() {
                self.start_rush(now);
            }
            // The status line opens the usage page (registered last, so it wins over the logo's).
            let usage_hit = Rect::from_min_size(pos2(text_x - 2.0, brand.center().y + 1.0), vec2((brand.right() - 10.0 - text_x).max(0.0), 17.0));
            let r = ui
                .interact(usage_hit, Id::new("brand_usage"), Sense::CLICK)
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(tr("usage.hint"));
            if r.clicked() {
                self.usage_dialog = Some(super::dialogs::UsageDialog::new());
            }
            if tint.is_some() {
                ctx.request_repaint();
            }
            // Otherwise no repaint request here: while downloading, the frame pacing in `update`
            // keeps the logo animating; forcing repaints made every frame run at the display
            // refresh rate.
        }

        let toolbar = Rect::from_min_max(pos2(brand.right() + 1.0, bar.top()), bar.max);
        ui.scope_builder(egui::UiBuilder::new().max_rect(toolbar).layout(Layout::left_to_right(Align::Center)), |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.add_space(12.0);
            self.actions_left(ui, pal, cache);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                if compact {
                    self.window_controls(ui, pal, maximized);
                    let (r, _) = ui.allocate_exact_size(vec2(9.0, 24.0), Sense::hover());
                    ui.painter().vline(r.center().x, r.y_range(), Stroke::new(1.0f32, pal.border));
                } else {
                    ui.add_space(8.0);
                }
                if icon_button(ui, pal, Id::new("tb_settings"), Icon::Gear, tr("tb.settings_tip"), true, false).clicked() {
                    self.actions.push(Action::OpenSettings);
                }
                if icon_button(ui, pal, Id::new("tb_details"), Icon::Panel, tr("tb.details_tip"), true, self.details_open).clicked() {
                    self.actions.push(Action::ToggleDetails);
                }
                if icon_button(ui, pal, Id::new("tb_queues"), Icon::Calendar, tr("tb.queues_tip"), true, false).clicked() {
                    self.actions.push(Action::OpenQueues);
                }
                ui.add_space(8.0);
                self.search_box(ui, pal);
            });
        });
    }

    fn actions_left(&mut self, ui: &mut Ui, pal: &Palette, cache: &RowCache) {
        let sel: Vec<&RowData> = self.selected.iter().filter_map(|id| cache.row(*id)).collect();
        let ids: Vec<u64> = sel.iter().map(|r| r.id).collect();
        let can_resume = sel.iter().any(|r| !r.running && r.rec.status != Status::Completed);
        let can_pause = sel.iter().any(|r| r.running);

        if add_button(ui, pal).clicked() {
            self.actions.push(Action::OpenAdd);
        }
        ui.add_space(8.0);

        // Selection actions share one subtle pill.
        let slot = ui.painter().add(egui::Shape::Noop);
        let start = ui.cursor().left();
        if icon_button(ui, pal, Id::new("tb_resume"), Icon::Play, tr("tb.resume_tip"), can_resume, false).clicked() {
            self.actions.push(Action::Start(ids.clone()));
        }
        if icon_button(ui, pal, Id::new("tb_pause"), Icon::Pause, tr("tb.pause_tip"), can_pause, false).clicked() {
            self.actions.push(Action::Pause(ids.clone()));
        }
        if icon_button(ui, pal, Id::new("tb_delete"), Icon::Trash, tr("tb.delete_tip"), !ids.is_empty(), false).clicked() {
            self.actions.push(Action::Remove(ids.clone()));
        }
        let end = ui.cursor().left() - 4.0;
        let group = Rect::from_min_max(pos2(start - 3.0, ui.max_rect().center().y - 20.0), pos2(end + 3.0, ui.max_rect().center().y + 20.0));
        ui.painter().set(slot, egui::Shape::rect_filled(group, 12.0, pal.surface2));

        ui.add_space(6.0);
        if let Some(q) = self.target_queue().cloned() {
            let (icon, tip) = if q.active {
                (Icon::QueueStop, trf("tb.stop_queue_tip", &[("name", &q.display_name())]))
            } else {
                (Icon::QueuePlay, trf("tb.start_queue_tip", &[("name", &q.display_name())]))
            };
            let resp = icon_button(ui, pal, Id::new("tb_queue"), icon, &tip, true, q.active);
            if q.active && cache.any_running && anim::enabled() {
                // A ring pulses while the queue runs.
                let t = ((ui.ctx().input(|i| i.time) * 0.8) % 1.0) as f32;
                ui.painter().rect_stroke(
                    resp.rect.expand(1.0 + 3.0 * t),
                    10.0 + 3.0 * t,
                    Stroke::new(1.5f32, fade(pal.accent, 0.5 * (1.0 - t))),
                    StrokeKind::Outside,
                );
            }
            if resp.clicked() {
                self.actions.push(if q.active { Action::StopQueue(q.id) } else { Action::StartQueue(q.id) });
            }
        }
    }

    fn search_box(&mut self, ui: &mut Ui, pal: &Palette) {
        let ctx = ui.ctx().clone();
        let id = Id::new("search_box");
        let focused = ctx.memory(|m| m.has_focus(id));
        let wide = focused || !self.search.is_empty();
        let room = (ui.available_width() - 20.0).max(120.0);
        let w = anim::smooth(&ctx, id.with("w"), if wide { 300.0f32.min(room) } else { 250.0f32.min(room) }, 14.0);
        let f = anim::bool_anim(&ctx, id.with("f"), focused, 14.0);
        let (rect, _) = ui.allocate_exact_size(vec2(w, 34.0), Sense::hover());
        let painter = ui.painter();
        painter.rect_filled(rect, 9.0, pal.input);
        painter.rect_stroke(
            rect,
            9.0,
            Stroke::new(1.0 + f * 0.5, lerp_color(pal.border, pal.accent, f)),
            StrokeKind::Inside,
        );
        widgets::paint_icon_anim(painter, pos2(rect.left() + 18.0, rect.center().y), 13.0, Icon::Search, lerp_color(pal.text_faint, pal.accent, f), f, 0.0);
        // A field exactly one text row tall, centred on the icon's line, so the text and
        // placeholder share the icon's centre in every language and font.
        let font = FontId::proportional(14.0);
        let row_h = ui.fonts(|f| f.row_height(&font));
        let (left, right) = (rect.left() + 32.0, rect.right() - 30.0);
        let edit_rect = Rect::from_min_max(
            pos2(left, rect.center().y - row_h / 2.0),
            pos2(right, rect.center().y + row_h / 2.0),
        );
        if std::mem::take(&mut self.focus_search) {
            ui.ctx().memory_mut(|m| m.request_focus(id));
        }
        ui.put(
            edit_rect,
            TextEdit::singleline(&mut self.search)
                .id(id)
                .frame(false)
                .font(font)
                .margin(egui::Margin::ZERO)
                .hint_text(tr("search.hint"))
                .desired_width(edit_rect.width()),
        );
        let has = anim::bool_anim(&ctx, id.with("clear"), !self.search.is_empty(), 16.0);
        if has > 0.01 {
            let c = pos2(rect.right() - 17.0, rect.center().y);
            let r = Rect::from_center_size(c, vec2(22.0, 22.0));
            let resp = ui.interact(r, id.with("x"), Sense::click());
            let painter = ui.painter();
            if resp.hovered() {
                painter.rect_filled(r.shrink(1.0), 5.0, fade(pal.row_hover, has * 2.0));
            }
            paint_icon(painter, c, 14.0 * (0.6 + 0.4 * has), Icon::Close, fade(pal.text_dim, has));
            if resp.has_focus() {
                widgets::focus_ring(painter, r.shrink(1.0), 5.0, pal);
            }
            if resp.clicked() {
                self.search.clear();
            }
        }
    }

    /// Behind the brand: a faint line of the total speed over the last 30 s. It scrolls while
    /// downloading and fades out once everything has been idle for a while.
    fn brand_sparkline(&mut self, ctx: &egui::Context, p: &egui::Painter, brand: Rect, pal: &Palette, cache: &RowCache, now: f64) {
        const SAMPLES: usize = 60;
        const STEP: f64 = 0.5;
        if now - self.speed_hist_at >= STEP {
            self.speed_hist.push_back(cache.total_speed as f32);
            while self.speed_hist.len() > SAMPLES {
                self.speed_hist.pop_front();
            }
            self.speed_hist_at = now;
        }
        let peak = self.speed_hist.iter().copied().fold(0.0f32, f32::max);
        let vis = anim::smooth_live(ctx, Id::new("brand_spark_vis"), if peak > 1024.0 { 1.0 } else { 0.0 }, 2.0);
        if vis < 0.01 || self.speed_hist.len() < 2 {
            return;
        }
        // Headroom so the peak stays in the lower half, clear of the wordmark.
        let scale = anim::smooth_live(ctx, Id::new("brand_spark_max"), peak.max(1.0) * 1.8, 3.0);
        let area = Rect::from_min_max(pos2(brand.left(), brand.top() + 6.0), pos2(brand.right() - 1.0, brand.bottom() - 1.0));
        // Scroll smoothly between samples instead of stepping every half second.
        let frac = if anim::enabled() { ((now - self.speed_hist_at) / STEP).clamp(0.0, 1.0) as f32 } else { 0.0 };
        let n = self.speed_hist.len();
        let dx = area.width() / (SAMPLES - 1) as f32;
        let x0 = area.right() - (n - 1) as f32 * dx - frac * dx;
        let pts: Vec<egui::Pos2> = self
            .speed_hist
            .iter()
            .enumerate()
            .map(|(i, v)| pos2(x0 + i as f32 * dx, area.bottom() - (v / scale).clamp(0.0, 1.0) * area.height()))
            .collect();
        // Fades in from the left, so the line seems to trail out of the logo.
        let weight = |x: f32| {
            let t = ((x - area.left()) / (area.width() * 0.75)).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t) * vis
        };
        let clip = p.with_clip_rect(area.intersect(p.clip_rect()));
        // Soft fill under the line, fading towards the bottom.
        let mut mesh = egui::Mesh::default();
        for (i, pt) in pts.iter().enumerate() {
            mesh.colored_vertex(*pt, fade(pal.accent, 0.10 * weight(pt.x)));
            mesh.colored_vertex(pos2(pt.x, area.bottom()), fade(pal.accent, 0.0));
            if i > 0 {
                let k = (i * 2) as u32;
                mesh.add_triangle(k - 2, k - 1, k);
                mesh.add_triangle(k - 1, k + 1, k);
            }
        }
        clip.add(egui::Shape::mesh(mesh));
        for w in pts.windows(2) {
            let a = weight((w[0].x + w[1].x) * 0.5);
            if a > 0.01 {
                clip.line_segment([w[0], w[1]], Stroke::new(1.25f32, fade(pal.accent, 0.4 * a)));
            }
        }
        if cache.any_running {
            anim::request_live_frame(ctx);
        }
    }

    /// Under the wordmark: live status while downloading; when idle, today's and this month's
    /// downloaded amount, one at a time, cross-fading every few seconds.
    #[allow(clippy::too_many_arguments)]
    fn brand_status(&mut self, ctx: &egui::Context, p: &egui::Painter, at: egui::Pos2, max_w: f32, pal: &Palette, cache: &RowCache, now: f64) {
        let active = cache.counts.active;
        let live = anim::bool_anim(ctx, Id::new("brand_live"), active > 0, 6.0);
        let col = pal.text_dim;
        if live > 0.01 {
            let speed = anim::smooth_live(ctx, Id::new("total_speed"), cache.total_speed as f32, 4.0);
            let text = trf("tray.tip_active", &[("n", &active), ("speed", &util::format_speed(speed as f64))]);
            widgets::paint_text(p, at, Align2::LEFT_CENTER, &text, 12.0, fade(col, live), max_w);
        }
        if live < 0.99 {
            let (today, month) = self.engine.usage();
            let idle = 1.0 - live;
            if month == 0 {
                widgets::paint_text(p, at, Align2::LEFT_CENTER, tr("brand.ready"), 12.0, fade(col, idle), max_w);
                return;
            }
            // Alternates only while ByteRush is in front: nobody reads it otherwise, and each
            // cross-fade costs frames. The fade runs at 30 fps, plenty for text opacity.
            const PERIOD: f64 = 8.0;
            const FADE: f64 = 0.35;
            let front = anim::awake() && crate::win32::is_foreground();
            let (slot, t) = ((now / PERIOD).floor() as i64, now % PERIOD);
            let a = if !front || !anim::enabled() { 1.0 } else { ((t / FADE).min((PERIOD - t) / FADE)).clamp(0.0, 1.0) as f32 };
            let text = if slot % 2 == 0 {
                trf("brand.today", &[("size", &util::format_size(today))])
            } else {
                trf("brand.month", &[("size", &util::format_size(month))])
            };
            widgets::paint_text(p, at, Align2::LEFT_CENTER, &text, 12.0, fade(col, idle * a), max_w);
            if front {
                if a < 1.0 {
                    anim::request_after(ctx, 1.0 / 30.0);
                } else {
                    anim::request_after(ctx, (PERIOD - t - FADE).max(0.02) as f32);
                }
            }
        }
    }

    /// Starts a Cycle Rush, or extends a running one (up to 8 s from now).
    fn start_rush(&mut self, now: f64) {
        self.rush = Some(match self.rush {
            Some((start, end)) if now < end => (start, (end + 2.0).min(now + 8.0)),
            _ => (now, now + 4.0),
        });
    }

    /// The current Cycle Rush tint, if one is running: a slow flow of the brand colours.
    fn rush_tint(&mut self, now: f64) -> Option<widgets::RushTint> {
        let (start, end) = self.rush?;
        if now >= end {
            self.rush = None;
            return None;
        }
        if !anim::enabled() {
            // Reduce motion: a still shift to the other end of the palette, no flowing.
            return Some(widgets::RushTint { phase: 0.5, amount: 1.0 });
        }
        let t = (now - start) as f32;
        let left = (end - now) as f32;
        let fade = ((t / 0.6).min(1.0) * (left / 1.0).min(1.0)).clamp(0.0, 1.0);
        let amount = fade * fade * (3.0 - 2.0 * fade);
        // About a third of a pass per second: violet -> cyan takes ~3 s.
        Some(widgets::RushTint { phase: t * 0.32, amount })
    }

    fn window_controls(&mut self, ui: &mut Ui, pal: &Palette, maximized: bool) {
        let ctx = ui.ctx().clone();
        let h = ui.available_height();
        let buttons = [
            ("close", Icon::Close, tr("win.close")),
            (
                "max",
                if maximized { Icon::Restore } else { Icon::Maximize },
                if maximized { tr("win.restore") } else { tr("win.maximize") },
            ),
            ("min", Icon::Minimize, tr("win.minimize")),
        ];
        let spacing = ui.spacing().item_spacing.x;
        ui.spacing_mut().item_spacing.x = 0.0;
        for (key, icon, tip) in buttons {
            let (_, rect) = ui.allocate_space(vec2(46.0, h));
            let id = Id::new(("winctl", key));
            let resp = ui.interact(rect, id, Sense::click());
            let hover = anim::bool_anim(&ctx, id.with("h"), resp.hovered(), 20.0);
            let press = anim::bool_anim(&ctx, id.with("p"), resp.is_pointer_button_down_on(), 30.0);
            let painter = ui.painter();
            let is_close = key == "close";
            let bg = if is_close {
                fade(CLOSE_RED, hover * mix(1.0, 0.8, press))
            } else {
                fade(lerp_color(pal.row_hover, pal.text, 0.06), hover * 1.6 + press * 0.6)
            };
            if hover > 0.001 {
                painter.rect_filled(rect, 0.0, bg);
            }
            let col = if is_close { lerp_color(pal.text_dim, Color32::WHITE, hover) } else { lerp_color(pal.text_dim, pal.text, hover) };
            // Windows 11 caption glyphs are 10 px (paint_icon's size is twice the glyph extent),
            // centred on a pixel boundary so the 1 px strokes land on whole pixels.
            let ppp = ctx.pixels_per_point();
            let snap = |v: f32| ((v * ppp).floor() + 0.5) / ppp;
            let center = egui::pos2(snap(rect.center().x), snap(rect.center().y));
            widgets::paint_icon_anim(painter, center, 20.0, icon, col, hover, 0.0);
            if resp.has_focus() {
                widgets::focus_ring(painter, rect.shrink(4.0), 4.0, pal);
            }
            if resp.on_hover_text(tip).clicked() {
                match key {
                    "close" => ctx.send_viewport_cmd(ViewportCommand::Close),
                    "max" => ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized)),
                    _ => ctx.send_viewport_cmd(ViewportCommand::Minimized(true)),
                }
            }
        }
        ui.spacing_mut().item_spacing.x = spacing;
    }

    /// Compact mode only: a thin border and resize edges, since the OS frame is gone.
    pub(crate) fn window_frame(&mut self, ctx: &Context, pal: &Palette) {
        if self.dwm_round && self.dwm_border != Some(pal.border) {
            // Windows 11 draws the border along the rounded edge; give it the theme's colour.
            crate::win32::set_border_color(pal.border.r(), pal.border.g(), pal.border.b());
            self.dwm_border = Some(pal.border);
        }
        let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        if maximized {
            return;
        }
        let screen = ctx.screen_rect();
        if !self.dwm_round {
            // No rounded corners (Windows 10): draw a square border ourselves.
            ctx.layer_painter(LayerId::new(Order::Foreground, Id::new("window_border")))
                .rect_stroke(screen, 0.0, Stroke::new(1.0f32, pal.border), StrokeKind::Inside);
        }

        let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) else { return };
        let m = 6.0;
        let (l, r, t, b) = (
            pos.x <= screen.left() + m,
            pos.x >= screen.right() - m,
            pos.y <= screen.top() + m,
            pos.y >= screen.bottom() - m,
        );
        let dir = match (l, r, t, b) {
            (true, _, true, _) => ResizeDirection::NorthWest,
            (_, true, true, _) => ResizeDirection::NorthEast,
            (true, _, _, true) => ResizeDirection::SouthWest,
            (_, true, _, true) => ResizeDirection::SouthEast,
            (true, ..) => ResizeDirection::West,
            (_, true, ..) => ResizeDirection::East,
            (_, _, true, _) => ResizeDirection::North,
            (_, _, _, true) => ResizeDirection::South,
            _ => return,
        };
        ctx.set_cursor_icon(match dir {
            ResizeDirection::North | ResizeDirection::South => CursorIcon::ResizeVertical,
            ResizeDirection::East | ResizeDirection::West => CursorIcon::ResizeHorizontal,
            ResizeDirection::NorthWest | ResizeDirection::SouthEast => CursorIcon::ResizeNwSe,
            ResizeDirection::NorthEast | ResizeDirection::SouthWest => CursorIcon::ResizeNeSw,
        });
        if ctx.input(|i| i.pointer.primary_pressed()) {
            ctx.send_viewport_cmd(ViewportCommand::BeginResize(dir));
        }
    }

    pub(crate) fn status_bar(&mut self, ui: &mut Ui, pal: &Palette, cache: &RowCache, now: f64) {
        let ctx = ui.ctx().clone();
        let total_speed = cache.total_speed;
        let shown = anim::smooth_live(&ctx, Id::new("total_speed"), total_speed as f32, 4.0);
        let c = &cache.counts;
        let (active, waiting, done) = (c.active, c.waiting, c.done);
        let lit = anim::bool_anim(&ctx, Id::new("sb_lit"), active > 0, 8.0);

        // Everything sits on one baseline: one text size, and the arrow, separator and status
        // dot are drawn at the text's optical middle (separate labels in different sizes, and
        // a symbol from a fallback font, each sat at a slightly different height).
        let rect = ui.max_rect();
        ui.allocate_rect(rect, Sense::hover());
        let painter = ui.painter().clone();
        let font = FontId::proportional(12.0);
        let text_h = ctx.fonts(|f| f.row_height(&font));
        let top = (rect.center().y - text_h / 2.0).round();
        let mid = top + text_h * 0.55;
        let mut x = rect.left();

        let arrow = lerp_color(pal.text_faint, pal.accent, lit);
        let stroke = Stroke::new(1.5f32, arrow);
        let ax = x + 4.5;
        painter.line_segment([pos2(ax, mid - 5.0), pos2(ax, mid + 3.5)], stroke);
        painter.add(egui::Shape::line(vec![pos2(ax - 3.5, mid), pos2(ax, mid + 3.8), pos2(ax + 3.5, mid)], stroke));
        x += 15.0;

        let speed = painter.layout_no_wrap(util::format_speed(shown as f64), font.clone(), pal.text);
        let speed_w = speed.size().x;
        painter.galley(pos2(x, top), speed, pal.text);
        // When the speed's width changes (e.g. "999 KB/s" -> "1.2 MB/s"), the rest glides over.
        x = anim::smooth(&ctx, Id::new("sb_after_speed"), x + speed_w, 12.0);
        let sep = painter.layout_no_wrap("  ·  ".into(), font.clone(), pal.text_faint);
        let sep_w = sep.size().x;
        painter.galley(pos2(x, top), sep, pal.text_faint);
        x += sep_w;
        let summary = trf("sb.summary", &[("active", &active), ("queued", &waiting), ("done", &done)]);
        painter.galley(pos2(x, top), painter.layout_no_wrap(summary, font.clone(), pal.text_dim), pal.text_dim);

        let (col, text, pulse) = match self.engine.integration_state() {
            IntegrationState::Listening(p) => (pal.success, trf("sb.int_on", &[("port", &p)]), true),
            IntegrationState::Starting => (pal.warning, tr("sb.int_starting").to_string(), true),
            IntegrationState::Disabled => (pal.text_faint, tr("sb.int_off").to_string(), false),
            IntegrationState::Failed(e) => (pal.danger, trf("sb.int_error", &[("error", &e)]), false),
        };
        let g = painter.layout_no_wrap(text, font, pal.text_dim);
        let tx = rect.right() - g.size().x;
        painter.galley(pos2(tx, top), g, pal.text_dim);
        let dc = pos2(tx - 11.0, mid);
        // The ring pulses only while downloads keep the app redrawing anyway. Requesting
        // repaints just for this dot kept an idle app at ~30-60 fps (90% CPU with a long history).
        if pulse && cache.any_running && anim::enabled() {
            let p = ((now * 0.8) % 1.0) as f32;
            widgets::dot(&painter, dc, 3.5 + 5.0 * p, fade(col, 0.4 * (1.0 - p)));
        }
        widgets::dot(&painter, dc, 3.5, col);
    }
}

/// The primary "Add" pill: plus icon and label, with hover glow and press feedback.
fn add_button(ui: &mut Ui, pal: &Palette) -> egui::Response {
    let label = tr("tb.add");
    let font = FontId::proportional(14.0);
    let text_w = ui.painter().layout_no_wrap(label.to_owned(), font.clone(), pal.on_accent).size().x;
    let (_, rect) = ui.allocate_space(vec2(text_w + 46.0, 34.0));
    let id = Id::new("tb_add");
    let resp = ui.interact(rect, id, Sense::click());
    let ctx = ui.ctx();
    let hover = anim::bool_anim(ctx, id.with("h"), resp.hovered(), 16.0);
    let press = anim::bool_anim(ctx, id.with("p"), resp.is_pointer_button_down_on(), 30.0);
    let r = rect.shrink(press * 1.5);
    let painter = ui.painter();
    if hover > 0.01 {
        painter.rect_filled(r.translate(vec2(0.0, 3.0)).expand(1.0), 12.0, fade(pal.accent, 0.3 * hover));
    }
    painter.rect_filled(r, 10.0, lerp_color(pal.accent, Color32::WHITE, 0.12 * hover));
    if resp.has_focus() {
        widgets::focus_ring(painter, r, 10.0, pal);
    }
    // The plus turns a quarter on hover.
    let c = pos2(r.left() + 17.0, r.center().y);
    let angle = hover * std::f32::consts::FRAC_PI_2;
    let (s, co) = angle.sin_cos();
    let rot = |x: f32, y: f32| c + vec2(x * co - y * s, x * s + y * co);
    let st = Stroke::new(2.0f32, pal.on_accent);
    painter.line_segment([rot(-5.5, 0.0), rot(5.5, 0.0)], st);
    painter.line_segment([rot(0.0, -5.5), rot(0.0, 5.5)], st);
    painter.text(pos2(r.left() + 31.0, r.center().y), Align2::LEFT_CENTER, label, font, pal.on_accent);
    resp.on_hover_text(tr("tb.add_tip")).on_hover_cursor(CursorIcon::PointingHand)
}

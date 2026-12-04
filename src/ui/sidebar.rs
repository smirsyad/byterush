use super::anim::{self, fade, lerp_color};
use super::app::{Action, App, Filter, RowCache};
use super::theme::{self, Palette};
use super::widgets::{self, paint_text, Icon};
use crate::i18n::{tr, trf};
use crate::util;
use crate::model::Category;
use egui::{pos2, vec2, Align2, Color32, FontId, Id, Rect, ScrollArea, Sense, Shape, Ui};

const ITEM_H: f32 = 32.0;

struct NavItem<'a> {
    filter: Filter,
    icon: Icon,
    label: &'a str,
    count: usize,
    color: Color32,
    live: bool,
    /// Hidden items fold away smoothly instead of popping out of the list.
    visible: bool,
    /// Shown on hover (e.g. a queue's speed limit).
    tip: Option<String>,
    /// Overall progress (0..1) drawn as a ring around the icon (Downloading, while running).
    ring: Option<f32>,
    /// A second, smaller line under the label (a queue's state).
    sub: Option<String>,
}

/// The sidebar's drawn icon for a category.
fn cat_icon(c: Category) -> Icon {
    match c {
        Category::Compressed => Icon::CatArchive,
        Category::Documents => Icon::CatDocument,
        Category::Music => Icon::CatMusic,
        Category::Programs => Icon::CatProgram,
        Category::Video => Icon::CatVideo,
        Category::Images => Icon::CatImage,
        Category::Other => Icon::CatOther,
    }
}

impl App {
    pub(crate) fn sidebar(&mut self, ui: &mut Ui, pal: &Palette, cache: &RowCache) {
        let ctx = ui.ctx().clone();
        let now = ctx.input(|i| i.time);
        let any_active = cache.any_running;
        ui.painter().vline(
            ui.max_rect().right() + 12.0,
            ui.max_rect().y_range(),
            egui::Stroke::new(1.0f32, pal.border),
        );

        self.drop_queue = None;
        let c = &cache.counts;
        let (all, active, done, unfinished) = (c.all, c.active, c.done, c.unfinished);
        // Room at the bottom for the usage card: wide sidebar only, and only when the items
        // above it still fit (it would otherwise push queues out of sight).
        let fits = self.nav_content_h + 64.0 <= ui.available_height();
        let card_h = if self.nav_narrow < 0.5 && fits { 64.0 } else { 0.0 };
        // How far the running downloads are together (those with a known size).
        let ring = cache.any_running.then(|| {
            let (got, total) = cache
                .rows
                .iter()
                .filter(|r| r.running)
                .filter_map(|r| r.rec.total_size.map(|t| (r.downloaded, t)))
                .fold((0u64, 0u64), |(g, t), (d, s)| (g + d.min(s), t + s));
            if total > 0 { got as f32 / total as f32 } else { 0.0 }
        });

        let out = ScrollArea::vertical()
            .drag_to_scroll(false)
            .auto_shrink([false, false])
            .max_height((ui.available_height() - card_h).max(80.0))
            .show(ui, |ui| {
                ui.add_space(6.0);
                let origin = ui.min_rect().top();
                let slot = ui.painter().add(Shape::Noop);
                let mut sel_rect = None;
                let mut track = |r: Option<Rect>, f: Filter, this: &App| {
                    if this.filter == f {
                        if let Some(r) = r {
                            sel_rect = Some(r);
                        }
                    }
                };

                let narrow = self.nav_narrow;
                section(ui, pal, tr("nav.library"), None, None, narrow);
                let library = [
                    (Filter::All, Icon::NavAll, tr("nav.all"), all, pal.text_dim, false),
                    (Filter::Active, Icon::NavDown, tr("nav.downloading"), active, pal.accent, any_active),
                    (Filter::Completed, Icon::NavDone, tr("nav.completed"), done, pal.success, false),
                    (Filter::Unfinished, Icon::NavWaiting, tr("nav.unfinished"), unfinished, pal.warning, false),
                ];
                for (filter, icon, label, count, color, live) in library {
                    let r = self.nav_item(ui, pal, NavItem { filter, icon, label, count, color, live, visible: true, tip: None, ring: (filter == Filter::Active).then_some(ring).flatten(), sub: None }, now);
                    track(r, filter, self);
                }

                section(ui, pal, tr("nav.categories"), None, None, narrow);
                for c in Category::ALL {
                    let count = cache.counts.categories.get(&c).copied().unwrap_or(0);
                    let filter = Filter::Category(c);
                    let item = NavItem {
                        filter,
                        icon: cat_icon(c),
                        label: c.label(),
                        count,
                        color: theme::category_color(c),
                        live: false,
                        visible: count > 0 || self.filter == filter,
                        tip: None,
                        ring: None,
                        sub: None,
                    };
                    let r = self.nav_item(ui, pal, item, now);
                    track(r, filter, self);
                }

                let (gear, plus) = section(ui, pal, tr("nav.queues"), Some(tr("nav.manage_queues")), Some(tr("nav.add_queue")), narrow);
                if gear {
                    self.actions.push(Action::OpenQueues);
                }
                if plus {
                    // A new queue, opened in the Queues dialog ready to name.
                    let n = self.queues.len() + 1;
                    let id = self.engine.add_queue(&trf("q.new_name", &[("n", &n)]));
                    self.queues = self.engine.queues();
                    self.queue_dialog = Some(super::dialogs::QueueDialog::new(id));
                }
                for q in self.queues.clone() {
                    let count = cache.counts.queues.get(&q.id).copied().unwrap_or(0);
                    let filter = Filter::Queue(q.id);
                    let tip = (q.speed_limit_kbps > 0)
                        .then(|| trf("q.limit_on", &[("speed", &util::format_speed(q.speed_limit_kbps as f64 * 1024.0))]));
                    // Under the name: running, when it starts, or its limit.
                    let sub = if q.active {
                        let running = cache.rows.iter().filter(|r| r.running && r.rec.queue_id == Some(q.id)).count();
                        Some(trf("q.sub_running", &[("n", &running), ("max", &q.max_concurrent.max(1))]))
                    } else if q.schedule.enabled {
                        Some(trf("q.sub_starts", &[("time", &format!("{:02}:{:02}", q.schedule.start_h, q.schedule.start_m))]))
                    } else if q.speed_limit_kbps > 0 {
                        Some(trf("q.sub_limit", &[("speed", &util::format_speed(q.speed_limit_kbps as f64 * 1024.0))]))
                    } else {
                        None
                    };
                    let item = NavItem { filter, icon: Icon::NavQueue, label: q.display_name(), count, color: pal.accent, live: q.active, visible: true, tip, ring: None, sub };
                    let r = self.nav_item(ui, pal, item, now);
                    track(r, filter, self);
                }
                ui.add_space(12.0);

                // Sliding selection indicator, painted beneath the items.
                if let Some(sr) = sel_rect {
                    let top = origin + anim::smooth(&ctx, Id::new("nav_ind"), sr.top() - origin, 16.0);
                    let h = anim::smooth(&ctx, Id::new("nav_ind_h"), sr.height(), 16.0);
                    let rect = Rect::from_min_size(pos2(sr.left(), top), vec2(sr.width(), h));
                    ui.painter().set(
                        slot,
                        Shape::Vec(vec![
                            Shape::rect_filled(rect, 8.0, pal.accent_soft),
                            Shape::rect_filled(
                                Rect::from_min_size(pos2(rect.left(), rect.top() + 8.0), vec2(3.0, rect.height() - 16.0)),
                                2.0,
                                pal.accent,
                            ),
                        ]),
                    );
                }
            });
        self.nav_content_h = out.content_size.y;
        if card_h > 0.0 {
            self.usage_card(ui, pal, card_h);
        }
    }

    /// At the bottom: today's and this month's downloaded amount over a week of small bars.
    /// Opens the usage page.
    fn usage_card(&mut self, ui: &mut Ui, pal: &Palette, h: f32) {
        let avail = ui.available_rect_before_wrap();
        let rect = Rect::from_min_max(pos2(avail.left() + 4.0, avail.bottom() - h + 6.0), pos2(avail.right() - 4.0, avail.bottom() - 6.0));
        if rect.height() < 30.0 {
            return;
        }
        let id = Id::new("usage_card");
        let resp = ui.interact(rect, id, Sense::click());
        let (today, month) = self.engine.usage();
        let spoken = format!("{}. {}", trf("brand.today", &[("size", &util::format_size(today))]), trf("brand.month", &[("size", &util::format_size(month))]));
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &spoken));
        let hover = anim::bool_anim(ui.ctx(), id.with("h"), resp.hovered(), 16.0);
        let p = ui.painter();
        p.rect_filled(rect, 10.0, lerp_color(pal.surface2, pal.row_hover, hover * 0.8));
        p.rect_stroke(rect, 10.0, egui::Stroke::new(1.0f32, pal.border), egui::StrokeKind::Inside);
        if resp.has_focus() {
            widgets::focus_ring(p, rect, 10.0, pal);
        }
        let x = rect.left() + 12.0;
        paint_text(p, pos2(x, rect.top() + 16.0), Align2::LEFT_CENTER, &trf("brand.today", &[("size", &util::format_size(today))]), 12.5, pal.text, rect.width() - 90.0);
        paint_text(p, pos2(x, rect.top() + 34.0), Align2::LEFT_CENTER, &trf("brand.month", &[("size", &util::format_size(month))]), 11.0, pal.text_faint, rect.width() - 90.0);
        // The last 7 days, today on the right.
        let days = self.engine.usage_days(7);
        let max = days.iter().map(|d| d.1).max().unwrap_or(0).max(1) as f32;
        let (bw, gap) = (6.0, 3.0);
        let bars_w = days.len() as f32 * (bw + gap) - gap;
        let base = rect.bottom() - 11.0;
        let top = rect.top() + 11.0;
        for (k, (_, v)) in days.iter().enumerate() {
            let bx = rect.right() - 12.0 - bars_w + k as f32 * (bw + gap);
            let bh = ((*v as f32 / max) * (base - top)).max(2.0);
            let col = if k + 1 == days.len() { pal.accent } else { fade(pal.accent, 0.4) };
            p.rect_filled(Rect::from_min_max(pos2(bx, base - bh), pos2(bx + bw, base)), 2.0, col);
        }
        if resp.on_hover_text(tr("usage.hint")).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            self.usage_dialog = Some(super::dialogs::UsageDialog::new());
        }
    }

    fn nav_item(&mut self, ui: &mut Ui, pal: &Palette, item: NavItem, now: f64) -> Option<Rect> {
        let ctx = ui.ctx().clone();
        let id = Id::new(("nav", format!("{:?}", item.filter)));
        let shown = anim::bool_anim(&ctx, id.with("vis"), item.visible, 14.0);
        if shown < 0.01 {
            return None;
        }
        let item_h = if item.sub.is_some() && self.nav_narrow < 0.5 { ITEM_H + 12.0 } else { ITEM_H };
        let height = item_h * anim::ease_in_out(shown);
        let (_, full) = ui.allocate_space(vec2(ui.available_width(), height));
        let rect = Rect::from_min_size(full.min, vec2(full.width(), item_h));
        let painter = ui.painter().with_clip_rect(full.intersect(ui.clip_rect()));
        let resp = ui.interact(full, id, Sense::click());
        let selected = self.filter == item.filter;
        // Rows dragged over a queue: it lights up, and they move there when dropped.
        let drop_here = matches!(item.filter, Filter::Queue(_)) && self.row_drag.is_some() && resp.contains_pointer();
        if let (true, Filter::Queue(q)) = (drop_here, item.filter) {
            self.drop_queue = Some(q);
        }
        let drop_t = anim::bool_anim(&ctx, id.with("drop"), drop_here, 16.0);
        resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, selected, format!("{}, {}", item.label, item.count)));
        let hover = anim::bool_anim(&ctx, id.with("h"), resp.hovered(), 18.0);
        let s = anim::bool_anim(&ctx, id.with("s"), selected, 14.0);
        let alpha = shown;
        if hover > 0.01 && !selected {
            painter.rect_filled(rect, 8.0, fade(pal.row_hover, hover * 1.6 * alpha));
        }
        if resp.has_focus() {
            super::widgets::focus_ring(&painter, rect.shrink(1.0), 8.0, pal);
        }
        // Narrow window: icon centred, label and count fold away (the tooltip names it).
        let n = self.nav_narrow;
        let wide = 1.0 - n;
        let nudge = (hover * 2.0 + s * 2.0) * wide;
        let icon_at = pos2(egui::lerp(rect.left() + 18.0..=rect.center().x, n) + nudge, rect.center().y);
        // A thin ring around the icon fills with the running downloads' overall progress.
        let ring_vis = anim::bool_anim(&ctx, id.with("ring"), item.ring.is_some(), 8.0);
        if ring_vis > 0.01 {
            let frac = anim::smooth_live(&ctx, id.with("ring_p"), item.ring.unwrap_or(1.0), 3.0).clamp(0.0, 1.0);
            let r = 10.5;
            painter.circle_stroke(icon_at, r, egui::Stroke::new(1.6f32, fade(pal.track, ring_vis * alpha)));
            if frac > 0.002 {
                let steps = (48.0 * frac).ceil().max(2.0) as usize;
                let pts: Vec<egui::Pos2> = (0..=steps)
                    .map(|k| {
                        let a = -std::f32::consts::FRAC_PI_2 + std::f32::consts::TAU * frac * k as f32 / steps as f32;
                        icon_at + egui::vec2(a.cos(), a.sin()) * r
                    })
                    .collect();
                painter.add(egui::Shape::line(pts, egui::Stroke::new(1.8f32, fade(pal.accent, ring_vis * alpha))));
            }
        }
        if drop_t > 0.01 {
            painter.rect_filled(rect.shrink(1.0), 8.0, fade(pal.accent_soft, drop_t));
            painter.rect_stroke(rect.shrink(1.0), 8.0, egui::Stroke::new(1.5f32, fade(pal.accent, drop_t)), egui::StrokeKind::Inside);
        }
        widgets::paint_icon_anim(&painter, icon_at, 15.0 * widgets::press_pop(&ctx, &resp), item.icon, fade(lerp_color(fade(item.color, 0.85), item.color, s), alpha), hover, 0.0);
        // The count rolls smoothly towards its new value.
        let count = anim::smooth(&ctx, id.with("cnt"), item.count as f32, 9.0).round() as i64;
        let galley = painter.layout_no_wrap(count.to_string(), FontId::proportional(11.0), pal.text_faint);
        // The pill pops briefly when its count goes up (e.g. Completed, as a download finishes).
        let popped_at = ctx.data_mut(|d| {
            let st = d.get_temp_mut_or_insert_with(id.with("pop"), || (item.count, f64::NEG_INFINITY));
            if item.count > st.0 {
                st.1 = now;
            }
            st.0 = item.count;
            st.1
        });
        let pt = ((now - popped_at) / 0.5).clamp(0.0, 1.0) as f32;
        let bump = if anim::enabled() { (1.0 - pt) * (1.0 - pt) } else { 0.0 };
        if bump > 0.0 {
            ctx.request_repaint();
        }
        let pill = Rect::from_center_size(
            pos2(rect.right() - 8.0 - (galley.size().x + 12.0) / 2.0, rect.center().y),
            vec2(galley.size().x + 12.0, 18.0),
        )
        .expand(3.0 * bump);

        // The label gets all the room up to the count pill (and the live dot, if shown).
        let label_x = rect.left() + 38.0 + nudge;
        let label_end = pill.left() - if item.live { 20.0 } else { 8.0 };
        let label_col = fade(lerp_color(pal.text_dim, pal.text, s.max(hover)), alpha * wide);
        // A zero count says nothing; it fades away (kept on the selected item).
        let pill_a = anim::bool_anim(&ctx, id.with("pill"), item.count > 0 || selected, 10.0);
        if wide > 0.01 && label_end > label_x {
            let (ly, sub_y) = match &item.sub {
                Some(_) => (rect.center().y - 7.0, rect.center().y + 9.0),
                None => (rect.center().y, 0.0),
            };
            paint_text(&painter, pos2(label_x, ly), Align2::LEFT_CENTER, item.label, 14.0, label_col, label_end - label_x);
            if let Some(sub) = &item.sub {
                paint_text(&painter, pos2(label_x, sub_y), Align2::LEFT_CENTER, sub, 11.0, fade(pal.text_faint, alpha * wide), label_end - label_x);
            }
            if pill_a > 0.01 {
                painter.rect_filled(pill, 5.0, fade(lerp_color(lerp_color(pal.surface2, pal.surface, s), pal.accent_soft, bump), alpha * wide * pill_a));
                painter.galley(pill.center() - galley.size() / 2.0, galley, fade(pal.text_faint, alpha * wide * pill_a));
            }
        }

        if item.live {
            let d = pos2(pill.left() - 10.0, rect.center().y).lerp(pos2(rect.center().x + 10.0, rect.top() + 8.0), n);
            if anim::enabled() {
                // No repaint request here: the app already redraws every frame while downloading,
                // and an idle app should not spin just to animate a dot.
                let p = ((now * 0.9) % 1.0) as f32;
                widgets::dot(&painter, d, 3.0 + 5.0 * p, fade(pal.success, 0.45 * (1.0 - p)));
            }
            widgets::dot(&painter, d, 3.0, pal.success);
        }

        // Keyboard: the arrow keys move the focus along the sidebar (egui does that for focused
        // widgets); Enter or Space opens the focused item.
        if resp.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter) || i.key_pressed(egui::Key::Space)) {
            self.filter = item.filter;
        }
        if resp.clicked() {
            self.filter = item.filter;
        }
        let resp = match (&item.tip, n > 0.5) {
            (Some(t), true) => resp.on_hover_text(format!("{}  ({})\n{t}", item.label, item.count)),
            (Some(t), false) => resp.on_hover_text(t),
            (None, true) => resp.on_hover_text(format!("{}  ({})", item.label, item.count)),
            (None, false) => resp,
        };
        resp.on_hover_cursor(egui::CursorIcon::PointingHand);
        (shown > 0.99).then_some(rect)
    }
}

/// Section heading; with `action_tip` it gets a gear button and returns true when clicked.
/// In a narrow window (`narrow` 1) the heading becomes a short divider and the button hides.
/// Section heading. With `action_tip` it gets a gear button, with `add_tip` a "+" beside it;
/// returns whether each was clicked. In a narrow window (`narrow` 1) the heading becomes a
/// short divider and the buttons hide.
fn section(ui: &mut Ui, pal: &Palette, title: &str, action_tip: Option<&str>, add_tip: Option<&str>, narrow: f32) -> (bool, bool) {
    ui.add_space(8.0);
    let (r, head) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::hover());
    head.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, title));
    let wide = 1.0 - narrow;
    if wide > 0.01 {
        ui.painter().text(
            pos2(r.left() + 8.0, r.center().y),
            Align2::LEFT_CENTER,
            title.to_uppercase(),
            FontId::proportional(11.0),
            fade(pal.text_faint, wide),
        );
    }
    if narrow > 0.01 {
        let half = 10.0;
        ui.painter().hline((r.center().x - half)..=(r.center().x + half), r.center().y, egui::Stroke::new(1.0f32, fade(pal.border, narrow)));
    }
    if narrow > 0.5 {
        return (false, false);
    }
    let button = |x: f32, tip: &str, key: &str, draw: &dyn Fn(&egui::Painter, egui::Pos2, f32, Color32)| -> bool {
        let br = Rect::from_center_size(pos2(x, r.center().y), vec2(22.0, 22.0));
        let id = Id::new(("section_btn", title, key));
        let resp = ui.interact(br, id, Sense::click());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, tip));
        let h = anim::bool_anim(ui.ctx(), id.with("h"), resp.hovered(), 16.0);
        let painter = ui.painter();
        painter.rect_filled(br, 6.0, fade(pal.row_hover, h * 1.6));
        if resp.has_focus() {
            super::widgets::focus_ring(painter, br, 6.0, pal);
        }
        draw(painter, br.center(), h, lerp_color(pal.text_faint, pal.accent, h));
        resp.on_hover_text(tip).clicked()
    };
    let gear = action_tip.is_some_and(|tip| {
        button(r.right() - 12.0, tip, "gear", &|p, c, h, col| super::widgets::paint_icon_anim(p, c, 12.0, Icon::Gear, col, h, 0.0))
    });
    let plus = add_tip.is_some_and(|tip| {
        button(r.right() - 36.0, tip, "add", &|p, c, h, col| {
            // The plus turns a quarter on hover, like the Add button's.
            let a = h * std::f32::consts::FRAC_PI_2;
            let (s, co) = a.sin_cos();
            let rot = |x: f32, y: f32| c + vec2(x * co - y * s, x * s + y * co);
            let st = egui::Stroke::new(1.6f32, col);
            p.line_segment([rot(-5.0, 0.0), rot(5.0, 0.0)], st);
            p.line_segment([rot(0.0, -5.0), rot(0.0, 5.0)], st);
        })
    });
    (gear, plus)
}

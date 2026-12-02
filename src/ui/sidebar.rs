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
    icon: &'a str,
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

        let c = &cache.counts;
        let (all, active, done, unfinished) = (c.all, c.active, c.done, c.unfinished);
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

        ScrollArea::vertical()
            .drag_to_scroll(false)
            .auto_shrink([false, false])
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
                section(ui, pal, tr("nav.library"), None, narrow);
                let library = [
                    (Filter::All, "☰", tr("nav.all"), all, pal.text_dim, false),
                    (Filter::Active, "⬇", tr("nav.downloading"), active, pal.accent, any_active),
                    (Filter::Completed, "✔", tr("nav.completed"), done, pal.success, false),
                    (Filter::Unfinished, "⏳", tr("nav.unfinished"), unfinished, pal.warning, false),
                ];
                for (filter, icon, label, count, color, live) in library {
                    let r = self.nav_item(ui, pal, NavItem { filter, icon, label, count, color, live, visible: true, tip: None, ring: (filter == Filter::Active).then_some(ring).flatten() }, now);
                    track(r, filter, self);
                }

                section(ui, pal, tr("nav.categories"), None, narrow);
                for c in Category::ALL {
                    let count = cache.counts.categories.get(&c).copied().unwrap_or(0);
                    let filter = Filter::Category(c);
                    let item = NavItem {
                        filter,
                        icon: c.icon(),
                        label: c.label(),
                        count,
                        color: theme::category_color(c),
                        live: false,
                        visible: count > 0 || self.filter == filter,
                        tip: None,
                        ring: None,
                    };
                    let r = self.nav_item(ui, pal, item, now);
                    track(r, filter, self);
                }

                if section(ui, pal, tr("nav.queues"), Some(tr("nav.manage_queues")), narrow) {
                    self.actions.push(Action::OpenQueues);
                }
                for q in self.queues.clone() {
                    let count = cache.counts.queues.get(&q.id).copied().unwrap_or(0);
                    let filter = Filter::Queue(q.id);
                    let tip = (q.speed_limit_kbps > 0)
                        .then(|| trf("q.limit_on", &[("speed", &util::format_speed(q.speed_limit_kbps as f64 * 1024.0))]));
                    let item = NavItem { filter, icon: "☰", label: q.display_name(), count, color: pal.accent, live: q.active, visible: true, tip, ring: None };
                    let r = self.nav_item(ui, pal, item, now);
                    track(r, filter, self);
                }
                ui.add_space(12.0);

                // Sliding selection indicator, painted beneath the items.
                if let Some(sr) = sel_rect {
                    let top = origin + anim::smooth(&ctx, Id::new("nav_ind"), sr.top() - origin, 16.0);
                    let rect = Rect::from_min_size(pos2(sr.left(), top), vec2(sr.width(), ITEM_H));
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
    }

    fn nav_item(&mut self, ui: &mut Ui, pal: &Palette, item: NavItem, now: f64) -> Option<Rect> {
        let ctx = ui.ctx().clone();
        let id = Id::new(("nav", format!("{:?}", item.filter)));
        let shown = anim::bool_anim(&ctx, id.with("vis"), item.visible, 14.0);
        if shown < 0.01 {
            return None;
        }
        let height = ITEM_H * anim::ease_in_out(shown);
        let (_, full) = ui.allocate_space(vec2(ui.available_width(), height));
        let rect = Rect::from_min_size(full.min, vec2(full.width(), ITEM_H));
        let painter = ui.painter().with_clip_rect(full.intersect(ui.clip_rect()));
        let resp = ui.interact(full, id, Sense::click());
        let selected = self.filter == item.filter;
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
        painter.text(
            icon_at,
            Align2::CENTER_CENTER,
            item.icon,
            FontId::proportional(14.0),
            fade(lerp_color(fade(item.color, 0.85), item.color, s), alpha),
        );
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
        if wide > 0.01 && label_end > label_x {
            paint_text(&painter, pos2(label_x, rect.center().y), Align2::LEFT_CENTER, item.label, 14.0, label_col, label_end - label_x);
            painter.rect_filled(pill, 5.0, fade(lerp_color(lerp_color(pal.surface2, pal.surface, s), pal.accent_soft, bump), alpha * wide));
            painter.galley(pill.center() - galley.size() / 2.0, galley, fade(pal.text_faint, alpha * wide));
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
fn section(ui: &mut Ui, pal: &Palette, title: &str, action_tip: Option<&str>, narrow: f32) -> bool {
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
        return false;
    }
    let Some(tip) = action_tip else { return false };
    let br = Rect::from_center_size(pos2(r.right() - 12.0, r.center().y), vec2(22.0, 22.0));
    let id = Id::new(("section_btn", title));
    let resp = ui.interact(br, id, Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, tip));
    let h = anim::bool_anim(ui.ctx(), id.with("h"), resp.hovered(), 16.0);
    let painter = ui.painter();
    painter.rect_filled(br, 6.0, fade(pal.row_hover, h * 1.6));
    if resp.has_focus() {
        super::widgets::focus_ring(painter, br, 6.0, pal);
    }
    super::widgets::paint_icon_anim(painter, br.center(), 12.0, Icon::Gear, lerp_color(pal.text_faint, pal.accent, h), h, 0.0);
    resp.on_hover_text(tip).clicked()
}

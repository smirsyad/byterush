use super::anim;
use super::app::{status_color, Action, App, RowCache, RowData};
use super::theme::{self, Palette};
use super::widgets::{self, icon_button, paint_text, Icon, Kind};
use crate::i18n::{tr, trf};
use crate::model::Status;
use crate::util;
use egui::{pos2, vec2, Align, Align2, Context, Frame, Id, Layout, Rect, Stroke, Ui, UiBuilder};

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
                    let (history, since) = cache
                        .item(row.id)
                        .map(|it| {
                            let st = it.stats.lock();
                            (st.history.clone(), st.last_sample.map_or(1.0, |t| t.elapsed().as_secs_f32()))
                        })
                        .unwrap_or_default();
                    self.details_content(ui, pal, row, &history, since);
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

    fn details_content(&mut self, ui: &mut Ui, pal: &Palette, row: &RowData, history: &std::collections::VecDeque<f32>, since_sample: f32) {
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
        paint_text(&painter, pos2(ic.x + 34.0, area.top() + 2.0), Align2::LEFT_TOP, &row.rec.file_name, 16.0, pal.text, left_w - 60.0);
        let scol = anim::smooth_color(&ctx, Id::new(("dsc", row.id)), status_color(pal, row), 8.0);
        let pulse = (row.rec.status == Status::Downloading && anim::enabled()).then(|| ((now * 0.9) % 1.0) as f32);
        widgets::paint_badge(&painter, pos2(ic.x + 34.0, area.top() + 37.0), row.status_text(), scol, 1.0, pulse);

        let y0 = area.top() + 62.0;
        let label_w = 78.0;
        let kv = |y: f32, k: &str, v: &str| {
            paint_text(&painter, pos2(area.left(), y), Align2::LEFT_TOP, k, 12.0, pal.text_faint, label_w - 6.0);
            paint_text(&painter, pos2(area.left() + label_w, y), Align2::LEFT_TOP, v, 12.0, pal.text_dim, left_w - label_w - 4.0);
        };
        kv(y0, tr("det.link"), &row.rec.url);
        kv(y0 + 19.0, tr("det.saved_to"), &row.rec.path().display().to_string());
        if let Status::Failed(e) = &row.rec.status {
            paint_text(&painter, pos2(area.left(), y0 + 38.0), Align2::LEFT_TOP, e, 12.0, pal.danger, left_w);
        }

        let btn_rect = Rect::from_min_size(pos2(area.left(), y0 + 58.0), vec2(left_w + 120.0, 36.0));
        ui.scope_builder(UiBuilder::new().max_rect(btn_rect).layout(Layout::left_to_right(Align::Center)), |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if row.running {
                if widgets::button(ui, pal, &format!("⏸  {}", tr("det.pause")), Kind::Secondary, true).clicked() {
                    self.actions.push(Action::Pause(vec![row.id]));
                }
            } else if !completed {
                let label = tr(if row.is_failed() { "det.retry" } else { "det.resume" });
                if widgets::button(ui, pal, &format!("▶  {label}"), Kind::Primary, true).clicked() {
                    self.actions.push(Action::Start(vec![row.id]));
                }
            } else if widgets::button(ui, pal, tr("det.open"), Kind::Primary, true).clicked() {
                self.actions.push(Action::OpenFile(row.id));
            }
            if widgets::button(ui, pal, &format!("📁  {}", tr("det.folder")), Kind::Secondary, true).clicked() {
                self.actions.push(Action::OpenFolder(row.id));
            }
            if widgets::button(ui, pal, &format!("🔗  {}", tr("det.copy")), Kind::Ghost, true).clicked() {
                self.actions.push(Action::CopyLink(vec![row.id]));
            }
        });

        // Stats grid
        let sx = area.left() + left_w + 28.0;
        let col_w = 132.0;
        let dl = row.downloaded;
        let parts_left = row.rec.segments.iter().filter(|s| !s.is_done()).count();
        let max = row.rec.connections;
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
            paint_text(&painter, pos2(cx, cy), Align2::LEFT_TOP, k, 11.0, pal.text_faint, col_w - 8.0);
            paint_text(&painter, pos2(cx, cy + 15.0), Align2::LEFT_TOP, v, 14.0, pal.text, col_w - 8.0);
        }

        // Speed graph (leaves room for the hide button in the corner)
        let gx = sx + col_w * 2.0 + 12.0;
        let graph = Rect::from_min_max(pos2(gx, area.top()), pos2(area.right() - 32.0, area.top() + 154.0 + extra));
        if graph.width() > 140.0 {
            widgets::paint_graph(&painter, &ctx, Id::new(("graph", row.id)), graph, history, since_sample, pal, row.running, now);
        }

        // Segment map
        let seg_top = area.top() + 172.0 + extra;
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

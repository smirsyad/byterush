use super::anim::{self, fade};
use super::theme::Palette;
use super::widgets::paint_text;
use egui::{pos2, vec2, Align2, Context, FontId, Id, LayerId, Order, Rect, Stroke, StrokeKind};

#[derive(Clone, Copy, PartialEq)]
pub enum ToastKind {
    Info,
    Success,
    Error,
}

struct Toast {
    id: u64,
    text: String,
    kind: ToastKind,
    born: f64,
    dismissed: Option<f64>,
}

#[derive(Default)]
pub struct Toasts {
    list: Vec<Toast>,
    next: u64,
}

const LIFE: f64 = 4.5;
const W: f32 = 350.0;
const H: f32 = 58.0;

impl Toasts {
    pub fn push(&mut self, text: impl Into<String>, kind: ToastKind, now: f64) {
        self.next += 1;
        self.list.push(Toast { id: self.next, text: text.into(), kind, born: now, dismissed: None });
        let live = self.list.iter().filter(|t| t.dismissed.is_none()).count();
        if live > 4 {
            if let Some(t) = self.list.iter_mut().find(|t| t.dismissed.is_none()) {
                t.dismissed = Some(now);
            }
        }
    }

    pub fn show(&mut self, ctx: &Context, pal: &Palette, now: f64) {
        for t in &mut self.list {
            if t.dismissed.is_none() && now - t.born > LIFE {
                t.dismissed = Some(now);
            }
        }
        self.list
            .retain(|t| t.dismissed.is_none_or(|d| anim::progress(now, d, 0.35) < 1.0));
        if self.list.is_empty() {
            return;
        }
        super::anim::request_frame(ctx);

        let painter = ctx.layer_painter(LayerId::new(Order::Tooltip, Id::new("toasts")));
        let screen = ctx.screen_rect();
        let (clicked, pointer) = ctx.input(|i| (i.pointer.primary_clicked(), i.pointer.interact_pos()));
        let mut y = screen.bottom() - 44.0;

        for t in self.list.iter_mut().rev() {
            let inn = anim::ease_out_back(anim::progress(now, t.born, 0.5));
            let out = t.dismissed.map_or(0.0, |d| anim::ease_in_out(anim::progress(now, d, 0.35)));
            let target = y - H;
            y -= (H + 10.0) * (1.0 - out);
            // Toasts restack smoothly when one above or below leaves.
            let sy = anim::smooth(ctx, Id::new(("toast_y", t.id)), target, 14.0);
            let x = screen.right() - 16.0 - W + (1.0 - inn) * (W + 40.0) + out * (W + 40.0);
            let alpha = anim::progress(now, t.born, 0.2) * (1.0 - out);
            let rect = Rect::from_min_size(pos2(x, sy), vec2(W, H));

            let col = match t.kind {
                ToastKind::Info => pal.accent,
                ToastKind::Success => pal.success,
                ToastKind::Error => pal.danger,
            };
            let icon = match t.kind {
                ToastKind::Info => "ℹ",
                ToastKind::Success => "✔",
                ToastKind::Error => "⚠",
            };
            painter.rect_filled(rect.translate(vec2(0.0, 6.0)).expand(2.0), 14.0, fade(pal.shadow, 0.5 * alpha));
            painter.rect_filled(rect, 12.0, fade(pal.surface, alpha));
            painter.rect_stroke(rect, 12.0, Stroke::new(1.0f32, fade(pal.border, alpha)), StrokeKind::Inside);
            let ic = pos2(rect.left() + 28.0, rect.center().y);
            super::widgets::dot(&painter, ic, 15.0, fade(col, 0.18 * alpha));
            painter.text(ic, Align2::CENTER_CENTER, icon, FontId::proportional(14.0), fade(col, alpha));
            paint_text(&painter, pos2(rect.left() + 54.0, rect.center().y), Align2::LEFT_CENTER, &t.text, 13.0, fade(pal.text, alpha), W - 70.0);

            if t.dismissed.is_none() {
                let life = (1.0 - (now - t.born) / LIFE).clamp(0.0, 1.0) as f32;
                let bar = Rect::from_min_size(pos2(rect.left() + 14.0, rect.bottom() - 5.0), vec2((W - 28.0) * life, 2.0));
                painter.rect_filled(bar, 1.0, fade(col, 0.6 * alpha));
                if clicked && pointer.is_some_and(|p| rect.contains(p)) {
                    t.dismissed = Some(now);
                }
            }
        }
    }
}

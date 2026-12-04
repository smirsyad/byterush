//! Custom animated widgets and painters.

use super::anim::{self, fade, lerp_color, mix};
use super::theme::Palette;
use crate::engine::HISTORY_LEN;
use crate::model::Segment;
use crate::util;
use egui::epaint::Mesh;
use egui::text::{LayoutJob, TextWrapping};
use egui::{
    pos2, vec2, Align2, Color32, Context, CursorIcon, FontId, Id, Painter, Pos2, Rect, Response,
    Sense, Shape, Stroke, StrokeKind, TextFormat, Ui,
};
use std::collections::VecDeque;

/// A small vector check mark (`ok`) or cross centred on `c`, `s` wide. Drawn instead of a ✔/✖
/// glyph, which comes from a fallback font with a taller line and nudges nearby text off its
/// baseline.
pub fn paint_mark(painter: &Painter, c: Pos2, s: f32, ok: bool, color: Color32) {
    let stroke = Stroke::new((s * 0.17).max(1.4), color);
    if ok {
        let pts = vec![c + vec2(-0.42 * s, 0.02 * s), c + vec2(-0.12 * s, 0.3 * s), c + vec2(0.42 * s, -0.3 * s)];
        painter.add(Shape::line(pts, stroke));
    } else {
        let d = 0.3 * s;
        painter.line_segment([c + vec2(-d, -d), c + vec2(d, d)], stroke);
        painter.line_segment([c + vec2(-d, d), c + vec2(d, -d)], stroke);
    }
}

/// Paints single-line text, truncated with an ellipsis at `max_w`. Returns the text rect.
pub fn paint_text(
    painter: &Painter,
    pos: Pos2,
    align: Align2,
    text: &str,
    size: f32,
    color: Color32,
    max_w: f32,
) -> Rect {
    let mut job =
        LayoutJob::single_section(text.to_owned(), TextFormat::simple(FontId::proportional(size), color));
    job.wrap = TextWrapping {
        max_width: max_w.max(1.0),
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    let galley = painter.layout_job(job);
    let pos = pos + vec2(0.0, if align.y() == egui::Align::Center { text_center_dy(painter.ctx(), size) } else { 0.0 });
    let rect = align.anchor_size(pos, galley.size());
    painter.galley(rect.min, galley, color);
    rect
}

/// How far to move text that is centred on a line (`Align::Center` vertically) so its letters,
/// not its line box, sit on that line: the line box includes room for descenders below and
/// accents above, which leaves the letters a pixel or so low beside an icon. Measured from the
/// font's own "H" at `size`, cached per size.
pub fn text_center_dy(ctx: &egui::Context, size: f32) -> f32 {
    let key = Id::new("text_center_dy");
    let k = (size * 10.0).round() as u32;
    if let Some(v) = ctx.data(|d| d.get_temp::<std::collections::HashMap<u32, f32>>(key)).and_then(|m| m.get(&k).copied()) {
        return v;
    }
    let galley = ctx.fonts(|f| f.layout_no_wrap("H".into(), FontId::proportional(size), Color32::WHITE));
    let v = galley
        .rows
        .first()
        .and_then(|row| row.glyphs.first())
        .map(|g| {
            let top = g.pos.y + g.uv_rect.offset.y;
            let cap_center = top + g.uv_rect.size.y / 2.0;
            (galley.size().y / 2.0 - cap_center).clamp(-3.0, 3.0)
        })
        .unwrap_or(0.0);
    ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<std::collections::HashMap<u32, f32>>(key).insert(k, v);
    });
    v
}

/// Names a widget for screen readers (a text field or number box whose visible label sits
/// beside it). Returns the response, so it can wrap `ui.add(...)`.
pub fn named(resp: Response, name: &str) -> Response {
    let name = name.to_string();
    resp.ctx.accesskit_node_builder(resp.id, |n| n.set_label(name));
    resp
}

/// A slider with its number box, both named for screen readers. (egui's own number box can
/// only be named through a text label after the slider, which would repeat the label beside it.)
pub fn named_slider<N: egui::emath::Numeric>(
    ui: &mut Ui,
    value: &mut N,
    range: std::ops::RangeInclusive<N>,
    name: &str,
    slider: impl FnOnce(egui::Slider) -> egui::Slider,
    number: impl FnOnce(egui::DragValue) -> egui::DragValue,
) -> Response {
    let s = ui.add(slider(egui::Slider::new(value, range.clone()).show_value(false)));
    let s = named(s, name);
    let v = ui.add(number(egui::DragValue::new(value).range(range)));
    let v = named(v, name);
    s.union(v)
}

/// Gives painted text a name for screen readers: an invisible label over `rect`.
pub fn a11y_label(ui: &Ui, rect: Rect, id: Id, text: impl Into<String>) {
    let text = text.into();
    ui.interact(rect, id, Sense::hover())
        .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, &text));
}

/// An icon's reaction to the pointer: smaller while pressed, a short overshoot just after a
/// click. Returns the factor for its size (1 at rest).
pub fn press_pop(ctx: &egui::Context, resp: &Response) -> f32 {
    let id = resp.id.with("pop");
    let now = ctx.input(|i| i.time);
    if resp.clicked() {
        ctx.data_mut(|d| d.insert_temp(id, now));
    }
    let press = anim::bool_anim(ctx, id.with("press"), resp.is_pointer_button_down_on(), 30.0);
    let at = ctx.data(|d| d.get_temp::<f64>(id)).unwrap_or(f64::NEG_INFINITY);
    let t = anim::progress(now, at, 0.32);
    let pop = if t < 1.0 {
        ctx.request_repaint();
        (t * std::f32::consts::PI).sin() * (1.0 - t)
    } else {
        0.0
    };
    if !anim::enabled() {
        return 1.0;
    }
    1.0 - 0.12 * press + 0.28 * pop
}

/// A result mark appearing: 0 when it just appeared, 1 once settled (and always 1 for a mark
/// that was already there when first drawn). `state` is what the mark shows now.
pub fn appear_t(ctx: &egui::Context, id: Id, state: Option<bool>, now: f64) -> f32 {
    let (prev, since) = ctx.data_mut(|d| {
        let e = d.get_temp_mut_or_insert_with(id, || (state, f64::NEG_INFINITY));
        let prev = e.0;
        if prev.is_none() && state.is_some() {
            e.1 = now;
        }
        e.0 = state;
        (prev, e.1)
    });
    let _ = prev;
    let t = anim::progress(now, since, 0.55);
    if t < 1.0 {
        ctx.request_repaint();
    }
    t
}

/// Where `query` occurs in `text`, ignoring case (byte range into `text`). None for an empty
/// query, no match, or text whose lowercase form doesn't line up byte for byte.
pub fn find_ignore_case(text: &str, query: &str) -> Option<(usize, usize)> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return None;
    }
    let lower = text.to_lowercase();
    if lower.len() != text.len() {
        return None;
    }
    let a = lower.find(&q)?;
    let b = a + q.len();
    (text.is_char_boundary(a) && text.is_char_boundary(b)).then_some((a, b))
}

/// `paint_text` with the part matching `query` highlighted (search results).
#[allow(clippy::too_many_arguments)]
pub fn paint_text_marked(
    painter: &Painter,
    pos: Pos2,
    align: Align2,
    text: &str,
    size: f32,
    color: Color32,
    max_w: f32,
    query: &str,
    mark: Color32,
) -> Rect {
    let Some((a, b)) = find_ignore_case(text, query) else {
        return paint_text(painter, pos, align, text, size, color, max_w);
    };
    let font = FontId::proportional(size);
    let plain = TextFormat::simple(font.clone(), color);
    let marked = TextFormat { font_id: font, color: mark, background: mark.gamma_multiply(0.2), ..Default::default() };
    let mut job = LayoutJob::default();
    job.append(&text[..a], 0.0, plain.clone());
    job.append(&text[a..b], 0.0, marked);
    job.append(&text[b..], 0.0, plain);
    job.wrap = TextWrapping { max_width: max_w.max(1.0), max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
    let galley = painter.layout_job(job);
    let pos = pos + vec2(0.0, if align.y() == egui::Align::Center { text_center_dy(painter.ctx(), size) } else { 0.0 });
    let rect = align.anchor_size(pos, galley.size());
    painter.galley(rect.min, galley, color);
    rect
}

// ---------------------------------------------------------------------------
// Buttons
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Primary,
    Secondary,
    Danger,
    Ghost,
}

static KEYBOARD_NAV: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether the user is navigating with the keyboard (Tab, arrows) rather than the mouse. Focus
/// outlines only show then, like :focus-visible on the web.
pub fn keyboard_nav() -> bool {
    KEYBOARD_NAV.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn set_keyboard_nav(on: bool) {
    KEYBOARD_NAV.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Accent outline around a keyboard-focused control.
pub fn focus_ring(painter: &Painter, rect: Rect, radius: f32, pal: &Palette) {
    if keyboard_nav() {
        painter.rect_stroke(rect.expand(2.0), radius + 2.0, Stroke::new(2.0f32, pal.accent), StrokeKind::Outside);
    }
}

pub fn button(ui: &mut Ui, pal: &Palette, text: &str, kind: Kind, enabled: bool) -> Response {
    button_with(ui, pal, None, text, kind, enabled)
}

/// A button with a drawn icon before its text (instead of an emoji, which sits off the text's
/// line and differs from font to font).
pub fn icon_text_button(ui: &mut Ui, pal: &Palette, icon: Icon, text: &str, kind: Kind, enabled: bool) -> Response {
    button_with(ui, pal, Some(icon), text, kind, enabled)
}

fn button_with(ui: &mut Ui, pal: &Palette, icon: Option<Icon>, text: &str, kind: Kind, enabled: bool) -> Response {
    let font = FontId::proportional(14.0);
    let width = ui
        .painter()
        .layout_no_wrap(text.to_owned(), font.clone(), pal.text)
        .size()
        .x;
    const ICON_W: f32 = 22.0;
    let size = vec2(width + 30.0 + if icon.is_some() { ICON_W } else { 0.0 }, 34.0);
    let (rect, resp) =
        ui.allocate_exact_size(size, if enabled { Sense::click() } else { Sense::hover() });
    // Screen readers (Narrator, NVDA) get the button's name.
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, text));
    let ctx = ui.ctx();
    let hover = anim::bool_anim(ctx, resp.id.with("h"), enabled && resp.hovered(), 16.0);
    let press = anim::bool_anim(ctx, resp.id.with("p"), enabled && resp.is_pointer_button_down_on(), 30.0);
    let en = anim::bool_anim(ctx, resp.id.with("e"), enabled, 9.0);
    let alpha = mix(0.4, 1.0, en);
    let r = rect.shrink(press * 1.5);

    let (base, hov, txt, stroke) = match kind {
        Kind::Primary => (pal.accent, lerp_color(pal.accent, Color32::WHITE, 0.14), pal.on_accent, None),
        Kind::Danger => (pal.danger, lerp_color(pal.danger, Color32::WHITE, 0.14), Color32::WHITE, None),
        Kind::Secondary => (
            pal.surface2,
            lerp_color(pal.surface2, pal.accent, 0.16),
            pal.text,
            Some(pal.border),
        ),
        Kind::Ghost => (
            Color32::TRANSPARENT,
            pal.row_hover,
            lerp_color(pal.text_dim, pal.text, hover),
            None,
        ),
    };
    let painter = ui.painter();
    if matches!(kind, Kind::Primary | Kind::Danger) && hover > 0.01 {
        painter.rect_filled(
            r.translate(vec2(0.0, 3.0)).expand(1.0),
            10.0,
            fade(base, 0.28 * hover * alpha),
        );
    }
    painter.rect_filled(r, 8.0, fade(lerp_color(base, hov, hover), alpha));
    if resp.has_focus() {
        focus_ring(painter, r, 8.0, pal);
    }
    if let Some(s) = stroke {
        painter.rect_stroke(
            r,
            8.0,
            Stroke::new(1.0f32, fade(lerp_color(s, pal.accent, hover * 0.6), alpha)),
            StrokeKind::Inside,
        );
    }
    let col = fade(txt, alpha);
    let text_c = r.center() + vec2(if icon.is_some() { ICON_W / 2.0 } else { 0.0 }, text_center_dy(ui.ctx(), 14.0));
    if let Some(icon) = icon {
        let ic = pos2(text_c.x - width / 2.0 - ICON_W / 2.0 - 1.0, r.center().y);
        paint_icon_anim(painter, ic, 14.0 * press_pop(ui.ctx(), &resp), icon, col, hover, 0.0);
    }
    painter.text(text_c, Align2::CENTER_CENTER, text, font, col);
    if enabled {
        resp.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        resp
    }
}

/// The left space a menu item leaves for its drawn icon, in spaces of the menu font.
pub fn menu_icon_pad(ui: &Ui) -> String {
    let font = egui::TextStyle::Button.resolve(ui.style());
    let sp = ui.fonts(|f| f.glyph_width(&font, ' ')).max(1.0);
    " ".repeat((24.0 / sp).ceil() as usize)
}

/// Draws a menu item's icon in the room `menu_icon_pad` left, centred on its text line.
pub fn menu_icon(ui: &Ui, resp: &Response, icon: Icon, col: Option<Color32>) {
    let pad = ui.spacing().button_padding.x;
    let v = ui.visuals();
    let col = col.unwrap_or(if !resp.enabled() {
        v.weak_text_color()
    } else if resp.hovered() || resp.has_focus() {
        v.widgets.hovered.fg_stroke.color
    } else {
        v.widgets.inactive.fg_stroke.color
    });
    let hover = anim::bool_anim(ui.ctx(), resp.id.with("icon_h"), resp.enabled() && (resp.hovered() || resp.has_focus()), 16.0);
    let size = 13.0 * press_pop(ui.ctx(), resp);
    paint_icon_anim(ui.painter(), pos2(resp.rect.left() + pad + 8.0, resp.rect.center().y), size, icon, col, hover, 0.0);
}

/// Animated on/off switch.
pub fn toggle(ui: &mut Ui, pal: &Palette, on: &mut bool) -> Response {
    let (rect, mut resp) = ui.allocate_exact_size(vec2(40.0, 22.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let ctx = ui.ctx();
    let t = anim::bool_anim(ctx, resp.id.with("t"), *on, 14.0);
    let hover = anim::bool_anim(ctx, resp.id.with("h"), resp.hovered(), 16.0);
    let painter = ui.painter();
    let off = lerp_color(pal.track, pal.text_faint, 0.45);
    painter.rect_filled(rect, 6.0, lerp_color(off, pal.accent, t));
    if resp.has_focus() {
        focus_ring(&painter, rect, 6.0, pal);
    }
    let x = mix(rect.left() + 11.0, rect.right() - 11.0, anim::ease_in_out(t));
    let c = pos2(x, rect.center().y);
    let r = 8.0 + hover * 0.8;
    let knob = Rect::from_center_size(c, vec2(2.0 * r, 2.0 * r));
    painter.rect_filled(knob.translate(vec2(0.0, 1.0)), 4.0, Color32::from_black_alpha(50));
    painter.rect_filled(knob, 4.0, Color32::WHITE);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// Rounded-square counterpart of `circle_filled`: side `2r`, corners about 28% of the side.
pub fn dot(painter: &Painter, center: Pos2, r: f32, color: Color32) {
    painter.rect_filled(Rect::from_center_size(center, vec2(2.0 * r, 2.0 * r)), r * 0.56, color);
}

/// Rounded-square counterpart of `circle_stroke`.
pub fn dot_stroke(painter: &Painter, center: Pos2, r: f32, stroke: Stroke) {
    painter.rect_stroke(Rect::from_center_size(center, vec2(2.0 * r, 2.0 * r)), r * 0.56, stroke, StrokeKind::Middle);
}

/// Segmented control with a sliding highlight. Returns true when the selection changed.
pub fn segmented(ui: &mut Ui, pal: &Palette, id: Id, options: &[&str], selected: &mut usize, width: f32) -> bool {
    segmented_with(ui, pal, id, options, None, selected, width)
}

/// `segmented` with a drawn icon before each label (it reacts to hover like the sidebar's).
pub fn segmented_icons(ui: &mut Ui, pal: &Palette, id: Id, options: &[&str], icons: &[Icon], selected: &mut usize, width: f32) -> bool {
    segmented_with(ui, pal, id, options, Some(icons), selected, width)
}

fn segmented_with(ui: &mut Ui, pal: &Palette, id: Id, options: &[&str], icons: Option<&[Icon]>, selected: &mut usize, width: f32) -> bool {
    let h = 34.0;
    let (rect, _) = ui.allocate_exact_size(vec2(width, h), Sense::hover());
    let n = options.len().max(1);
    let seg_w = width / n as f32;
    let pos = anim::smooth(ui.ctx(), id.with("pos"), *selected as f32, 14.0);
    let painter = ui.painter();
    painter.rect_filled(rect, 9.0, pal.input);
    painter.rect_stroke(rect, 9.0, Stroke::new(1.0f32, pal.border), StrokeKind::Inside);
    let ind = Rect::from_min_size(pos2(rect.left() + pos * seg_w, rect.top()), vec2(seg_w, h)).shrink(3.0);
    painter.rect_filled(ind, 7.0, pal.accent);
    let mut changed = false;
    for (i, opt) in options.iter().enumerate() {
        let r = Rect::from_min_size(pos2(rect.left() + i as f32 * seg_w, rect.top()), vec2(seg_w, h));
        let resp = ui.interact(r, id.with(i), Sense::click());
        let is_sel = *selected == i;
        resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::RadioButton, true, is_sel, *opt));
        if resp.has_focus() {
            focus_ring(ui.painter(), r.shrink(2.0), 7.0, pal);
        }
        if resp.clicked() && *selected != i {
            *selected = i;
            changed = true;
        }
        let closeness = (1.0 - (pos - i as f32).abs()).clamp(0.0, 1.0);
        let idle = if resp.hovered() { pal.text } else { pal.text_dim };
        let col = lerp_color(idle, pal.on_accent, closeness);
        match icons.and_then(|ics| ics.get(i)) {
            Some(&icon) => {
                // Icon and label centred together; the label on the cap-height centre line.
                let font = FontId::proportional(14.0);
                let tw = ui.painter().layout_no_wrap(opt.to_string(), font.clone(), col).size().x;
                let total = 14.0 + 7.0 + tw;
                let x0 = r.center().x - total / 2.0;
                let hover = anim::bool_anim(ui.ctx(), id.with(("ih", i)), resp.hovered(), 16.0);
                paint_icon_anim(ui.painter(), pos2(x0 + 7.0, r.center().y), 14.0, icon, col, hover, 0.0);
                let dy = text_center_dy(ui.ctx(), 14.0);
                ui.painter().text(pos2(x0 + 21.0, r.center().y + dy), Align2::LEFT_CENTER, opt, font, col);
            }
            None => {
                ui.painter().text(r.center(), Align2::CENTER_CENTER, opt, FontId::proportional(14.0), col);
            }
        }
    }
    changed
}

/// Pill-shaped toggle chip.
pub fn chip(ui: &mut Ui, pal: &Palette, id: Id, text: &str, selected: bool) -> Response {
    let font = FontId::proportional(12.0);
    let w = ui.painter().layout_no_wrap(text.to_owned(), font.clone(), pal.text).size().x + 24.0;
    let (rect, _) = ui.allocate_exact_size(vec2(w.max(44.0), 28.0), Sense::hover());
    let resp = ui.interact(rect, id, Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, selected, text));
    let ctx = ui.ctx();
    let s = anim::bool_anim(ctx, id.with("s"), selected, 14.0);
    let h = anim::bool_anim(ctx, id.with("h"), resp.hovered(), 16.0);
    let painter = ui.painter();
    let fill = lerp_color(lerp_color(pal.surface2, pal.row_hover, h), pal.accent, s);
    painter.rect_filled(rect, 7.0, fill);
    if resp.has_focus() {
        focus_ring(&painter, rect, 7.0, pal);
    }
    painter.rect_stroke(
        rect,
        7.0,
        Stroke::new(1.0f32, lerp_color(pal.border, pal.accent, s.max(h * 0.5))),
        StrokeKind::Inside,
    );
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        font,
        lerp_color(pal.text_dim, pal.on_accent, s),
    );
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

// ---------------------------------------------------------------------------
// Painters
// ---------------------------------------------------------------------------

/// Horizontal gradient band: transparent -> color -> transparent.
pub fn h_band(painter: &Painter, rect: Rect, color: Color32) {
    let mut mesh = Mesh::default();
    let c = rect.center().x;
    for (x, col) in [(rect.left(), Color32::TRANSPARENT), (c, color), (rect.right(), Color32::TRANSPARENT)] {
        mesh.colored_vertex(pos2(x, rect.top()), col);
        mesh.colored_vertex(pos2(x, rect.bottom()), col);
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(1, 3, 2);
    mesh.add_triangle(2, 3, 4);
    mesh.add_triangle(3, 5, 4);
    painter.add(Shape::mesh(mesh));
}

/// Progress bar with smoothed fill, a moving shimmer while active and an
/// indeterminate sweep when the total size is unknown.
#[allow(clippy::too_many_arguments)]
pub fn paint_progress(
    painter: &Painter,
    ctx: &Context,
    id: Id,
    rect: Rect,
    frac: Option<f32>,
    color: Color32,
    track: Color32,
    active: bool,
    time: f64,
    alpha: f32,
) {
    let rad = (rect.height() / 2.0).min(2.0);
    painter.rect_filled(rect, rad, fade(track, alpha));
    match frac {
        Some(f) => {
            let f = anim::smooth_live(ctx, id, f.clamp(0.0, 1.0), 5.0);
            if f <= 0.0005 {
                return;
            }
            let w = (rect.width() * f).max(rect.height());
            let fill = Rect::from_min_size(rect.min, vec2(w, rect.height()));
            if active {
                // Running: the brand gradient, laid over the whole bar and revealed as it fills.
                let clip = painter.with_clip_rect(fill.intersect(painter.clip_rect()));
                paint_brand_gradient(&clip, rect, alpha);
            } else {
                painter.rect_filled(fill, rad, fade(color, alpha));
            }
            if active && anim::enabled() {
                let period = 1.8;
                let phase = ((time % period) / period) as f32;
                let band = 50.0;
                let x = fill.left() - band + (fill.width() + band) * phase;
                let clip = painter.with_clip_rect(fill.intersect(painter.clip_rect()));
                h_band(
                    &clip,
                    Rect::from_min_max(pos2(x, fill.top()), pos2(x + band, fill.bottom())),
                    fade(Color32::from_white_alpha(110), alpha),
                );
            }
        }
        None => {
            if active {
                let t = ((time * 0.7) % 1.0) as f32;
                let p = anim::ease_in_out(if t < 0.5 { t * 2.0 } else { 2.0 - t * 2.0 });
                let w = rect.width() * 0.3;
                let x = rect.left() + (rect.width() - w) * p;
                painter.rect_filled(
                    Rect::from_min_size(pos2(x, rect.top()), vec2(w, rect.height())),
                    rad,
                    fade(color, alpha),
                );
            }
        }
    }
}

/// Visualises every connection's byte range and how much of it is done.
#[allow(clippy::too_many_arguments)]
pub fn paint_segments(
    painter: &Painter,
    ctx: &Context,
    id: Id,
    rect: Rect,
    segments: &[Segment],
    total: Option<u64>,
    pal: &Palette,
    active: bool,
    time: f64,
) {
    painter.rect_filled(rect, 4.0, pal.track);
    let Some(total) = total.filter(|t| *t > 0) else {
        paint_progress(painter, ctx, id, rect, None, pal.accent, pal.track, active, time, 1.0);
        return;
    };
    let mut segs = segments.to_vec();
    segs.sort_by_key(|s| s.start);
    let clip = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
    let to_x = |b: u64| rect.left() + rect.width() * (b.min(total) as f64 / total as f64) as f32;
    for (i, s) in segs.iter().enumerate() {
        let x0 = to_x(s.start);
        let x1 = to_x(s.end);
        let len = s.end.saturating_sub(s.start).max(1);
        let target = (s.downloaded as f64 / len as f64).min(1.0) as f32;
        let f = anim::smooth_live(ctx, id.with(s.start), target, 6.0);
        // Parts take the brand gradient by position; neighbours alternate a touch lighter.
        let t = (((x0 + x1) * 0.5 - rect.left()) / rect.width()).clamp(0.0, 1.0);
        let col = lerp_color(brand_palette(t), Color32::WHITE, if i % 2 == 0 { 0.0 } else { 0.14 });
        let fill = Rect::from_min_max(pos2(x0, rect.top()), pos2(x0 + (x1 - x0) * f, rect.bottom()));
        clip.rect_filled(fill, 0.0, col);
        // A part that just finished flashes once.
        let done_at = ctx.data_mut(|d| {
            let st = d.get_temp_mut_or_insert_with(id.with(("seg_done", s.start)), || (s.is_done(), f64::NEG_INFINITY));
            if s.is_done() && !st.0 {
                st.1 = time;
            }
            st.0 = s.is_done();
            st.1
        });
        let flash = 1.0 - ((time - done_at) / 0.6).clamp(0.0, 1.0) as f32;
        if flash > 0.0 && anim::enabled() {
            clip.rect_filled(fill, 0.0, fade(Color32::WHITE, 0.55 * flash));
            ctx.request_repaint();
        }
        if active && !s.is_done() && f > 0.0 {
            let pulse = 0.5 + 0.5 * ((time * 5.0 + i as f64 * 0.7).sin() as f32);
            clip.rect_filled(
                Rect::from_min_max(pos2(fill.right() - 2.0, rect.top()), pos2(fill.right() + 1.0, rect.bottom())),
                0.0,
                fade(Color32::WHITE, 0.35 + 0.55 * pulse),
            );
        }
        if i > 0 {
            clip.vline(x0, rect.y_range(), Stroke::new(1.5f32, pal.surface));
        }
    }
    painter.rect_stroke(rect, 4.0, Stroke::new(1.0f32, pal.border), StrokeKind::Outside);
}

/// Scrolling speed graph. New samples slide in from the right continuously.
#[allow(clippy::too_many_arguments)]
/// Which plain-words message (a locale key) fits a download's raw error, if any.
pub fn error_kind(raw: &str) -> Option<&'static str> {
    let l = raw.to_ascii_lowercase();
    let code = error_code(&l);
    Some(match code {
        Some(404 | 410 | 550) => "err.gone",
        Some(401 | 403 | 530) => "err.denied",
        Some(408 | 429 | 500..=599) => "err.server",
        _ if l.contains("rate limited") => "err.server",
        _ if ["dns error", "connection failed", "connection lost", "connection closed", "timed out", "error sending request"]
            .iter()
            .any(|t| l.contains(t)) =>
        {
            "err.network"
        }
        _ if l.contains("access is denied") || l.contains("os error 5)") || l.contains("permission denied") => "err.access",
        _ => return None,
    })
}

/// The HTTP status (or FTP reply) code in a raw error ("server responded 404 Not Found").
fn error_code(lower: &str) -> Option<u16> {
    ["responded ", "replied "].iter().find_map(|k| {
        let i = lower.find(k)? + k.len();
        lower.get(i..i + 3)?.parse().ok()
    })
}

/// A download's error in plain words ("The file isn't on the server any more (404)"); the raw
/// text when it's nothing recognised.
pub fn friendly_error(raw: &str) -> String {
    match error_kind(raw) {
        Some(key) => {
            let text = crate::i18n::tr(key);
            match error_code(&raw.to_ascii_lowercase()) {
                Some(c) => format!("{text} ({c})"),
                None => text.to_string(),
            }
        }
        None => raw.to_string(),
    }
}

/// A jump requested by a scroll cue's button, to apply when that scroll area is next shown
/// (`ScrollArea::vertical_scroll_offset`).
pub fn take_scroll_jump(ctx: &Context, id: Id) -> Option<f32> {
    ctx.data_mut(|d| d.remove_temp::<f32>(id.with("jump")))
}

/// Shows that a scroll area has more to see: its edge fades where content continues, and a
/// small round arrow at the bottom, bobbing gently, scrolls down most of a view when clicked.
/// `bg` is the colour behind the area; `gutter` is kept clear on the right for the scroll bar.
/// `at_right` puts the arrow at the right edge (for tables, where the middle holds a column).
#[allow(clippy::too_many_arguments)]
pub fn scroll_cue(ui: &Ui, pal: &Palette, id: Id, view: Rect, offset_y: f32, content_h: f32, bg: Color32, gutter: f32, at_right: bool) {
    let ctx = ui.ctx().clone();
    let more_up = anim::smooth(&ctx, id.with("up"), if offset_y > 1.0 { 1.0 } else { 0.0 }, 12.0);
    let more_down = anim::smooth(&ctx, id.with("down"), if offset_y + view.height() < content_h - 1.0 { 1.0 } else { 0.0 }, 12.0);
    let painter = ui.painter().with_clip_rect(view.intersect(ui.clip_rect()));
    let band_w = (view.width() - gutter).max(0.0);
    for (top, k) in [(true, more_up), (false, more_down)] {
        if k < 0.01 {
            continue;
        }
        let h = 28.0f32.min(view.height() * 0.3);
        let band = if top {
            Rect::from_min_size(view.min, vec2(band_w, h))
        } else {
            Rect::from_min_size(pos2(view.left(), view.bottom() - h), vec2(band_w, h))
        };
        let (a, b) = if top { (fade(bg, k), fade(bg, 0.0)) } else { (fade(bg, 0.0), fade(bg, k)) };
        let mut mesh = Mesh::default();
        mesh.colored_vertex(band.left_top(), a);
        mesh.colored_vertex(band.right_top(), a);
        mesh.colored_vertex(band.left_bottom(), b);
        mesh.colored_vertex(band.right_bottom(), b);
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(1, 3, 2);
        painter.add(Shape::mesh(mesh));
    }
    if more_down < 0.01 {
        return;
    }
    let now = ctx.input(|i| i.time);
    let bob = if anim::enabled() { ((now * 2.4).sin() as f32) * 1.5 } else { 0.0 };
    let x = if at_right { view.left() + band_w - 16.0 } else { view.left() + band_w / 2.0 };
    let c = pos2(x, view.bottom() - 15.0 + bob * more_down);
    let r = ui.interact(Rect::from_center_size(c, vec2(26.0, 26.0)), id.with("btn"), Sense::click());
    let r = named(r, crate::i18n::tr("set.more_below"));
    let hover = anim::bool_anim(&ctx, r.id.with("h"), r.hovered(), 16.0);
    painter.circle_filled(c, 11.0, fade(lerp_color(pal.surface2, pal.accent, 0.18 + 0.22 * hover), more_down));
    painter.circle_stroke(c, 11.0, Stroke::new(1.0f32, fade(pal.border, more_down)));
    let st = Stroke::new(1.6f32, fade(lerp_color(pal.text_dim, pal.text, hover), more_down));
    let k = 4.0;
    painter.line_segment([pos2(c.x - k, c.y - k * 0.4), pos2(c.x, c.y + k * 0.6)], st);
    painter.line_segment([pos2(c.x, c.y + k * 0.6), pos2(c.x + k, c.y - k * 0.4)], st);
    if r.hovered() {
        ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if r.clicked() {
        let y = (offset_y + view.height() * 0.8).min(content_h - view.height()).max(0.0);
        ctx.data_mut(|d| d.insert_temp(id.with("jump"), y));
    }
    anim::request_live_frame(&ctx);
}

/// `text` shortened in the middle with "…" to fit `max_w` at `size`, so its end (a file name)
/// stays visible.
pub fn elide_middle(painter: &Painter, text: &str, size: f32, max_w: f32) -> String {
    let font = FontId::proportional(size);
    let w = |s: &str| painter.layout_no_wrap(s.to_string(), font.clone(), Color32::WHITE).size().x;
    if w(text) <= max_w {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let make = |k: usize| {
        let head = k * 2 / 5;
        let tail = k - head;
        let a: String = chars[..head].iter().collect();
        let b: String = chars[chars.len() - tail..].iter().collect();
        format!("{a}…{b}")
    };
    let (mut lo, mut hi) = (0usize, chars.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if w(&make(mid)) <= max_w {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    make(lo)
}

pub fn paint_graph(
    painter: &Painter,
    ctx: &Context,
    id: Id,
    rect: Rect,
    history: &VecDeque<f32>,
    since_sample: f32,
    pal: &Palette,
    active: bool,
    time: f64,
) {
    painter.rect_filled(rect, 10.0, pal.surface2);
    let plot = rect.shrink2(vec2(12.0, 14.0));
    for k in 1..4 {
        let y = plot.top() + plot.height() * k as f32 / 4.0;
        painter.hline(plot.x_range(), y, Stroke::new(1.0f32, fade(pal.border, 0.7)));
    }
    let peak = history.iter().copied().fold(0.0f32, f32::max).max(16.0 * 1024.0);
    let max = anim::smooth_live(ctx, id.with("max"), peak * 1.2, 4.0);

    if history.len() >= 2 {
        let dx = plot.width() / (HISTORY_LEN as f32 - 2.0);
        let frac = if active { (since_sample / 0.5).clamp(0.0, 1.0) } else { 1.0 };
        let len = history.len();
        let pts: Vec<Pos2> = history
            .iter()
            .enumerate()
            .map(|(i, v)| {
                let x = plot.right() + dx - (len - 1 - i) as f32 * dx - frac * dx;
                let y = plot.bottom() - (v / max).clamp(0.0, 1.0) * plot.height();
                pos2(x, y)
            })
            .collect();
        let clip = painter.with_clip_rect(plot.expand2(vec2(0.0, 4.0)).intersect(painter.clip_rect()));

        let mut mesh = Mesh::default();
        let top_c = fade(pal.accent, 0.32);
        let bot_c = Color32::TRANSPARENT;
        for p in &pts {
            mesh.colored_vertex(*p, top_c);
            mesh.colored_vertex(pos2(p.x, plot.bottom()), bot_c);
        }
        for i in 0..(pts.len() as u32 - 1) {
            let a = i * 2;
            mesh.add_triangle(a, a + 1, a + 2);
            mesh.add_triangle(a + 1, a + 3, a + 2);
        }
        clip.add(Shape::mesh(mesh));
        // The line in the brand gradient, older samples violet, the live end in the accent.
        let width = pts.last().map_or(1.0, |l| l.x) - pts.first().map_or(0.0, |f| f.x);
        let x0 = pts.first().map_or(0.0, |f| f.x);
        for w in pts.windows(2) {
            let t = if width > 0.0 { ((w[0].x - x0) / width).clamp(0.0, 1.0) } else { 1.0 };
            let col = lerp_color(brand_palette(0.1 + 0.6 * t), pal.accent, t * t);
            clip.line_segment([w[0], w[1]], Stroke::new(2.0f32, col));
        }

        if active {
            // The live point is where the line crosses the right edge.
            let a = pts[len - 2];
            let b = pts[len - 1];
            let t = if (b.x - a.x).abs() > 0.01 {
                ((plot.right() - a.x) / (b.x - a.x)).clamp(0.0, 1.0)
            } else {
                1.0
            };
            let head = pos2(plot.right(), mix(a.y, b.y, t));
            let pulse = ((time * 1.4) % 1.0) as f32;
            dot(painter, head, 3.0 + 8.0 * pulse, fade(pal.accent, 0.35 * (1.0 - pulse)));
            // A soft glow around the live point.
            dot(painter, head, 10.0, fade(pal.accent, 0.08));
            dot(painter, head, 6.5, fade(pal.accent, 0.16));
            dot(painter, head, 3.5, pal.accent);
        }
    } else {
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            crate::i18n::tr("graph.empty"),
            FontId::proportional(12.0),
            pal.text_faint,
        );
    }
    let real_peak = history.iter().copied().fold(0.0f32, f32::max);
    if history.len() >= 2 && real_peak > 0.0 {
        // Labelled as the peak, so it doesn't read as a second, different current speed.
        painter.text(
            rect.left_top() + vec2(12.0, 8.0),
            Align2::LEFT_TOP,
            crate::i18n::trf("graph.peak", &[("speed", &util::format_speed(real_peak as f64))]),
            FontId::proportional(11.0),
            pal.text_faint,
        );
    }
}

pub fn paint_spinner(painter: &Painter, center: Pos2, radius: f32, color: Color32, time: f64) {
    let t = time as f32;
    let start = t * 4.5;
    let sweep = 1.6 + 0.9 * (t * 2.2).sin();
    let n = 28;
    let pts: Vec<Pos2> = (0..=n)
        .map(|i| {
            let a = start + sweep * i as f32 / n as f32;
            center + vec2(a.cos(), a.sin()) * radius
        })
        .collect();
    painter.add(Shape::line(pts, Stroke::new(2.5f32, color)));
}

/// Status badge with a dot; the dot emits a pulse ring when `pulse` is Some(0..1).
pub fn paint_badge(
    painter: &Painter,
    left_center: Pos2,
    text: &str,
    color: Color32,
    alpha: f32,
    pulse: Option<f32>,
) -> Rect {
    let font = FontId::proportional(12.0);
    let galley = painter.layout_no_wrap(text.to_owned(), font, fade(color, alpha));
    let size = vec2(galley.size().x + 30.0, 22.0);
    let rect = Rect::from_min_size(pos2(left_center.x, left_center.y - 11.0), size);
    painter.rect_filled(rect, 6.0, fade(color, 0.15 * alpha));
    let dc = pos2(rect.left() + 11.0, rect.center().y);
    if let Some(p) = pulse {
        dot(painter, dc, 3.0 + 4.0 * p, fade(color, 0.4 * (1.0 - p) * alpha));
    }
    dot(painter, dc, 3.0, fade(color, alpha));
    painter.galley(
        pos2(rect.left() + 20.0, rect.center().y - galley.size().y / 2.0),
        galley,
        color,
    );
    rect
}

pub fn icon_disc(painter: &Painter, center: Pos2, radius: f32, icon: &str, color: Color32, alpha: f32) {
    dot(painter, center, radius, fade(color, 0.17 * alpha));
    painter.text(
        center,
        Align2::CENTER_CENTER,
        icon,
        FontId::proportional(radius * 0.95),
        fade(color, alpha),
    );
}

// ---------------------------------------------------------------------------
// Brand
// ---------------------------------------------------------------------------

/// Position (0..1) of a logo-space point along the brand gradient's axis.
fn brand_t(x: f32, y: f32) -> f32 {
    // Same axis as the SVG: (64,24) -> (448,488) in 512-unit logo space.
    let (dx, dy) = (384.0, 464.0);
    (((x - 64.0) * dx + (y - 24.0) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0)
}

/// The brand gradient (violet -> blue -> cyan) at position `t` (0..1).
fn brand_palette(t: f32) -> Color32 {
    use super::theme::{BRAND_A, BRAND_B, BRAND_MID};
    if t < 0.55 {
        lerp_color(BRAND_A, BRAND_MID, t / 0.55)
    } else {
        lerp_color(BRAND_MID, BRAND_B, (t - 0.55) / 0.45)
    }
}

fn brand_gradient(x: f32, y: f32) -> Color32 {
    brand_palette(brand_t(x, y))
}

fn rounded_rect_points(r: Rect, radius: f32, steps: usize) -> Vec<Pos2> {
    use std::f32::consts::FRAC_PI_2;
    let corners = [
        (pos2(r.right() - radius, r.top() + radius), -FRAC_PI_2),
        (pos2(r.right() - radius, r.bottom() - radius), 0.0),
        (pos2(r.left() + radius, r.bottom() - radius), FRAC_PI_2),
        (pos2(r.left() + radius, r.top() + radius), 2.0 * FRAC_PI_2),
    ];
    let mut pts = Vec::with_capacity(4 * (steps + 1));
    for (c, start) in corners {
        for i in 0..=steps {
            let a = start + FRAC_PI_2 * i as f32 / steps as f32;
            pts.push(c + vec2(a.cos(), a.sin()) * radius);
        }
    }
    pts
}

/// "Cycle Rush" (the logo easter egg): the brand colours flow slowly along the logo's own
/// violet -> blue -> cyan gradient, so every colour shown is from the brand palette.
#[derive(Clone, Copy, Debug)]
pub struct RushTint {
    /// How far the colours have flowed along the gradient (1.0 = one full pass).
    pub phase: f32,
    /// How strongly the flow applies (fades in and out), 0..1.
    pub amount: f32,
}

impl RushTint {
    /// The colour at gradient position `t`, flowed by `phase` and blended in by `amount`.
    /// The flow goes back and forth (violet -> cyan -> violet) instead of wrapping around, so
    /// it never jumps from one end of the palette to the other.
    fn color_at(&self, t: f32) -> Color32 {
        let base = brand_palette(t);
        if self.amount <= 0.001 {
            return base;
        }
        let x = (t + self.phase).rem_euclid(2.0);
        let flowed = brand_palette(if x > 1.0 { 2.0 - x } else { x });
        lerp_color(base, flowed, self.amount)
    }
}

/// The ByteRush logo drawn as vectors (matches assets/icon.svg). With `activity` > 0
/// the speed streaks stream downward and the arrow bobs, so the logo shows a download is running.
pub fn paint_logo(painter: &Painter, rect: Rect, time: f64, activity: f32) {
    paint_logo_tinted(painter, rect, time, activity, None);
}

/// `paint_logo` with an optional Cycle Rush tint.
pub fn paint_logo_tinted(painter: &Painter, rect: Rect, time: f64, activity: f32, tint: Option<RushTint>) {
    // At rest, the logo is the app icon's artwork, scaled down with a proper filter to the exact
    // pixel size: shapes drawn this small get stepped diagonals (the arrowhead most of all).
    // While it animates, or takes a Cycle Rush tint, it's drawn as shapes, and the two
    // cross-fade as the animation starts and stops.
    let activity = if anim::enabled() { activity.clamp(0.0, 1.0) } else { 0.0 };
    let still = if tint.is_some() { 0.0 } else { 1.0 - activity };
    if still >= 0.999 {
        if let Some(tex) = logo_texture(painter.ctx(), rect.width()) {
            let ppp = painter.ctx().pixels_per_point();
            let snapped = Rect::from_min_size((rect.min.to_vec2() * ppp).round().to_pos2() / ppp, rect.size());
            painter.image(tex, snapped, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
            return;
        }
    }
    paint_logo_shapes(painter, rect, time, activity, tint);
    if still > 0.001 {
        if let Some(tex) = logo_texture(painter.ctx(), rect.width()) {
            painter.image(tex, rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE.gamma_multiply(still));
        }
    }
}

/// The app icon's artwork as a texture of `size` points (exact pixels at the current scale),
/// made once per size with a Lanczos filter from the 256 px icon.
fn logo_texture(ctx: &egui::Context, size: f32) -> Option<egui::TextureId> {
    let px = (size * ctx.pixels_per_point()).round().clamp(8.0, 512.0) as u32;
    let key = Id::new("logo_textures");
    if let Some(t) = ctx.data(|d| d.get_temp::<std::collections::HashMap<u32, egui::TextureHandle>>(key)).and_then(|m| m.get(&px).map(|t| t.id())) {
        return Some(t);
    }
    let img = image::load_from_memory(include_bytes!("../../assets/icon-256.png")).ok()?.into_rgba8();
    let small = image::imageops::resize(&img, px, px, image::imageops::FilterType::Lanczos3);
    let color = egui::ColorImage::from_rgba_unmultiplied([px as usize, px as usize], small.as_raw());
    let tex = ctx.load_texture(format!("logo-{px}"), color, egui::TextureOptions::LINEAR);
    let id = tex.id();
    ctx.data_mut(|d| {
        let m = d.get_temp_mut_or_default::<std::collections::HashMap<u32, egui::TextureHandle>>(key);
        m.insert(px, tex);
    });
    Some(id)
}

/// The logo drawn as shapes (animated: streaks run and the arrow bobs with `activity`).
fn paint_logo_shapes(painter: &Painter, rect: Rect, time: f64, activity: f32, tint: Option<RushTint>) {
    let gradient = |x: f32, y: f32| match tint {
        Some(t) => t.color_at(brand_t(x, y)),
        None => brand_gradient(x, y),
    };
    let s = rect.width() / 512.0;
    let to_screen = |x: f32, y: f32| rect.min + vec2(x * s, y * s);
    let to_logo = |p: Pos2| ((p.x - rect.min.x) / s, (p.y - rect.min.y) / s);
    let r = |x: f32, y: f32, w: f32, h: f32| Rect::from_min_size(to_screen(x, y), vec2(w * s, h * s));

    let body = r(16.0, 16.0, 480.0, 480.0);
    let radius = 116.0 * s;
    // Anti-aliased base, then the gradient and glossy highlight as meshes slightly inset.
    let base = tint.map_or(super::theme::BRAND_MID, |t| t.color_at(0.55));
    painter.rect_filled(body, radius, base);
    let pts = rounded_rect_points(body.shrink(0.5), (radius - 0.5).max(0.0), 10);
    let center = body.center();
    let (cx, cy) = to_logo(center);
    let mut grad = Mesh::default();
    let mut shine = Mesh::default();
    let shine_at = |y: f32| {
        let rel = ((y - 16.0) / 480.0).clamp(0.0, 1.0);
        Color32::from_white_alpha((0.24 * (1.0 - rel / 0.5).max(0.0) * 255.0) as u8)
    };
    grad.colored_vertex(center, gradient(cx, cy));
    shine.colored_vertex(center, shine_at(cy));
    for p in &pts {
        let (x, y) = to_logo(*p);
        grad.colored_vertex(*p, gradient(x, y));
        shine.colored_vertex(*p, shine_at(y));
    }
    let n = pts.len() as u32;
    for i in 0..n {
        let (a, b) = (1 + i, 1 + (i + 1) % n);
        grad.add_triangle(0, a, b);
        shine.add_triangle(0, a, b);
    }
    painter.add(Shape::mesh(grad));
    painter.add(Shape::mesh(shine));

    let clip = painter.with_clip_rect(body.shrink(6.0 * s).intersect(painter.clip_rect()));
    let streaks = [
        (132.0, 98.0, 34.0, 132.0, 0.45),
        (346.0, 136.0, 34.0, 104.0, 0.45),
        (86.0, 162.0, 24.0, 70.0, 0.25),
        (402.0, 82.0, 24.0, 84.0, 0.25),
    ];
    for (k, (x, y, w, h, a)) in streaks.iter().enumerate() {
        let phase = ((time * 1.7 + k as f64 * 0.31) % 1.0) as f32;
        let dy = activity * (phase * 110.0 - 40.0);
        let alpha = a * (1.0 - activity * (1.0 - (phase * std::f32::consts::PI).sin()));
        let sr = r(*x, y + dy, *w, *h);
        clip.rect_filled(sr, sr.width() / 2.0, Color32::from_white_alpha((alpha * 255.0) as u8));
    }

    let bob = activity * ((time * 6.0).sin() as f32) * 6.0;
    let white = Color32::WHITE;
    painter.rect_filled(r(212.0, 78.0 + bob, 88.0, 206.0), 10.0 * s, white);
    painter.add(Shape::convex_polygon(
        vec![to_screen(150.0, 266.0 + bob), to_screen(362.0, 266.0 + bob), to_screen(256.0, 392.0 + bob)],
        white,
        Stroke::NONE,
    ));
    painter.rect_filled(r(140.0, 420.0, 232.0, 28.0), 14.0 * s, white);
}

/// "ByteRush" wordmark: "Byte" in the text colour, "Rush" in the brand gradient (blue to
/// cyan). With a Cycle Rush tint, the gradient flows through the letters.
pub fn paint_wordmark_tinted(painter: &Painter, left_top: Pos2, size: f32, text_color: Color32, tint: Option<RushTint>) -> Rect {
    let font = FontId::proportional(size);
    let byte = painter.layout_no_wrap("Byte".into(), font.clone(), text_color);
    let mut x = left_top.x + byte.size().x;
    let h = byte.size().y;
    painter.galley(left_top, byte, text_color);
    let letters = ['R', 'u', 's', 'h'];
    for (i, ch) in letters.iter().enumerate() {
        // "Rush" spans the blue-to-cyan part of the brand gradient.
        let t = 0.55 + 0.45 * i as f32 / (letters.len() - 1) as f32;
        let col = match tint {
            Some(tint) => tint.color_at(t),
            None => brand_palette(t),
        };
        let g = painter.layout_no_wrap(ch.to_string(), font.clone(), col);
        let w = g.size().x;
        painter.galley(pos2(x, left_top.y), g, col);
        x += w;
    }
    Rect::from_min_max(left_top, pos2(x, left_top.y + h))
}

// ---------------------------------------------------------------------------
// Vector icons
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Icon {
    /// An "i" in a circle (About).
    Info,
    Play,
    Pause,
    Trash,
    QueuePlay,
    QueueStop,
    Calendar,
    Gear,
    Panel,
    Search,
    Minimize,
    Maximize,
    Restore,
    Close,
    OpenFile,
    Folder,
    Remove,
    /// Clear the list (lines with a cross).
    ClearList,
    /// Play that folds into pause: `on` (0..1) is how far (0 play, 1 pause).
    PlayPause,
    // Menus and buttons.
    Link,
    Edit,
    Refresh,
    Gauge,
    Hash,
    Keyboard,
    Plus,
    // Sidebar: library views, categories, queues.
    NavAll,
    NavDown,
    NavDone,
    NavWaiting,
    NavQueue,
    CatArchive,
    CatDocument,
    CatMusic,
    CatProgram,
    CatVideo,
    CatImage,
    CatOther,
}

/// Draws `icon` centred on `c` inside a `size`-pixel box.
pub fn paint_icon(p: &Painter, c: Pos2, size: f32, icon: Icon, col: Color32) {
    paint_icon_anim(p, c, size, icon, col, 0.0, 0.0);
}

/// Like `paint_icon`, with each icon's own small motion: `hover` (0..1, e.g. the hover or focus
/// animation) drives a one-off gesture (the bin's lid lifts, the gear turns, the arrow leaves
/// the box) and `on` (0..1) a toggle's state. Nothing loops, so a still UI draws no frames.
/// Reduce motion keeps the icons still. Hovered end states land on whole pixels at the sizes
/// used, so resting icons stay crisp.
pub fn paint_icon_anim(p: &Painter, c: Pos2, size: f32, icon: Icon, col: Color32, hover: f32, on: f32) {
    let k = if anim::enabled() { anim::ease_out_cubic(hover.clamp(0.0, 1.0)) } else { 0.0 };
    let on = on.clamp(0.0, 1.0);
    let h = size / 2.0;
    let pt = |x: f32, y: f32| c + vec2(x * h, y * h);
    // Icon-space point (x, y) turned by `a` radians (clockwise on screen) around (px, py).
    let rot = |x: f32, y: f32, a: f32, px: f32, py: f32| {
        let (s, co) = a.sin_cos();
        let (dx, dy) = (x - px, y - py);
        pt(px + dx * co - dy * s, py + dx * s + dy * co)
    };
    let line = Stroke::new(1.6f32, col);
    let thin = Stroke::new(1.0f32, col);
    match icon {
        Icon::Play => {
            // Leans forward a little.
            let (s, dx) = (1.0 + 0.08 * k, 0.1 * k);
            p.add(Shape::convex_polygon(vec![pt(-0.5 * s + dx, -0.8 * s), pt(0.8 * s + dx, 0.0), pt(-0.5 * s + dx, 0.8 * s)], col, Stroke::NONE));
        }
        Icon::PlayPause => {
            // The triangle's two halves slide into the two bars (and back).
            let t = if anim::enabled() { anim::ease_in_out(on) } else { on.round() };
            let lerp = |a: (f32, f32), b: (f32, f32)| pt(a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
            let left = [((-0.5, -0.8), (-0.65, -0.75)), ((0.15, -0.42), (-0.15, -0.75)), ((0.15, 0.42), (-0.15, 0.75)), ((-0.5, 0.8), (-0.65, 0.75))];
            let right = [((0.15, -0.42), (0.15, -0.75)), ((0.8, 0.0), (0.65, -0.75)), ((0.8, 0.0), (0.65, 0.75)), ((0.15, 0.42), (0.15, 0.75))];
            p.add(Shape::convex_polygon(left.iter().map(|(a, b)| lerp(*a, *b)).collect(), col, Stroke::NONE));
            p.add(Shape::convex_polygon(right.iter().map(|(a, b)| lerp(*a, *b)).collect(), col, Stroke::NONE));
        }
        Icon::Pause => {
            // The bars step apart.
            let g = 0.15 + 0.08 * k;
            p.rect_filled(Rect::from_min_max(pt(-0.5 - g, -0.75), pt(-g, 0.75)), 1.5, col);
            p.rect_filled(Rect::from_min_max(pt(g, -0.75), pt(g + 0.5, 0.75)), 1.5, col);
        }
        Icon::Trash => {
            // The lid lifts and tips open from its left end.
            let (ly, a) = (-0.14 * k, -0.32 * k);
            let lid = |x: f32, y: f32| rot(x, y + ly, a, -0.9, -0.55 + ly);
            p.line_segment([lid(-0.9, -0.55), lid(0.9, -0.55)], line);
            p.add(Shape::line(vec![lid(-0.3, -0.55), lid(-0.3, -0.85), lid(0.3, -0.85), lid(0.3, -0.55)], line));
            p.add(Shape::closed_line(vec![pt(-0.65, -0.55), pt(-0.5, 0.85), pt(0.5, 0.85), pt(0.65, -0.55)], line));
            p.line_segment([pt(-0.17, -0.25), pt(-0.17, 0.55)], thin);
            p.line_segment([pt(0.17, -0.25), pt(0.17, 0.55)], thin);
        }
        Icon::QueuePlay | Icon::QueueStop => {
            // The list lines slide in; the play mark nudges forward, the stop mark settles.
            let dx = 0.12 * k;
            p.line_segment([pt(-0.9 + dx, -0.65), pt(0.9, -0.65)], line);
            p.line_segment([pt(-0.9 + dx * 0.5, -0.05), pt(0.15, -0.05)], line);
            p.line_segment([pt(-0.9, 0.55), pt(0.0, 0.55)], line);
            if icon == Icon::QueuePlay {
                p.add(Shape::convex_polygon(vec![pt(0.35 + dx, 0.1), pt(0.95 + dx, 0.5), pt(0.35 + dx, 0.9)], col, Stroke::NONE));
            } else {
                let sc = 1.0 - 0.12 * k;
                p.rect_filled(Rect::from_center_size(pt(0.62, 0.5), vec2(0.6 * h * sc, 0.7 * h * sc)), 1.0, col);
            }
        }
        Icon::Calendar => {
            // The rings lift as if turning a page, and the marked day moves.
            let ry = -0.1 * k;
            p.rect_stroke(Rect::from_min_max(pt(-0.85, -0.65), pt(0.85, 0.85)), 2.5, line, StrokeKind::Middle);
            p.line_segment([pt(-0.85, -0.2), pt(0.85, -0.2)], line);
            p.line_segment([pt(-0.4, -0.95 + ry), pt(-0.4, -0.45 + ry)], line);
            p.line_segment([pt(0.4, -0.95 + ry), pt(0.4, -0.45 + ry)], line);
            p.circle_filled(pt(0.35 - 0.7 * k, 0.35), h * 0.14, col);
        }
        Icon::Gear => {
            // An eighth of a turn: lands on the same shape, so it can rest there.
            let turn = k * std::f32::consts::FRAC_PI_4;
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::FRAC_PI_4 + turn;
                let d = vec2(a.cos(), a.sin());
                p.line_segment([c + d * h * 0.6, c + d * h * 0.92], Stroke::new(2.6f32, col));
            }
            p.circle_stroke(c, h * 0.62, line);
            p.circle_stroke(c, h * 0.24, line);
        }
        Icon::Panel => {
            // The details panel rises on hover and fills in while it's open.
            let top = 0.2 - 0.15 * k;
            let outer = Rect::from_min_max(pt(-0.9, -0.8), pt(0.9, 0.8));
            p.rect_stroke(outer, 2.5, line, StrokeKind::Middle);
            p.rect_filled(Rect::from_min_max(pt(-0.9, top), pt(0.9, 0.8)), 2.0, col.gamma_multiply(0.45 + 0.35 * on));
            p.line_segment([pt(-0.9, top), pt(0.9, top)], line);
        }
        Icon::Search => {
            // The lens leans in.
            let r = 0.55 + 0.07 * k;
            let lc = (-0.15 - 0.04 * k, -0.15 - 0.04 * k);
            p.circle_stroke(pt(lc.0, lc.1), h * r, line);
            p.line_segment([pt(0.27, 0.27), pt(0.85 + 0.05 * k, 0.85 + 0.05 * k)], Stroke::new(2.0f32, col));
        }
        Icon::Minimize => {
            p.line_segment([pt(-0.5, 0.2 * k), pt(0.5, 0.2 * k)], thin);
        }
        Icon::OpenFile => {
            // The arrow heads out of the box.
            let d = 0.12 * k;
            p.add(Shape::line(vec![pt(0.05, -0.7), pt(-0.7, -0.7), pt(-0.7, 0.7), pt(0.7, 0.7), pt(0.7, -0.05)], line));
            p.line_segment([pt(-0.1 + d, 0.1 - d), pt(0.72 + d, -0.72 - d)], line);
            p.add(Shape::line(vec![pt(0.2 + d, -0.74 - d), pt(0.74 + d, -0.74 - d), pt(0.74 + d, 0.2 - d)], line));
        }
        Icon::Folder => {
            // The tab lifts, opening the folder.
            let t = -0.14 * k;
            p.add(Shape::closed_line(
                vec![pt(-0.8, -0.6 + t), pt(-0.22, -0.6 + t), pt(-0.05, -0.38 + t * 0.5), pt(0.8, -0.38), pt(0.8, 0.65), pt(-0.8, 0.65)],
                line,
            ));
        }
        Icon::Remove | Icon::Close => {
            // A quarter turn, which lands on the same cross.
            let a = k * std::f32::consts::FRAC_PI_2;
            let s = if icon == Icon::Close { thin } else { line };
            p.line_segment([rot(-0.5, -0.5, a, 0.0, 0.0), rot(0.5, 0.5, a, 0.0, 0.0)], s);
            p.line_segment([rot(0.5, -0.5, a, 0.0, 0.0), rot(-0.5, 0.5, a, 0.0, 0.0)], s);
        }
        Icon::Link => {
            // Two chain links that ease apart on hover.
            let a = -std::f32::consts::FRAC_PI_4;
            let gap = 0.07 * k;
            let link = |cx: f32, cy: f32| {
                let pts: Vec<Pos2> = (0..=24)
                    .map(|i| {
                        let t = i as f32 / 24.0 * std::f32::consts::TAU;
                        let (x, y) = (0.42 * t.cos() + if t.cos() > 0.0 { 0.18 } else { -0.18 }, 0.26 * t.sin());
                        rot(cx + x, cy + y, a, cx, cy)
                    })
                    .collect();
                p.add(Shape::closed_line(pts, line));
            };
            link(-0.32 - gap, 0.32 + gap);
            link(0.32 + gap, -0.32 - gap);
        }
        Icon::Edit => {
            // A pencil, tip at the bottom left; it tilts as if to write.
            let a = -std::f32::consts::FRAC_PI_4 - 0.25 * k;
            let r = |x: f32, y: f32| rot(x, y, a, 0.0, 0.0);
            p.add(Shape::closed_line(vec![r(-0.85, -0.2), r(0.62, -0.2), r(0.62, 0.2), r(-0.85, 0.2)], line));
            p.add(Shape::line(vec![r(-0.85, -0.2), r(-1.12, 0.0), r(-0.85, 0.2)], line));
            p.line_segment([r(0.35, -0.2), r(0.35, 0.2)], line);
        }
        Icon::Refresh => {
            // A circular arrow; it turns a little on hover.
            let turn = k * 0.6;
            let pts: Vec<Pos2> = (0..=20)
                .map(|i| {
                    let t = turn + 0.5 + i as f32 / 20.0 * 4.9;
                    pt(0.72 * t.cos(), 0.72 * t.sin())
                })
                .collect();
            let end = *pts.last().unwrap();
            p.add(Shape::line(pts, line));
            let t = turn + 0.5 + 4.9;
            let (tx, ty) = (-t.sin(), t.cos());
            let (nx, ny) = (t.cos(), t.sin());
            let s = h * 0.38;
            p.add(Shape::convex_polygon(
                vec![end + vec2(tx, ty) * s, end + vec2(nx, ny) * s * 0.75, end - vec2(nx, ny) * s * 0.75],
                col,
                Stroke::NONE,
            ));
        }
        Icon::Gauge => {
            // A dial; the needle swings on hover.
            let pts: Vec<Pos2> = (0..=20)
                .map(|i| {
                    let t = std::f32::consts::PI * (0.85 + 1.3 * i as f32 / 20.0);
                    pt(0.85 * t.cos(), 0.25 + 0.85 * t.sin())
                })
                .collect();
            p.add(Shape::line(pts, line));
            let na = std::f32::consts::PI * (1.3 + 0.35 * k);
            p.line_segment([pt(0.0, 0.25), pt(0.6 * na.cos(), 0.25 + 0.6 * na.sin())], line);
            p.circle_filled(pt(0.0, 0.25), h * 0.13, col);
        }
        Icon::Info => {
            // The dot hops up a little on hover.
            p.circle_stroke(c, h * 0.9, line);
            p.circle_filled(pt(0.0, -0.42 - 0.12 * k), h * 0.12, col);
            p.line_segment([pt(0.0, -0.08), pt(0.0, 0.5)], line);
        }
        Icon::Hash => {
            // Leans a little further on hover.
            let a = 0.18 * k;
            let r = |x: f32, y: f32| rot(x, y, a, 0.0, 0.0);
            p.line_segment([r(-0.25, -0.85), r(-0.45, 0.85)], line);
            p.line_segment([r(0.42, -0.85), r(0.22, 0.85)], line);
            p.line_segment([r(-0.8, -0.3), r(0.82, -0.3)], line);
            p.line_segment([r(-0.88, 0.32), r(0.74, 0.32)], line);
        }
        Icon::Keyboard => {
            p.rect_stroke(Rect::from_min_max(pt(-0.95, -0.6), pt(0.95, 0.6)), 2.0, line, StrokeKind::Middle);
            // The keys press in turn on hover.
            for (i, (x, y)) in [(-0.55f32, -0.2f32), (-0.18, -0.2), (0.18, -0.2), (0.55, -0.2)].iter().enumerate() {
                let d = (k * 4.0 - i as f32).clamp(0.0, 1.0);
                let press = (d * std::f32::consts::PI).sin() * 0.12;
                p.circle_filled(pt(*x, y + press), h * 0.08, col);
            }
            p.line_segment([pt(-0.45, 0.25), pt(0.45, 0.25)], line);
        }
        Icon::Plus => {
            // Turns a quarter on hover, like the Add button's.
            let a = k * std::f32::consts::FRAC_PI_2;
            p.line_segment([rot(-0.7, 0.0, a, 0.0, 0.0), rot(0.7, 0.0, a, 0.0, 0.0)], line);
            p.line_segment([rot(0.0, -0.7, a, 0.0, 0.0), rot(0.0, 0.7, a, 0.0, 0.0)], line);
        }
        Icon::NavAll => {
            // The rows of a list; the top one slides in a little.
            let dx = 0.1 * k;
            for (i, y) in [-0.6f32, 0.0, 0.6].iter().enumerate() {
                p.line_segment([pt(-0.8 + if i == 0 { dx } else { 0.0 }, *y), pt(0.8, *y)], line);
            }
        }
        Icon::NavDown => {
            // An arrow dropping into a tray; it dips on hover.
            let d = 0.14 * k;
            p.line_segment([pt(0.0, -0.85 + d), pt(0.0, 0.3 + d)], line);
            p.add(Shape::line(vec![pt(-0.42, -0.12 + d), pt(0.0, 0.3 + d), pt(0.42, -0.12 + d)], line));
            p.add(Shape::line(vec![pt(-0.85, 0.3), pt(-0.85, 0.82), pt(0.85, 0.82), pt(0.85, 0.3)], line));
        }
        Icon::NavDone => {
            // A ticked circle; the tick draws a little bolder on hover.
            p.circle_stroke(pt(0.0, 0.0), h * 0.82, line);
            p.add(Shape::line(vec![pt(-0.38, 0.02), pt(-0.1, 0.3), pt(0.42, -0.26)], Stroke::new(1.6 + 0.4 * k, col)));
        }
        Icon::NavWaiting => {
            // An hourglass that tips a little on hover.
            let a = 0.35 * k;
            let r = |x: f32, y: f32| rot(x, y, a, 0.0, 0.0);
            p.line_segment([r(-0.6, -0.82), r(0.6, -0.82)], line);
            p.line_segment([r(-0.6, 0.82), r(0.6, 0.82)], line);
            p.add(Shape::line(vec![r(-0.45, -0.82), r(0.45, -0.82), r(0.0, 0.0), r(0.45, 0.82), r(-0.45, 0.82), r(0.0, 0.0), r(-0.45, -0.82)], line));
        }
        Icon::NavQueue => {
            // Rows waiting their turn, the last one led by a small arrow.
            let dx = 0.12 * k;
            p.line_segment([pt(-0.8, -0.6), pt(0.8, -0.6)], line);
            p.line_segment([pt(-0.8, 0.0), pt(0.8, 0.0)], line);
            p.line_segment([pt(-0.8, 0.6), pt(0.1, 0.6)], line);
            p.add(Shape::convex_polygon(vec![pt(0.35 + dx, 0.3), pt(0.85 + dx, 0.6), pt(0.35 + dx, 0.9)], col, Stroke::NONE));
        }
        Icon::CatArchive => {
            // A box whose lid lifts.
            let l = -0.14 * k;
            p.rect_stroke(Rect::from_min_max(pt(-0.78, -0.3), pt(0.78, 0.82)), 1.5, line, StrokeKind::Middle);
            p.rect_stroke(Rect::from_min_max(pt(-0.9, -0.72 + l), pt(0.9, -0.3 + l)), 1.5, line, StrokeKind::Middle);
            p.line_segment([pt(-0.25, 0.1), pt(0.25, 0.1)], line);
        }
        Icon::CatDocument => {
            // A page with lines; the folded corner lifts.
            let f = 0.08 * k;
            p.add(Shape::closed_line(vec![pt(-0.62, -0.85), pt(0.22, -0.85), pt(0.66, -0.41), pt(0.66, 0.85), pt(-0.62, 0.85)], line));
            p.add(Shape::line(vec![pt(0.22, -0.85), pt(0.22 - f, -0.41 - f), pt(0.66, -0.41)], line));
            p.line_segment([pt(-0.32, 0.05), pt(0.36, 0.05)], line);
            p.line_segment([pt(-0.32, 0.42), pt(0.36, 0.42)], line);
        }
        Icon::CatMusic => {
            // A note that bobs.
            let b = -0.1 * k;
            p.line_segment([pt(0.32, -0.82 + b), pt(0.32, 0.45 + b)], line);
            p.add(Shape::line(vec![pt(0.32, -0.82 + b), pt(0.78, -0.55 + b), pt(0.78, -0.28 + b)], line));
            p.circle_filled(pt(0.0, 0.5 + b), h * 0.34, col);
        }
        Icon::CatProgram => {
            // A window; its title bar lights up.
            p.rect_stroke(Rect::from_min_max(pt(-0.85, -0.72), pt(0.85, 0.76)), 2.0, line, StrokeKind::Middle);
            p.line_segment([pt(-0.85, -0.32), pt(0.85, -0.32)], line);
            p.circle_filled(pt(-0.55, -0.52), h * (0.08 + 0.04 * k), col);
            p.circle_filled(pt(-0.3, -0.52), h * 0.08, col);
        }
        Icon::CatVideo => {
            // A screen with a play mark that nudges forward.
            let d = 0.08 * k;
            p.rect_stroke(Rect::from_min_max(pt(-0.85, -0.62), pt(0.85, 0.62)), 2.5, line, StrokeKind::Middle);
            p.add(Shape::convex_polygon(vec![pt(-0.22 + d, -0.32), pt(0.36 + d, 0.0), pt(-0.22 + d, 0.32)], col, Stroke::NONE));
        }
        Icon::CatImage => {
            // A picture; the sun rises a little.
            let u = -0.1 * k;
            p.rect_stroke(Rect::from_min_max(pt(-0.85, -0.7), pt(0.85, 0.7)), 2.0, line, StrokeKind::Middle);
            p.add(Shape::line(vec![pt(-0.85, 0.48), pt(-0.28, -0.08), pt(0.18, 0.36), pt(0.42, 0.12), pt(0.85, 0.48)], line));
            p.circle_filled(pt(0.42, -0.32 + u), h * 0.13, col);
        }
        Icon::CatOther => {
            // A plain page; the corner folds.
            let f = 0.08 * k;
            p.add(Shape::closed_line(vec![pt(-0.62, -0.85), pt(0.22, -0.85), pt(0.66, -0.41), pt(0.66, 0.85), pt(-0.62, 0.85)], line));
            p.add(Shape::line(vec![pt(0.22, -0.85), pt(0.22 - f, -0.41 - f), pt(0.66, -0.41)], line));
        }
        Icon::ClearList => {
            // The list's lines; the cross turns a quarter, landing on itself.
            p.line_segment([pt(-0.9, -0.65), pt(0.9, -0.65)], line);
            p.line_segment([pt(-0.9, -0.05), pt(0.9, -0.05)], line);
            p.line_segment([pt(-0.9, 0.55), pt(0.0, 0.55)], line);
            let a = k * std::f32::consts::FRAC_PI_2;
            let (cx, cy, r) = (0.6, 0.55, 0.3);
            p.line_segment([rot(cx - r, cy - r, a, cx, cy), rot(cx + r, cy + r, a, cx, cy)], line);
            p.line_segment([rot(cx + r, cy - r, a, cx, cy), rot(cx - r, cy + r, a, cx, cy)], line);
        }
        Icon::Maximize => {
            let e = 0.5 + 0.1 * k;
            p.rect_stroke(Rect::from_min_max(pt(-e, -e), pt(e, e)), 1.0, thin, StrokeKind::Middle);
        }
        Icon::Restore => {
            // The two windows step apart.
            let d = 0.1 * k;
            p.rect_stroke(Rect::from_min_max(pt(-0.5 - d, -0.25 + d), pt(0.25 - d, 0.5 + d)), 1.0, thin, StrokeKind::Middle);
            p.add(Shape::line(
                vec![pt(-0.25 + d, -0.25 - d), pt(-0.25 + d, -0.5 - d), pt(0.5 + d, -0.5 - d), pt(0.5 + d, 0.25 - d), pt(0.25 + d, 0.25 - d)],
                thin,
            ));
        }
    }
}

/// Square icon button with animated hover/press, an optional "on" state and a tooltip.
pub fn icon_button(ui: &mut Ui, pal: &Palette, id: Id, icon: Icon, tip: &str, enabled: bool, on: bool) -> Response {
    icon_button_ex(ui, pal, id, icon, tip, enabled, on, 0.0)
}

/// `icon_button` with an extra gesture (0..1) played on its icon, e.g. the bin's lid bumping
/// as removed rows land in it.
#[allow(clippy::too_many_arguments)]
pub fn icon_button_ex(ui: &mut Ui, pal: &Palette, id: Id, icon: Icon, tip: &str, enabled: bool, on: bool, gesture: f32) -> Response {
    let (_, rect) = ui.allocate_space(vec2(34.0, 34.0));
    let resp = ui.interact(rect, id, if enabled { Sense::click() } else { Sense::hover() });
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, tip));
    let ctx = ui.ctx();
    let hover = anim::bool_anim(ctx, id.with("h"), enabled && resp.hovered(), 18.0);
    let press = anim::bool_anim(ctx, id.with("p"), enabled && resp.is_pointer_button_down_on(), 30.0);
    let en = anim::bool_anim(ctx, id.with("e"), enabled, 9.0);
    let onf = anim::bool_anim(ctx, id.with("on"), on, 12.0);
    let painter = ui.painter();
    let bg = rect.shrink(1.0 + press * 2.0);
    let fill = lerp_color(fade(pal.row_hover, hover * 1.6), pal.accent_soft, onf);
    if hover > 0.001 || onf > 0.001 {
        painter.rect_filled(bg, 9.0, fill);
    }
    let col = lerp_color(lerp_color(pal.text_dim, pal.text, hover), pal.accent, onf);
    paint_icon_anim(painter, rect.center() - vec2(0.0, hover * 0.8), 16.0 - press * 1.5, icon, fade(col, mix(0.3, 1.0, en)), hover.max(gesture), onf);
    if resp.has_focus() {
        focus_ring(painter, rect.shrink(1.0), 9.0, pal);
    }
    let resp = resp.on_hover_text(tip);
    if enabled {
        resp.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        resp
    }
}

/// Draws `text` with its left-top at `pos`. When the text changes, the old value rolls up and
/// out while the new one rolls in from below (a quarter second), like an odometer. Returns the
/// width of the current text.
pub fn rolling_text(painter: &Painter, ctx: &Context, id: Id, pos: Pos2, text: &str, font: FontId, color: Color32) -> f32 {
    let now = ctx.input(|i| i.time);
    let (prev, since) = ctx.data_mut(|d| {
        let st = d.get_temp_mut_or_insert_with(id, || (text.to_string(), String::new(), f64::NEG_INFINITY));
        if st.0 != text {
            st.1 = std::mem::replace(&mut st.0, text.to_string());
            st.2 = now;
        }
        (st.1.clone(), st.2)
    });
    let galley = painter.layout_no_wrap(text.to_string(), font.clone(), color);
    let (w, h) = (galley.size().x, galley.size().y);
    let t = if anim::enabled() { ((now - since) / 0.25).clamp(0.0, 1.0) as f32 } else { 1.0 };
    if t >= 1.0 {
        painter.galley(pos, galley, color);
        return w;
    }
    let e = anim::ease_out_cubic(t);
    let old = painter.layout_no_wrap(prev, font, color);
    let line = Rect::from_min_size(pos - vec2(2.0, 0.0), vec2(w.max(old.size().x) + 4.0, h));
    let clip = painter.with_clip_rect(line.intersect(painter.clip_rect()));
    clip.galley(pos - vec2(0.0, h * e), old, fade(color, 1.0 - e));
    clip.galley(pos + vec2(0.0, h * (1.0 - e)), galley, fade(color, e));
    ctx.request_repaint();
    w
}

/// Fills `rect` with the logo's violet -> blue -> cyan gradient, left to right.
pub fn paint_brand_gradient(painter: &Painter, rect: Rect, alpha: f32) {
    use super::theme::{BRAND_A, BRAND_B, BRAND_MID};
    let mut mesh = egui::Mesh::default();
    let stops = [(0.0, BRAND_A), (0.5, BRAND_MID), (1.0, BRAND_B)];
    for (i, (t, c)) in stops.iter().enumerate() {
        let x = rect.left() + rect.width() * t;
        let c = fade(*c, alpha);
        mesh.colored_vertex(pos2(x, rect.top()), c);
        mesh.colored_vertex(pos2(x, rect.bottom()), c);
        if i > 0 {
            let k = (i * 2) as u32;
            mesh.add_triangle(k - 2, k - 1, k);
            mesh.add_triangle(k - 1, k + 1, k);
        }
    }
    painter.add(Shape::mesh(mesh));
}

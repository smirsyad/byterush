use super::anim::lerp_color;
use crate::model::{Category, ThemeId};
use egui::epaint::Shadow;
use egui::{Color32, Context, CornerRadius, Stroke, Visuals};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub bg: Color32,
    pub sidebar: Color32,
    pub surface: Color32,
    pub surface2: Color32,
    pub input: Color32,
    pub border: Color32,
    pub text: Color32,
    pub text_dim: Color32,
    pub text_faint: Color32,
    pub accent: Color32,
    pub accent_soft: Color32,
    pub on_accent: Color32,
    pub success: Color32,
    pub warning: Color32,
    pub danger: Color32,
    pub row_hover: Color32,
    pub row_sel: Color32,
    pub track: Color32,
    pub shadow: Color32,
}

/// Logo gradient stops (violet -> blue -> cyan), matching assets/icon.svg.
pub const BRAND_A: Color32 = Color32::from_rgb(139, 92, 255);
pub const BRAND_MID: Color32 = Color32::from_rgb(91, 124, 255);
pub const BRAND_B: Color32 = Color32::from_rgb(23, 195, 242);

/// (translation key, colour)
pub const ACCENTS: [(&str, Color32); 6] = [
    ("accent.byterush", Color32::from_rgb(98, 112, 255)),
    ("accent.violet", Color32::from_rgb(139, 92, 246)),
    ("accent.emerald", Color32::from_rgb(16, 185, 129)),
    ("accent.sunset", Color32::from_rgb(249, 115, 22)),
    ("accent.rose", Color32::from_rgb(236, 72, 153)),
    ("accent.cyan", Color32::from_rgb(6, 182, 212)),
];

/// Text colour for content on an accent fill: white, or near-black on light accents (a
/// Windows accent can be any colour), whichever has the higher WCAG contrast.
pub fn on_color(fill: Color32) -> Color32 {
    let lin = |c: u8| {
        let c = c as f32 / 255.0;
        if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    };
    let l = 0.2126 * lin(fill.r()) + 0.7152 * lin(fill.g()) + 0.0722 * lin(fill.b());
    let dark = Color32::from_rgb(24, 24, 27);
    // Contrast with white is 1.05 / (l + 0.05); with the dark text, (l + 0.05) / ~0.059.
    if 1.05 / (l + 0.05) >= (l + 0.05) / 0.059 { Color32::WHITE } else { dark }
}

/// Text colour on accent fills for a `Settings::accent` value. The Windows accent can be any
/// colour, so it gets whichever contrasts more. The built-in accents keep white text unless
/// white falls below 3:1 (emerald, sunset, cyan), where dark text reads much better.
pub fn on_accent_for(index: usize, accent: Color32) -> Color32 {
    if index == ACCENT_SYSTEM || white_contrast(accent) < 3.0 {
        on_color(accent)
    } else {
        Color32::WHITE
    }
}

fn luminance(c: Color32) -> f32 {
    let lin = |c: u8| {
        let c = c as f32 / 255.0;
        if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * lin(c.r()) + 0.7152 * lin(c.g()) + 0.0722 * lin(c.b())
}

/// WCAG contrast ratio of two colours (1..21).
pub fn contrast(a: Color32, b: Color32) -> f32 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// `c`, moved towards white (dark themes) or black (light themes) just enough to reach
/// `target` contrast against every one of `bgs`. Colours that already pass are unchanged.
fn ensure_contrast(c: Color32, bgs: &[Color32], target: f32, dark: bool) -> Color32 {
    let toward = if dark { Color32::WHITE } else { Color32::BLACK };
    for i in 0..=50 {
        let x = lerp_color(c, toward, i as f32 / 50.0);
        if bgs.iter().all(|b| contrast(x, *b) >= target) {
            return x;
        }
    }
    toward
}

fn white_contrast(c: Color32) -> f32 {
    1.05 / (luminance(c) + 0.05)
}

/// `Settings::accent` value that follows the Windows accent colour.
pub const ACCENT_SYSTEM: usize = 99;

/// Whether a theme is dark (`System` resolved with the OS setting).
pub fn is_dark(id: ThemeId, system_dark: bool) -> bool {
    let id = match id {
        ThemeId::System if system_dark => ThemeId::Graphite,
        ThemeId::System => ThemeId::Daylight,
        other => other,
    };
    base(id).dark
}

/// The accent colour for a `Settings::accent` value. The Windows accent uses the shade WinUI
/// apps use: a lighter one on dark themes, a darker one on light themes.
pub fn accent_color(index: usize, dark: bool) -> Color32 {
    if index == ACCENT_SYSTEM {
        if let Some(p) = crate::win32::accent_palette() {
            let c = if dark { p[1] } else { p[4] };
            return Color32::from_rgb(c[0], c[1], c[2]);
        }
        return ACCENTS[0].1;
    }
    ACCENTS[index % ACCENTS.len()].1
}

macro_rules! for_fields {
    ($m:ident) => {
        $m!(bg, sidebar, surface, surface2, input, border, text, text_dim, text_faint, accent,
            accent_soft, on_accent, success, warning, danger, row_hover, row_sel, track, shadow)
    };
}

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

/// The neutral colours that make up a theme; the rest is derived.
struct Base {
    dark: bool,
    bg: u32,
    sidebar: u32,
    surface: u32,
    surface2: u32,
    input: u32,
    border: u32,
    text: u32,
    dim: u32,
    faint: u32,
    track: u32,
}

#[rustfmt::skip]
fn base(id: ThemeId) -> Base {
    let b = |dark, bg, sidebar, surface, surface2, input, border, text, dim, faint, track| Base {
        dark, bg, sidebar, surface, surface2, input, border, text, dim, faint, track,
    };
    match id {
        ThemeId::System | ThemeId::Graphite =>
            b(true, 0x101217, 0x14161C, 0x181B22, 0x20242D, 0x0D0F13, 0x2A2E3A, 0xE7EAF1, 0x989EAE, 0x626878, 0x262A36),
        ThemeId::Midnight =>
            b(true, 0x000000, 0x060709, 0x0B0C0F, 0x14161B, 0x000000, 0x1E2128, 0xECEEF3, 0x9AA0AD, 0x5D6370, 0x191C22),
        ThemeId::Abyss =>
            b(true, 0x0B1220, 0x0E1628, 0x111B30, 0x17233D, 0x08101D, 0x22314F, 0xE3E9F5, 0x8FA0BF, 0x5A6A8A, 0x1B2945),
        ThemeId::Ember =>
            b(true, 0x17120F, 0x1C1613, 0x221B17, 0x2C231E, 0x120E0C, 0x3A2F28, 0xF1E9E2, 0xB3A395, 0x7A6B5F, 0x33291F),
        ThemeId::Contrast =>
            b(true, 0x000000, 0x000000, 0x0A0A0A, 0x161616, 0x000000, 0x8A8A8A, 0xFFFFFF, 0xE6E6E6, 0xB8B8B8, 0x3A3A3A),
        ThemeId::Daylight =>
            b(false, 0xF5F6F9, 0xEDEFF4, 0xFFFFFF, 0xF1F3F7, 0xFFFFFF, 0xDCE0E8, 0x181B22, 0x5E6574, 0x969CAA, 0xE1E5ED),
        ThemeId::Paper =>
            b(false, 0xF6F1E7, 0xEFE8DB, 0xFFFDF8, 0xF3ECDF, 0xFFFDF8, 0xE2D7C4, 0x2B2520, 0x6E6255, 0xA3968A, 0xE8DFCF),
        ThemeId::Frost =>
            b(false, 0xEEF3F8, 0xE5ECF4, 0xFBFDFF, 0xE9F0F7, 0xFFFFFF, 0xD3DEEA, 0x142033, 0x52627A, 0x8A9AB0, 0xDBE5F0),
    }
}

impl Palette {
    /// Builds the palette for a theme. `system_dark` decides what `System` means.
    pub fn for_theme(id: ThemeId, accent: Color32, system_dark: bool) -> Self {
        let id = match id {
            ThemeId::System if system_dark => ThemeId::Graphite,
            ThemeId::System => ThemeId::Daylight,
            other => other,
        };
        let b = base(id);
        let (bg, surface, text) = (rgb(b.bg), rgb(b.surface), rgb(b.text));
        let contrast = id == ThemeId::Contrast;
        // Text and status colours must stay readable on every surface they're drawn on:
        // secondary text 5.5:1, faint text and status colours 4.5:1 (WCAG AA for small text).
        let backs = [bg, rgb(b.sidebar), surface, rgb(b.surface2)];
        let fit = |c: Color32, target: f32| ensure_contrast(c, &backs, target, b.dark);
        Self {
            bg,
            sidebar: rgb(b.sidebar),
            surface,
            surface2: rgb(b.surface2),
            input: rgb(b.input),
            border: rgb(b.border),
            text,
            text_dim: fit(rgb(b.dim), 5.5),
            text_faint: fit(rgb(b.faint), 4.5),
            accent,
            accent_soft: lerp_color(surface, accent, if b.dark { 0.22 } else { 0.14 }),
            on_accent: Color32::WHITE,
            success: fit(if b.dark { rgb(0x22C55E) } else { rgb(0x16A34A) }, 4.5),
            warning: fit(if b.dark { rgb(0xEAB308) } else { rgb(0xCA8A04) }, 4.5),
            danger: fit(if b.dark { rgb(0xEF4444) } else { rgb(0xDC2626) }, 4.5),
            row_hover: lerp_color(bg, text, if contrast { 0.12 } else if b.dark { 0.05 } else { 0.04 }),
            row_sel: lerp_color(bg, accent, if contrast { 0.3 } else if b.dark { 0.16 } else { 0.13 }),
            track: rgb(b.track),
            shadow: Color32::from_black_alpha(if b.dark { 140 } else { 45 }),
        }
    }

    pub fn is_dark(&self) -> bool {
        let [r, g, b, _] = self.bg.to_array();
        (r as u32 * 299 + g as u32 * 587 + b as u32 * 114) / 1000 < 128
    }

    pub fn lerp(a: &Self, b: &Self, t: f32) -> Self {
        macro_rules! go {
            ($($f:ident),*) => { Palette { $($f: lerp_color(a.$f, b.$f, t)),* } };
        }
        for_fields!(go)
    }

    /// Largest per-channel difference to `other`, used to detect when a transition is done.
    pub fn distance(&self, other: &Self) -> u8 {
        let mut d = 0u8;
        macro_rules! go {
            ($($f:ident),*) => {
                $(
                    let (x, y) = (self.$f.to_array(), other.$f.to_array());
                    for i in 0..4 {
                        d = d.max(x[i].abs_diff(y[i]));
                    }
                )*
            };
        }
        for_fields!(go);
        d
    }
}

pub fn category_color(c: Category) -> Color32 {
    match c {
        Category::Compressed => Color32::from_rgb(245, 158, 11),
        Category::Documents => Color32::from_rgb(59, 130, 246),
        Category::Music => Color32::from_rgb(236, 72, 153),
        Category::Programs => Color32::from_rgb(139, 92, 246),
        Category::Video => Color32::from_rgb(239, 68, 68),
        Category::Images => Color32::from_rgb(20, 184, 166),
        Category::Other => Color32::from_rgb(148, 163, 184),
    }
}

pub fn apply(ctx: &Context, p: &Palette) {
    let dark = p.is_dark();
    let mut v = if dark { Visuals::dark() } else { Visuals::light() };
    v.override_text_color = Some(p.text);
    v.panel_fill = p.bg;
    v.window_fill = p.surface;
    v.extreme_bg_color = p.input;
    v.faint_bg_color = p.surface2;
    v.code_bg_color = p.surface2;
    v.window_stroke = Stroke::new(1.0f32, p.border);
    v.window_corner_radius = CornerRadius::same(12);
    v.menu_corner_radius = CornerRadius::same(10);
    v.window_shadow = Shadow { offset: [0, 10], blur: 28, spread: 0, color: p.shadow };
    v.popup_shadow = Shadow { offset: [0, 6], blur: 18, spread: 0, color: p.shadow };
    v.selection.bg_fill = lerp_color(p.input, p.accent, 0.45);
    v.selection.stroke = Stroke::new(1.0f32, p.text);
    v.hyperlink_color = p.accent;
    v.text_cursor.stroke = Stroke::new(2.0f32, p.accent);

    let r = CornerRadius::same(6);
    // Square (rounded) slider handles instead of circles, matching the rest of the UI.
    v.handle_shape = egui::style::HandleShape::Rect { aspect_ratio: 1.0 };
    let w = &mut v.widgets;
    w.noninteractive.bg_fill = p.surface;
    w.noninteractive.weak_bg_fill = p.surface;
    w.noninteractive.bg_stroke = Stroke::new(1.0f32, p.border);
    w.noninteractive.fg_stroke = Stroke::new(1.0f32, p.text_dim);
    w.noninteractive.corner_radius = r;

    w.inactive.bg_fill = p.surface2;
    w.inactive.weak_bg_fill = p.surface2;
    w.inactive.bg_stroke = Stroke::new(1.0f32, p.border);
    w.inactive.fg_stroke = Stroke::new(1.0f32, p.text);
    w.inactive.corner_radius = r;

    w.hovered.bg_fill = lerp_color(p.surface2, p.accent, 0.2);
    w.hovered.weak_bg_fill = lerp_color(p.surface2, p.accent, 0.14);
    w.hovered.bg_stroke = Stroke::new(1.0f32, lerp_color(p.border, p.accent, 0.6));
    w.hovered.fg_stroke = Stroke::new(1.5f32, p.text);
    w.hovered.corner_radius = r;

    w.active.bg_fill = lerp_color(p.surface2, p.accent, 0.35);
    w.active.weak_bg_fill = lerp_color(p.surface2, p.accent, 0.25);
    w.active.bg_stroke = Stroke::new(1.0f32, p.accent);
    w.active.fg_stroke = Stroke::new(2.0f32, p.text);
    w.active.corner_radius = r;

    w.open = w.hovered;
    ctx.set_visuals(v);
}

#[cfg(test)]
mod contrast_tests {
    use super::*;

    #[test]
    fn every_theme_is_readable() {
        let themes = [
            ThemeId::Graphite, ThemeId::Midnight, ThemeId::Abyss, ThemeId::Ember, ThemeId::Contrast,
            ThemeId::Daylight, ThemeId::Paper, ThemeId::Frost,
        ];
        for id in themes {
            let p = Palette::for_theme(id, ACCENTS[0].1, true);
            for (name, bg) in [("bg", p.bg), ("sidebar", p.sidebar), ("surface", p.surface), ("surface2", p.surface2)] {
                for (what, c, min) in [
                    ("text", p.text, 7.0),
                    ("text_dim", p.text_dim, 5.5),
                    ("text_faint", p.text_faint, 4.5),
                    ("success", p.success, 4.5),
                    ("warning", p.warning, 4.5),
                    ("danger", p.danger, 4.5),
                ] {
                    let r = contrast(c, bg);
                    assert!(r >= min - 0.01, "{id:?}: {what} on {name} is {r:.2}:1, needs {min}:1");
                }
            }
        }
    }
}

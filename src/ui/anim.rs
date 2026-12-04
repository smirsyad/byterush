//! Animation primitives. Every animated value in the UI goes through here so a
//! single "animation speed" / "reduce motion" setting controls all motion.

use egui::{Color32, Context, Id};
use std::sync::atomic::{AtomicU32, Ordering};

static SPEED: AtomicU32 = AtomicU32::new(0x3F80_0000); // 1.0f32
/// Seconds between transition frames; 0 = every display refresh. Set each frame.
static FRAME_INTERVAL: AtomicU32 = AtomicU32::new(0);
/// Seconds between frames for live data (download progress, counters). Set each frame.
static LIVE_INTERVAL: AtomicU32 = AtomicU32::new(0x3C88_8889); // 1/60 f32

/// Pacing for transitions (hover, dialogs, panels, toasts): 0.0 runs them at the display's
/// refresh rate (vsync paces the frames), infinity stops them (window asleep).
pub fn set_frame_interval(seconds: f32) {
    FRAME_INTERVAL.store(seconds.to_bits(), Ordering::Relaxed);
}

/// Pacing for live values that change for as long as downloads run. Capped (60 fps focused)
/// so a long download doesn't keep the GPU and CPU busy at 120+ fps.
pub fn set_live_interval(seconds: f32) {
    LIVE_INTERVAL.store(seconds.to_bits(), Ordering::Relaxed);
}

/// Asks for the next transition frame, respecting the pacing and sleep state.
#[track_caller]
pub fn request_frame(ctx: &Context) {
    request_at(ctx, f32::from_bits(FRAME_INTERVAL.load(Ordering::Relaxed)));
}

/// False while the window sleeps (minimized or in the tray).
pub fn awake() -> bool {
    f32::from_bits(LIVE_INTERVAL.load(Ordering::Relaxed)).is_finite()
}

/// Asks for the next frame of a live value.
#[track_caller]
pub fn request_live_frame(ctx: &Context) {
    request_at(ctx, f32::from_bits(LIVE_INTERVAL.load(Ordering::Relaxed)));
}

#[track_caller]
fn request_at(ctx: &Context, s: f32) {
    if s <= 0.0 {
        // Next display refresh: the swap chain's vsync paces it at 60/120/144 Hz.
        if crate::perf::enabled() {
            note_full_rate(std::panic::Location::caller());
        }
        ctx.request_repaint();
    } else if s.is_finite() {
        // Infinite means the window is asleep (minimized or in the tray): schedule nothing.
        request_after(ctx, s);
    }
}

/// Schedules the next frame `seconds` from now. egui shortens a requested delay by its
/// predicted frame time (about one display refresh), so that is added back here; otherwise
/// a 1/60 s request still runs at 120 fps on a 120 Hz display.
#[track_caller]
pub fn request_after(ctx: &Context, seconds: f32) {
    let predicted = ctx.input(|i| i.predicted_dt);
    ctx.request_repaint_after(std::time::Duration::from_secs_f32(seconds + predicted));
}

/// Perf log only: who asked for full-rate (display refresh) frames, by call site.
static FULL_RATE: std::sync::Mutex<Vec<(&'static std::panic::Location<'static>, u32)>> = std::sync::Mutex::new(Vec::new());

fn note_full_rate(at: &'static std::panic::Location<'static>) {
    let mut v = FULL_RATE.lock().unwrap();
    match v.iter_mut().find(|(l, _)| *l == at) {
        Some((_, n)) => *n += 1,
        None => v.push((at, 1)),
    }
}

/// Perf log only: the call sites that asked for full-rate frames since the last call, busiest first.
pub fn take_full_rate() -> Vec<(String, u32)> {
    let mut v: Vec<(String, u32)> = FULL_RATE.lock().unwrap().drain(..).map(|(l, n)| (format!("{}:{}", l.file(), l.line()), n)).collect();
    v.sort_by(|a, b| b.1.cmp(&a.1));
    v
}

pub fn set_speed(s: f32) {
    SPEED.store(s.max(0.0).to_bits(), Ordering::Relaxed);
}

pub fn speed() -> f32 {
    f32::from_bits(SPEED.load(Ordering::Relaxed))
}

pub fn enabled() -> bool {
    speed() > 0.01
}

/// Frame-rate independent exponential approach towards `target`.
/// `rate` is roughly "1 / time constant" in seconds. Keeps repainting until settled, at the
/// display's refresh rate (see `set_frame_interval`).
#[track_caller]
pub fn smooth(ctx: &Context, id: Id, target: f32, rate: f32) -> f32 {
    let (value, moving) = approach(ctx, id, target, rate);
    if moving {
        request_frame(ctx);
    }
    value
}

/// `smooth` for live data such as download progress and speeds: same easing, but its frames
/// are capped (see `set_live_interval`) because the value keeps changing while downloading.
#[track_caller]
pub fn smooth_live(ctx: &Context, id: Id, target: f32, rate: f32) -> f32 {
    let (value, moving) = approach(ctx, id, target, rate);
    if moving {
        request_live_frame(ctx);
    }
    value
}

fn approach(ctx: &Context, id: Id, target: f32, rate: f32) -> (f32, bool) {
    let sp = speed();
    let dt = ctx.input(|i| i.unstable_dt).clamp(0.0, 1.0 / 20.0);
    ctx.data_mut(|d| {
        let v: &mut f32 = d.get_temp_mut_or_insert_with(id, || target);
        if sp <= 0.01 || !v.is_finite() {
            *v = target;
            return (target, false);
        }
        let k = 1.0 - (-rate * sp * dt).exp();
        *v += (target - *v) * k;
        let eps = 0.001 * (1.0 + target.abs());
        if (target - *v).abs() <= eps {
            *v = target;
            (target, false)
        } else {
            (*v, true)
        }
    })
}

#[track_caller]
pub fn bool_anim(ctx: &Context, id: Id, on: bool, rate: f32) -> f32 {
    smooth(ctx, id, if on { 1.0 } else { 0.0 }, rate)
}

#[track_caller]
pub fn smooth_color(ctx: &Context, id: Id, target: Color32, rate: f32) -> Color32 {
    let a = target.to_array();
    // Spelled out rather than a closure, so #[track_caller] reaches the caller (perf log).
    let c = [
        smooth(ctx, id.with(0usize), a[0] as f32, rate),
        smooth(ctx, id.with(1usize), a[1] as f32, rate),
        smooth(ctx, id.with(2usize), a[2] as f32, rate),
        smooth(ctx, id.with(3usize), a[3] as f32, rate),
    ];
    let b = |v: f32| v.round().clamp(0.0, 255.0) as u8;
    Color32::from_rgba_premultiplied(b(c[0]), b(c[1]), b(c[2]), b(c[3]))
}

pub fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

pub fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let (a, b) = (a.to_array(), b.to_array());
    let f = |i: usize| (a[i] as f32 + (b[i] as f32 - a[i] as f32) * t).round() as u8;
    Color32::from_rgba_premultiplied(f(0), f(1), f(2), f(3))
}

pub fn fade(c: Color32, t: f32) -> Color32 {
    c.gamma_multiply(t.clamp(0.0, 1.0))
}

pub fn ease_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

pub fn ease_in_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
    }
}

pub fn ease_out_back(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    let c1 = 1.70158;
    let c3 = c1 + 1.0;
    1.0 + c3 * (t - 1.0).powi(3) + c1 * (t - 1.0).powi(2)
}

/// Linear 0..1 progress of a time-based animation that began at `start`.
pub fn progress(now: f64, start: f64, duration: f32) -> f32 {
    if !enabled() {
        return 1.0;
    }
    (((now - start) as f32) * speed() / duration).clamp(0.0, 1.0)
}

/// Like `smooth`, but jumps straight to `target` when the stored value is more than
/// `max_jump` away. Lets long lists animate only nearby rows: a row that was far off-screen
/// appears in place instead of flying in from its old position.
#[track_caller]
pub fn smooth_near(ctx: &Context, id: Id, target: f32, rate: f32, max_jump: f32) -> f32 {
    let far = ctx.data(|d| d.get_temp::<f32>(id)).is_some_and(|v| (v - target).abs() > max_jump);
    if far {
        ctx.data_mut(|d| d.insert_temp(id, target));
        return target;
    }
    smooth(ctx, id, target, rate)
}


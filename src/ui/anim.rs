//! Animation primitives. Every animated value in the UI goes through here so a
//! single "animation speed" / "reduce motion" setting controls all motion.

use egui::{Color32, Context, Id};
use std::sync::atomic::{AtomicU32, Ordering};

static SPEED: AtomicU32 = AtomicU32::new(0x3F80_0000); // 1.0f32
/// Seconds between animation frames (set each frame from focus/minimized state).
static FRAME_INTERVAL: AtomicU32 = AtomicU32::new(0x3C88_8889); // 1/60 f32

/// Caps how often running animations redraw: about 60 fps focused, less in the background.
pub fn set_frame_interval(seconds: f32) {
    FRAME_INTERVAL.store(seconds.to_bits(), Ordering::Relaxed);
}

/// Asks for the next animation frame, respecting the pacing cap and sleep state.
pub fn request_frame(ctx: &Context) {
    let s = f32::from_bits(FRAME_INTERVAL.load(Ordering::Relaxed));
    // Infinite means the window is asleep (minimized or in the tray): schedule nothing.
    if s.is_finite() {
        request_after(ctx, s);
    }
}

/// Schedules the next frame `seconds` from now. egui shortens a requested delay by its
/// predicted frame time (about one display refresh), so that is added back here; otherwise
/// a 1/60 s request still runs at 120 fps on a 120 Hz display.
pub fn request_after(ctx: &Context, seconds: f32) {
    let predicted = ctx.input(|i| i.predicted_dt);
    ctx.request_repaint_after(std::time::Duration::from_secs_f32(seconds + predicted));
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
/// `rate` is roughly "1 / time constant" in seconds. Keeps repainting until settled.
pub fn smooth(ctx: &Context, id: Id, target: f32, rate: f32) -> f32 {
    let sp = speed();
    let dt = ctx.input(|i| i.unstable_dt).clamp(0.0, 1.0 / 20.0);
    let (value, moving) = ctx.data_mut(|d| {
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
    });
    if moving {
        request_frame(ctx);
    }
    value
}

pub fn bool_anim(ctx: &Context, id: Id, on: bool, rate: f32) -> f32 {
    smooth(ctx, id, if on { 1.0 } else { 0.0 }, rate)
}

pub fn smooth_color(ctx: &Context, id: Id, target: Color32, rate: f32) -> Color32 {
    let a = target.to_array();
    let c: [f32; 4] = std::array::from_fn(|i| smooth(ctx, id.with(i), a[i] as f32, rate));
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
pub fn smooth_near(ctx: &Context, id: Id, target: f32, rate: f32, max_jump: f32) -> f32 {
    let far = ctx.data(|d| d.get_temp::<f32>(id)).is_some_and(|v| (v - target).abs() > max_jump);
    if far {
        ctx.data_mut(|d| d.insert_temp(id, target));
        return target;
    }
    smooth(ctx, id, target, rate)
}

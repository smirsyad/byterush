//! Opt-in performance logging. Set `BYTERUSH_PERF=<file>` to append timing summaries
//! (count, average, p95 and max in milliseconds per section) to that file every 5 seconds.
//! With the variable unset, every call is a cheap no-op.

use std::collections::BTreeMap;
use std::io::Write;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

struct State {
    start: Instant,
    last_flush: Instant,
    file: std::fs::File,
    data: BTreeMap<&'static str, Vec<f64>>,
}

fn state() -> Option<&'static Mutex<State>> {
    static STATE: OnceLock<Option<Mutex<State>>> = OnceLock::new();
    STATE
        .get_or_init(|| {
            let path = std::env::var_os("BYTERUSH_PERF")?;
            let file = std::fs::OpenOptions::new().create(true).append(true).open(path).ok()?;
            let now = Instant::now();
            Some(Mutex::new(State { start: now, last_flush: now, file, data: BTreeMap::new() }))
        })
        .as_ref()
}

pub fn enabled() -> bool {
    state().is_some()
}

pub fn record(name: &'static str, d: Duration) {
    let Some(m) = state() else { return };
    let mut s = m.lock().unwrap();
    s.data.entry(name).or_default().push(d.as_secs_f64() * 1000.0);
    if s.last_flush.elapsed() >= Duration::from_secs(5) {
        flush(&mut s);
    }
}

/// Times `f` under `name` when logging is enabled.
pub fn time<R>(name: &'static str, f: impl FnOnce() -> R) -> R {
    if !enabled() {
        return f();
    }
    let t = Instant::now();
    let r = f();
    record(name, t.elapsed());
    r
}

/// Writes a one-off line (e.g. startup figures) immediately.
pub fn note(msg: &str) {
    let Some(m) = state() else { return };
    let mut s = m.lock().unwrap();
    let t = s.start.elapsed().as_secs_f64();
    let _ = writeln!(s.file, "[{t:7.2}s] {msg}");
}

fn flush(s: &mut State) {
    let t = s.start.elapsed().as_secs_f64();
    let data = std::mem::take(&mut s.data);
    for (name, mut v) in data {
        v.sort_by(|a, b| a.total_cmp(b));
        let n = v.len();
        let avg = v.iter().sum::<f64>() / n as f64;
        let p95 = v[((n as f64 * 0.95) as usize).min(n - 1)];
        let max = v[n - 1];
        let _ = writeln!(s.file, "[{t:7.2}s] {name:<22} n={n:<5} avg={avg:8.3}ms p95={p95:8.3}ms max={max:8.3}ms");
    }
    let _ = s.file.flush();
    s.last_flush = Instant::now();
}

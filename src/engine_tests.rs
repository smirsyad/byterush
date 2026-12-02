use super::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

const FORBIDDEN: &[u8] = b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
const TOO_MANY: &[u8] = b"HTTP/1.1 429 Too Many Requests\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";

#[test]
fn rate_limited_server_still_completes_with_fewer_connections() {
    let e = env("ratelimit");
    let data = Arc::new(pattern(6 * 1024 * 1024));
    // Allows 2 downloads at a time (+1 for the probe that may still be closing).
    let port = e.rt.block_on(serve_full(data.clone(), true, 2, None, 3, usize::MAX, 0));
    let id = add(&e, port, 8);
    let rec = wait(&e, id, 60, |i| i.rec.lock().status == Status::Completed);
    assert_eq!(std::fs::read(rec.path()).unwrap(), *data);
}

fn pattern(len: usize) -> Vec<u8> {
    (0..len).map(|i| (i.wrapping_mul(31) ^ (i >> 9)) as u8).collect()
}

/// Minimal HTTP file server. `ranges` toggles Range support; `delay_ms` throttles each 16 KB chunk.
async fn serve(data: Arc<Vec<u8>>, ranges: bool, delay_ms: u64) -> u16 {
    serve_auth(data, ranges, delay_ms, None).await
}

/// Like `serve`, but answers 403 unless the request carries `cookie: <required>`.
async fn serve_auth(data: Arc<Vec<u8>>, ranges: bool, delay_ms: u64, required: Option<&'static str>) -> u16 {
    serve_full(data, ranges, delay_ms, required, usize::MAX, usize::MAX, 0).await
}

/// Full test server: answers 429 while more than `max_conns` downloads are in flight.
async fn serve_full(
    data: Arc<Vec<u8>>,
    ranges: bool,
    delay_ms: u64,
    required: Option<&'static str>,
    max_conns: usize,
    // Ranges starting at or after this byte are served 6x slower (a lagging connection).
    slow_from: usize,
    // 0: any free port.
    bind_port: u16,
) -> u16 {
    let l = TcpListener::bind(("127.0.0.1", bind_port)).await.unwrap();
    let port = l.local_addr().unwrap().port();
    let in_flight = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    tokio::spawn(async move {
        loop {
            let Ok((mut s, _)) = l.accept().await else { return };
            let data = data.clone();
            let in_flight = in_flight.clone();
            tokio::spawn(async move {
                struct Slot(Arc<std::sync::atomic::AtomicUsize>);
                impl Drop for Slot {
                    fn drop(&mut self) {
                        self.0.fetch_sub(1, Relaxed);
                    }
                }
                let _slot = Slot(in_flight.clone());
                if in_flight.fetch_add(1, Relaxed) >= max_conns {
                    let _ = s.write_all(TOO_MANY).await;
                    return;
                }
                let mut buf = [0u8; 8192];
                let mut req = Vec::new();
                loop {
                    let n = s.read(&mut buf).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    req.extend_from_slice(&buf[..n]);
                    if req.windows(4).any(|w| w == b"\r\n\r\n") {
                        break;
                    }
                }
                let text = String::from_utf8_lossy(&req).to_lowercase();
                let range = text
                    .lines()
                    .find_map(|l| l.strip_prefix("range: bytes="))
                    .map(|r| r.trim().to_string());
                if text.contains("referer: https://reject.me") {
                    return; // drop the connection without answering
                }
                if let Some(c) = required {
                    if !text.contains(&format!("cookie: {c}")) {
                        let _ = s.write_all(FORBIDDEN).await;
                        return;
                    }
                }
                let total = data.len();
                let (status, start, end) = match (ranges, range) {
                    (true, Some(r)) => {
                        let (a, b) = r.split_once('-').unwrap();
                        let a: usize = a.parse().unwrap();
                        let b = if b.is_empty() {
                            total - 1
                        } else {
                            b.parse::<usize>().unwrap().min(total - 1)
                        };
                        (206, a, b + 1)
                    }
                    _ => (200, 0, total),
                };
                let mut head = format!(
                    "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n",
                    end - start
                );
                if status == 206 {
                    head += &format!("Content-Range: bytes {}-{}/{}\r\n", start, end - 1, total);
                }
                head += "\r\n";
                if s.write_all(head.as_bytes()).await.is_err() {
                    return;
                }
                for chunk in data[start..end].chunks(16 * 1024) {
                    if s.write_all(chunk).await.is_err() {
                        return;
                    }
                    if delay_ms > 0 {
                        let d = if start >= slow_from { delay_ms * 6 } else { delay_ms };
                        tokio::time::sleep(Duration::from_millis(d)).await;
                    }
                }
            });
        }
    });
    port
}

struct Env {
    rt: tokio::runtime::Runtime,
    dir: PathBuf,
    engine: Engine,
}

fn env(name: &str) -> Env {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()
        .unwrap();
    let dir = std::env::temp_dir().join(format!("byterush-test-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let engine = Engine::with_data_file(rt.handle().clone(), dir.join("state.json"));
    Env { rt, dir, engine }
}

fn add(e: &Env, port: u16, conns: u8) -> u64 {
    e.engine.add(AddOptions {
        checksum: None,
        checksum_source: None,
        find_checksum: false,
        overwrite: false,
        url: format!("http://127.0.0.1:{port}/files/data.bin"),
        file_name: None,
        save_dir: e.dir.clone(),
        connections: conns,
        queue_id: None,
        start: true,
        size_hint: None,
        resumable_hint: false,
        headers: Vec::new(),
    })
}

fn wait(e: &Env, id: u64, secs: u64, cond: impl Fn(&Item) -> bool) -> DownloadRecord {
    let deadline = Instant::now() + Duration::from_secs(secs);
    loop {
        let item = e.engine.items().into_iter().find(|i| i.id == id).unwrap();
        if cond(&item) {
            return item.rec.lock().clone();
        }
        if let Status::Failed(err) = &item.rec.lock().status {
            panic!("download failed: {err}");
        }
        assert!(Instant::now() < deadline, "timed out; status {:?}", item.rec.lock().status);
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn multi_connection_download_is_byte_exact() {
    let e = env("multi");
    let data = Arc::new(pattern(5 * 1024 * 1024 + 12_345));
    // Throttled a little so the parts can be inspected mid-download.
    let port = e.rt.block_on(serve(data.clone(), true, 1));
    let id = add(&e, port, 8);
    let live = wait(&e, id, 30, |i| i.rec.lock().status == Status::Downloading);
    assert!(live.segments.len() >= 8, "expected 8+ parts, got {}", live.segments.len());
    let rec = wait(&e, id, 30, |i| i.rec.lock().status == Status::Completed);
    assert!(rec.resumable);
    assert_eq!(rec.total_size, Some(data.len() as u64));
    // Finished downloads keep only their size, not the part map.
    assert!(rec.segments.is_empty());
    assert_eq!(rec.downloaded(), data.len() as u64);
    assert_eq!(std::fs::read(rec.path()).unwrap(), *data);
}

#[test]
fn pause_then_resume_completes_correctly() {
    let e = env("resume");
    let data = Arc::new(pattern(8 * 1024 * 1024));
    // About 3 MB/s per connection so the pause lands mid-download.
    let port = e.rt.block_on(serve(data.clone(), true, 5));
    let id = add(&e, port, 4);
    wait(&e, id, 10, |i| i.rec.lock().downloaded() > 512 * 1024);
    e.engine.pause(id);
    let paused = wait(&e, id, 10, |i| !i.is_running());
    assert_eq!(paused.status, Status::Stopped);
    let done_at_pause = paused.downloaded();
    assert!(done_at_pause > 0 && done_at_pause < data.len() as u64, "paused at {done_at_pause}");

    e.engine.start(id);
    let rec = wait(&e, id, 40, |i| i.rec.lock().status == Status::Completed);
    assert_eq!(std::fs::read(rec.path()).unwrap(), *data);
    assert_eq!(rec.downloaded(), data.len() as u64);
}

#[test]
fn server_without_range_support_uses_single_stream() {
    let e = env("norange");
    let data = Arc::new(pattern(1024 * 1024 + 7));
    let port = e.rt.block_on(serve(data.clone(), false, 1));
    let id = add(&e, port, 8);
    let live = wait(&e, id, 30, |i| i.rec.lock().status == Status::Downloading);
    assert_eq!(live.segments.len(), 1);
    let rec = wait(&e, id, 30, |i| i.rec.lock().status == Status::Completed);
    assert!(!rec.resumable);
    assert_eq!(std::fs::read(rec.path()).unwrap(), *data);
}

#[test]
fn speed_limit_is_respected() {
    let e = env("limit");
    let data = Arc::new(pattern(1024 * 1024));
    let port = e.rt.block_on(serve(data.clone(), true, 0));
    let mut s = e.engine.settings();
    s.speed_limit_enabled = true;
    s.speed_limit_kbps = 512;
    e.engine.update_settings(s);
    let t0 = Instant::now();
    let id = add(&e, port, 4);
    let rec = wait(&e, id, 30, |i| i.rec.lock().status == Status::Completed);
    let secs = t0.elapsed().as_secs_f64();
    // 1 MB at 512 KB/s takes about 2 s (the small burst allowance makes it slightly faster).
    assert!(secs > 1.4, "finished too fast: {secs:.2}s");
    assert_eq!(std::fs::read(rec.path()).unwrap(), *data);
}

#[test]
fn file_names_and_headers() {
    assert_eq!(
        util::parse_content_disposition(r#"attachment; filename="a b.zip""#),
        Some("a b.zip".into())
    );
    assert_eq!(
        util::parse_content_disposition("attachment; filename=x.bin; filename*=UTF-8''r%C3%A9sum%C3%A9.pdf"),
        Some("résumé.pdf".into())
    );
    let e = env("names");
    let data = Arc::new(pattern(4096));
    let port = e.rt.block_on(serve(data, true, 0));
    let a = add(&e, port, 1);
    let b = add(&e, port, 1);
    let ra = wait(&e, a, 10, |i| i.rec.lock().status == Status::Completed);
    let rb = wait(&e, b, 10, |i| i.rec.lock().status == Status::Completed);
    assert_eq!(ra.file_name, "data.bin");
    assert_eq!(rb.file_name, "data (1).bin");
}

#[test]
fn browser_session_headers_are_forwarded() {
    let e = env("cookies");
    let data = Arc::new(pattern(3 * 1024 * 1024));
    let port = e.rt.block_on(serve_auth(data.clone(), true, 0, Some("session=abc123")));
    let id = e.engine.add(AddOptions {
        checksum: None,
        checksum_source: None,
        find_checksum: false,
        overwrite: false,
        url: format!("http://127.0.0.1:{port}/private/file.bin"),
        file_name: None,
        save_dir: e.dir.clone(),
        connections: 4,
        queue_id: None,
        start: true,
        size_hint: None,
        resumable_hint: false,
        headers: vec![
            ("cookie".into(), "session=abc123".into()),
            ("referer".into(), "https://example.com/page".into()),
        ],
    });
    let rec = wait(&e, id, 30, |i| i.rec.lock().status == Status::Completed);
    assert_eq!(std::fs::read(rec.path()).unwrap(), *data);
    // The cookie is forgotten once the download is done; the referer is kept.
    assert!(rec.headers.iter().all(|(k, _)| k != "cookie"));
    assert!(rec.headers.iter().any(|(k, _)| k == "referer"));
}

#[test]
fn rejected_browser_headers_fall_back_to_cookie_only() {
    let e = env("fallback");
    let data = Arc::new(pattern(1024 * 1024));
    // This server drops any request carrying a referer, like some bot-protected mirrors do.
    let port = e.rt.block_on(serve_auth(data.clone(), true, 0, Some("session=abc123")));
    let id = e.engine.add(AddOptions {
        checksum: None,
        checksum_source: None,
        find_checksum: false,
        overwrite: false,
        url: format!("http://127.0.0.1:{port}/f.bin"),
        file_name: None,
        save_dir: e.dir.clone(),
        connections: 2,
        queue_id: None,
        start: true,
        size_hint: None,
        resumable_hint: false,
        headers: vec![
            ("cookie".into(), "session=abc123".into()),
            ("referer".into(), "https://reject.me/".into()),
        ],
    });
    let rec = wait(&e, id, 30, |i| i.rec.lock().status == Status::Completed);
    assert_eq!(std::fs::read(rec.path()).unwrap(), *data);
    assert!(rec.headers.iter().all(|(k, _)| k != "referer"), "referer should have been dropped");
}

/// Load/save cost for a large history. Run with:
///   BYTERUSH_BENCH_STATE=<state.json> cargo test --release bench_history -- --ignored --nocapture
#[test]
#[ignore]
fn bench_history() {
    let Some(src) = std::env::var_os("BYTERUSH_BENCH_STATE") else { return };
    let e = env("bench");
    let file = e.dir.join("state.json");
    std::fs::copy(&src, &file).unwrap();
    let t = Instant::now();
    let engine = Engine::with_data_file(e.rt.handle().clone(), file.clone());
    let load = t.elapsed();
    let n = engine.items().len();
    let mut saves = Vec::new();
    for _ in 0..5 {
        let t = Instant::now();
        engine.0.save();
        saves.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    let size = std::fs::metadata(&file).unwrap().len();
    let t = Instant::now();
    for _ in 0..20 {
        engine.0.tick_stats(0.5);
    }
    let tick = t.elapsed().as_secs_f64() * 1000.0 / 20.0;
    println!(
        "BENCH {n} records: load {:.1} ms, save avg {:.1} ms (max {:.1}), file {:.2} MB, tick_stats {:.3} ms",
        load.as_secs_f64() * 1000.0,
        saves.iter().sum::<f64>() / saves.len() as f64,
        saves.iter().cloned().fold(0.0, f64::max),
        size as f64 / 1_048_576.0,
        tick
    );
}

/// CPU time used by this process so far, in seconds (user + kernel).
fn process_cpu_secs() -> f64 {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        extern "system" {
            fn GetCurrentProcess() -> isize;
            fn GetProcessTimes(p: isize, c: *mut u64, e: *mut u64, k: *mut u64, u: *mut u64) -> i32;
        }
        let (mut c, mut e, mut k, mut u) = (0u64, 0u64, 0u64, 0u64);
        unsafe { GetProcessTimes(GetCurrentProcess(), &mut c, &mut e, &mut k, &mut u) };
        (k + u) as f64 / 1e7
    }
    #[cfg(not(windows))]
    {
        0.0
    }
}

/// Throughput benchmark (opt-in): 512 MiB from a local server at full speed, 16 connections.
/// `cargo test --release bench_throughput -- --ignored --nocapture`
#[test]
#[ignore]
fn bench_throughput() {
    let e = env("throughput");
    let size = 512 * 1024 * 1024;
    let data = Arc::new(pattern(size));
    let port = e.rt.block_on(serve(data.clone(), true, 0));
    let (t0, c0) = (Instant::now(), process_cpu_secs());
    let id = add(&e, port, 16);
    let rec = wait(&e, id, 300, |i| i.rec.lock().status == Status::Completed);
    let (secs, cpu) = (t0.elapsed().as_secs_f64(), process_cpu_secs() - c0);
    let ok = std::fs::read(rec.path()).map(|d| d == *data).unwrap_or(false);
    println!(
        "BENCH 512 MiB, 16 connections: {:.2} s, {:.0} MB/s, CPU {:.2} s (test server included), byte-exact: {ok}",
        secs,
        size as f64 / 1e6 / secs,
        cpu
    );
    assert!(ok);
}

/// Which HTTP version ByteRush's download connections get from an HTTPS CDN (opt-in, needs
/// the network). HTTP/2 means all parts share one connection.
#[test]
#[ignore]
fn http_version_check() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let e = env("httpver");
    let url = "https://github.com/smirsyad/byterush/releases/download/v0.2.0/ByteRush-0.2.0-setup-x64.exe";
    let client = e.engine.0.part_client().clone();
    rt.block_on(async {
        let reqs = (0..4u64).map(|k| {
            let c = client.clone();
            async move {
                let r = c.get(url).header(RANGE, format!("bytes={}-{}", k * 100_000, k * 100_000 + 99_999)).send().await.unwrap();
                (r.version(), r.remote_addr())
            }
        });
        for (k, (v, addr)) in futures_util::future::join_all(reqs).await.into_iter().enumerate() {
            println!("HTTPVER part {k}: {v:?} via {addr:?}");
        }
    });
}

/// While downloading over several connections the file is sparse (no zero-filling before far
/// writes); once complete it is an ordinary file with exactly the right bytes.
#[cfg(windows)]
#[test]
fn file_is_sparse_while_downloading_and_ordinary_after() {
    use std::os::windows::fs::MetadataExt;
    const SPARSE: u32 = 0x200;
    let e = env("sparse");
    let data = Arc::new(pattern(8 * 1024 * 1024));
    let port = e.rt.block_on(serve(data.clone(), true, 2));
    let id = add(&e, port, 4);
    let rec = wait(&e, id, 30, |i| i.rec.lock().downloaded() > 512 * 1024);
    let attrs = std::fs::metadata(rec.path()).unwrap().file_attributes();
    assert!(attrs & SPARSE != 0, "expected a sparse file while downloading, attributes {attrs:#x}");
    let rec = wait(&e, id, 60, |i| i.rec.lock().status == Status::Completed);
    let attrs = std::fs::metadata(rec.path()).unwrap().file_attributes();
    assert!(attrs & SPARSE == 0, "expected an ordinary file when done, attributes {attrs:#x}");
    assert_eq!(std::fs::read(rec.path()).unwrap(), *data);
}

/// Endgame: two connections on a 3 MB file start with 1.5 MB each. When one finishes, the
/// other's remainder is under the normal 2 MB split size, so before this change the free
/// connection just stopped. Now it takes over half of the remaining part.
#[test]
fn free_connection_helps_with_the_last_part() {
    let e = env("endgame");
    let data = Arc::new(pattern(3 * 1024 * 1024));
    // The second half comes in 6x slower: its connection lags behind the first.
    let port = e.rt.block_on(serve_full(data.clone(), true, 4, None, usize::MAX, data.len() / 2, 0));
    let id = add(&e, port, 2);
    let rec = wait(&e, id, 60, |i| {
        let r = i.rec.lock();
        r.segments.len() >= 3 || r.status == Status::Completed
    });
    assert!(rec.segments.len() >= 3, "no endgame split happened (status {:?})", rec.status);
    let rec = wait(&e, id, 60, |i| i.rec.lock().status == Status::Completed);
    assert_eq!(std::fs::read(rec.path()).unwrap(), *data);
}

/// CPU at a realistic speed (opt-in): 512 MiB limited to 100 MB/s, 16 connections.
#[test]
#[ignore]
fn bench_cpu_at_100mbs() {
    let e = env("cpu100");
    let mut s = e.engine.settings();
    s.speed_limit_enabled = true;
    s.speed_limit_kbps = 100 * 1000 * 1000 / 1024;
    e.engine.update_settings(s);
    let size = 512 * 1024 * 1024;
    let data = Arc::new(pattern(size));
    let port = e.rt.block_on(serve(data.clone(), true, 0));
    let (t0, c0) = (Instant::now(), process_cpu_secs());
    let id = add(&e, port, 16);
    wait(&e, id, 120, |i| i.rec.lock().status == Status::Completed);
    let (secs, cpu) = (t0.elapsed().as_secs_f64(), process_cpu_secs() - c0);
    println!("CPU100 {:.1} s, {:.0} MB/s, CPU {:.2} s = {:.1}% of one core (test server included)", secs, size as f64 / 1e6 / secs, cpu, cpu / secs * 100.0);
}

/// Real-world download speed (opt-in, needs the network): BYTERUSH_BENCH_URL, 8 connections.
#[test]
#[ignore]
fn bench_real_url() {
    let url = std::env::var("BYTERUSH_BENCH_URL").expect("set BYTERUSH_BENCH_URL");
    let e = env("realurl");
    let id = e.engine.add(AddOptions {
        checksum: None,
        checksum_source: None,
        find_checksum: false,
        overwrite: false,
        url,
        file_name: None,
        save_dir: e.dir.clone(),
        connections: 8,
        queue_id: None,
        start: true,
        size_hint: None,
        resumable_hint: false,
        headers: Vec::new(),
    });
    let t0 = Instant::now();
    let rec = wait(&e, id, 600, |i| i.rec.lock().status == Status::Completed);
    let secs = t0.elapsed().as_secs_f64();
    let size = rec.total_size.unwrap_or(0);
    println!("REAL {} MB in {:.1} s = {:.1} MB/s", size / 1_000_000, secs, size as f64 / 1e6 / secs);
    let _ = std::fs::remove_dir_all(&e.dir);
}


/// The network goes away and comes back: a download that failed because nothing answered
/// continues by itself once its server is reachable again.
#[test]
fn download_resumes_when_the_network_is_back() {
    let e = env("netback");
    let mut st = e.engine.settings();
    st.max_retries = 0;
    st.auto_resume = true;
    e.engine.update_settings(st);
    // A port nothing listens on yet.
    let port = { std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port() };
    let id = add(&e, port, 4);
    let _ = wait(&e, id, 30, |i| matches!(i.rec.lock().status, Status::Failed(_)));
    let item = e.engine.items().into_iter().find(|i| i.id == id).unwrap();
    assert!(item.net_failed.load(Relaxed), "a refused connection should count as a network failure");
    // The "network" comes back.
    let data = Arc::new(pattern(3 * 1024 * 1024));
    e.rt.block_on(serve_full(data.clone(), true, 0, None, usize::MAX, usize::MAX, port));
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let r = item.rec.lock().clone();
        if r.status == Status::Completed {
            assert_eq!(std::fs::read(r.path()).unwrap(), *data);
            break;
        }
        assert!(Instant::now() < deadline, "did not resume; status {:?}", r.status);
        // The app's tick loop runs this every 5 s; tests don't start that loop.
        e.engine.0.tick_reconnect();
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// A speed limit set on one download while it runs takes effect and is remembered.
#[test]
fn per_download_speed_limit() {
    let e = env("dllimit");
    let data = Arc::new(pattern(2 * 1024 * 1024));
    let port = e.rt.block_on(serve(data.clone(), true, 0));
    let id = e.engine.add(AddOptions {
        checksum: None,
        checksum_source: None,
        find_checksum: false,
        overwrite: false,
        url: format!("http://127.0.0.1:{port}/files/data.bin"),
        file_name: None,
        save_dir: e.dir.clone(),
        connections: 4,
        queue_id: None,
        start: false,
        size_hint: None,
        resumable_hint: false,
        headers: Vec::new(),
    });
    e.engine.set_speed_limit(&[id], 512);
    let t0 = Instant::now();
    e.engine.start(id);
    let rec = wait(&e, id, 30, |i| i.rec.lock().status == Status::Completed);
    let secs = t0.elapsed().as_secs_f64();
    assert_eq!(rec.speed_limit_kbps, 512);
    assert!(secs > 2.8, "2 MB at 512 KB/s should take about 4 s, took {secs:.1} s");
    assert_eq!(std::fs::read(rec.path()).unwrap(), *data);
}

#[test]
fn failure_kinds() {
    let full = anyhow::Error::from(std::io::Error::from_raw_os_error(112)).context("disk write failed");
    assert!(is_disk_full(&full));
    let full2 = anyhow::Error::from(std::io::Error::from_raw_os_error(39));
    assert!(is_disk_full(&full2));
    let refused = anyhow::Error::from(std::io::Error::from(std::io::ErrorKind::ConnectionRefused)).context("connection failed");
    assert!(is_network_error(&refused) && !is_disk_full(&refused));
    let not_found = anyhow::anyhow!("server responded 404 Not Found");
    assert!(!is_network_error(&not_found));
}

/// Live values on this machine (opt-in): `cargo test --release power_state -- --ignored --nocapture`
#[test]
#[ignore]
fn power_state() {
    println!("POWER on battery: {} | metered connection: {}", crate::win32::on_battery(), crate::win32::is_metered());
}

/// A file of the same name in the folder: "keep both" renames the new download, "replace"
/// overwrites the old file.
#[test]
fn existing_file_keep_both_or_replace() {
    let e = env("existing");
    let data = Arc::new(pattern(256 * 1024));
    let port = e.rt.block_on(serve(data.clone(), true, 0));
    let old = e.dir.join("data.bin");
    std::fs::write(&old, b"old file").unwrap();
    let mut opts = |overwrite: bool| AddOptions {
        checksum: None,
        checksum_source: None,
        find_checksum: false,
        overwrite,
        url: format!("http://127.0.0.1:{port}/files/data.bin"),
        file_name: None,
        save_dir: e.dir.clone(),
        connections: 2,
        queue_id: None,
        start: true,
        size_hint: None,
        resumable_hint: false,
        headers: Vec::new(),
    };
    let keep = e.engine.add(opts(false));
    let rec = wait(&e, keep, 30, |i| i.rec.lock().status == Status::Completed);
    assert_eq!(rec.file_name, "data (1).bin");
    assert_eq!(std::fs::read(&old).unwrap(), b"old file");
    // Replace: the list already has "data (1).bin", not "data.bin", so the old file is replaced.
    let _ = &mut opts;
    let replace = e.engine.add(opts(true));
    let rec = wait(&e, replace, 30, |i| i.rec.lock().status == Status::Completed);
    assert_eq!(rec.file_name, "data.bin");
    assert_eq!(std::fs::read(&old).unwrap(), *data);
}

/// Export, then import into a fresh copy: downloads and queues come over, and importing the
/// same file again adds nothing.
#[test]
fn export_and_import() {
    let a = env("export");
    let data = Arc::new(pattern(128 * 1024));
    let port = a.rt.block_on(serve(data.clone(), true, 0));
    let id = add(&a, port, 2);
    wait(&a, id, 30, |i| i.rec.lock().status == Status::Completed);
    let q = a.engine.add_queue("Nightly");
    let mut st = a.engine.settings();
    st.connections = 12;
    a.engine.update_settings(st);
    let file = a.dir.join("backup.json");
    a.engine.export(&file).unwrap();

    let b = env("import");
    let sum = b.engine.import(&file).unwrap();
    assert_eq!(sum.downloads, 1);
    assert!(sum.queues >= 1, "the Nightly queue should come over");
    assert!(b.engine.queues().iter().any(|x| x.name == "Nightly"));
    assert_eq!(b.engine.settings().connections, 12);
    let again = b.engine.import(&file).unwrap();
    assert_eq!(again.downloads, 0, "importing twice must not duplicate downloads");
    let _ = q;
}

/// Microsoft Defender on a harmless file (opt-in; takes a few seconds):
/// `cargo test --release defender_scan -- --ignored --nocapture`
#[test]
#[ignore]
fn defender_scan() {
    let p = std::env::temp_dir().join(format!("byterush-scan-{}.txt", std::process::id()));
    std::fs::write(&p, b"just some harmless text").unwrap();
    let t = Instant::now();
    let r = scan_with_defender(&p);
    println!("DEFENDER harmless file: {r:?} in {:.1} s", t.elapsed().as_secs_f64());
    let _ = std::fs::remove_file(&p);
}

// ---------------------------------------------------------------------------
// Finding published checksums
// ---------------------------------------------------------------------------

type Routes = std::collections::HashMap<String, (u16, &'static str, String, Vec<u8>)>;

/// A server that answers by path: `routes` maps a path to (status, content type, extra
/// header lines, body); anything else is a 404, or with `soft_404`, an HTML page holding a
/// hash-like string. Counts requests for paths other than the download itself.
async fn serve_paths(routes: Arc<Routes>, soft_404: bool, side_hits: Arc<std::sync::atomic::AtomicUsize>) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let Ok((mut s, _)) = listener.accept().await else { return };
            let (routes, side_hits) = (routes.clone(), side_hits.clone());
            tokio::spawn(async move {
                let mut req = Vec::new();
                let mut buf = [0u8; 4096];
                loop {
                    let Ok(n) = s.read(&mut buf).await else { return };
                    if n == 0 {
                        return;
                    }
                    req.extend_from_slice(&buf[..n]);
                    if req.windows(4).any(|w| w == b"\r\n\r\n") {
                        break;
                    }
                }
                let text = String::from_utf8_lossy(&req).to_string();
                let path = text.split_whitespace().nth(1).unwrap_or("/").to_string();
                if !path.ends_with(".zip") {
                    side_hits.fetch_add(1, Relaxed);
                }
                let (status, ctype, extra, body) = match routes.get(&path) {
                    Some((st, ct, ex, b)) => (*st, *ct, ex.clone(), b.clone()),
                    None if soft_404 => (200, "text/html", String::new(), format!("<html>not here {}</html>", "c".repeat(64)).into_bytes()),
                    None => (404, "text/plain", String::new(), Vec::new()),
                };
                let head = format!(
                    "HTTP/1.1 {status} X\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\n{extra}Connection: close\r\n\r\n",
                    body.len()
                );
                if s.write_all(head.as_bytes()).await.is_ok() {
                    let _ = s.write_all(&body).await;
                }
            });
        }
    });
    port
}

fn sha256_hex(data: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect()
}

struct CkServer {
    port: u16,
    side_hits: Arc<std::sync::atomic::AtomicUsize>,
}

fn ck_server(e: &Env, data: &Arc<Vec<u8>>, extra: &[(&str, &'static str, &str)], data_headers: &str, soft_404: bool) -> CkServer {
    let mut routes = Routes::new();
    routes.insert("/files/app-1.0.zip".to_string(), (200u16, "application/zip", data_headers.to_string(), data.to_vec()));
    for (path, ctype, body) in extra {
        routes.insert(path.to_string(), (200u16, *ctype, String::new(), body.as_bytes().to_vec()));
    }
    let side_hits = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let port = e.rt.block_on(serve_paths(Arc::new(routes), soft_404, side_hits.clone()));
    CkServer { port, side_hits }
}

fn add_ck(e: &Env, port: u16, find: bool) -> u64 {
    e.engine.add(AddOptions {
        checksum: None,
        checksum_source: None,
        find_checksum: find,
        overwrite: false,
        url: format!("http://127.0.0.1:{port}/files/app-1.0.zip"),
        file_name: None,
        save_dir: e.dir.clone(),
        connections: 4,
        queue_id: None,
        start: true,
        size_hint: None,
        resumable_hint: false,
        headers: Vec::new(),
    })
}

/// Waits for the download to finish and its checksum check (if any) to settle.
fn wait_checked(e: &Env, id: u64) -> DownloadRecord {
    wait(e, id, 30, |i| i.rec.lock().status == Status::Completed);
    // Nothing found leaves no trace, so that case just waits a moment for the local lookup.
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        let rec = e.engine.items().into_iter().find(|i| i.id == id).unwrap().rec.lock().clone();
        let settled = if rec.checksum.is_some() { rec.checksum_ok.is_some() } else { !rec.checksum_lookup };
        if settled || Instant::now() > deadline {
            return rec;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn checksum_found_in_a_checksum_list() {
    let e = env("ck-list");
    let data = Arc::new(pattern(300_000));
    let sums = format!("{}  other-1.0.zip\n{} *app-1.0.zip\n", "a".repeat(64), sha256_hex(&data));
    let srv = ck_server(&e, &data, &[("/files/SHA256SUMS", "text/plain", &sums)], "", false);
    let id = add_ck(&e, srv.port, true);
    let rec = wait_checked(&e, id);
    assert_eq!(rec.checksum.as_deref(), Some(sha256_hex(&data).as_str()));
    assert_eq!(rec.checksum_source, Some(ChecksumSource::File("SHA256SUMS".into())));
    assert_eq!(rec.checksum_ok, Some(true));
    // Starting over clears the result, so the new file is checked again.
    e.engine.restart(id);
    std::thread::sleep(Duration::from_millis(50));
    let rec = wait_checked(&e, id);
    assert_eq!(rec.checksum_ok, Some(true));
}

#[test]
fn checksum_mismatch_from_a_file_specific_checksum_file() {
    let e = env("ck-bad");
    let data = Arc::new(pattern(200_000));
    let wrong = format!("{}\n", "b".repeat(64));
    let srv = ck_server(&e, &data, &[("/files/app-1.0.zip.sha256", "text/plain", &wrong)], "", false);
    let id = add_ck(&e, srv.port, true);
    let rec = wait_checked(&e, id);
    assert_eq!(rec.checksum_source, Some(ChecksumSource::File("app-1.0.zip.sha256".into())));
    assert_eq!(rec.checksum_ok, Some(false));
}

#[test]
fn checksum_from_server_headers() {
    let e = env("ck-header");
    let data = Arc::new(pattern(150_000));
    let b64 = {
        use sha2::Digest;
        let raw = sha2::Sha256::digest(data.as_slice());
        const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::new();
        for c in raw.chunks(3) {
            let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
            for i in 0..4 {
                if i <= c.len() {
                    out.push(A[(n >> (18 - 6 * i) & 63) as usize] as char);
                } else {
                    out.push('=');
                }
            }
        }
        out
    };
    let srv = ck_server(&e, &data, &[], &format!("Repr-Digest: sha-256=:{b64}:\r\n"), false);
    let id = add_ck(&e, srv.port, true);
    let rec = wait_checked(&e, id);
    assert_eq!(rec.checksum_source, Some(ChecksumSource::Server));
    assert_eq!(rec.checksum_ok, Some(true));
}

#[test]
fn checksum_not_taken_when_it_cannot_be_tied_to_the_file() {
    let e = env("ck-none");
    let data = Arc::new(pattern(100_000));
    // A list naming only other files, a bare hash in a shared list file, and HTML pages with
    // hash-like text for every other path.
    let other = format!("{}  other-1.0.zip\n", "a".repeat(64));
    let bare = format!("{}\n", "d".repeat(64));
    let srv = ck_server(
        &e,
        &data,
        &[("/files/SHA256SUMS", "text/plain", &other), ("/files/checksums.txt", "text/plain", &bare)],
        "",
        true,
    );
    let id = add_ck(&e, srv.port, true);
    let rec = wait_checked(&e, id);
    assert_eq!(rec.checksum, None);
    assert_eq!(rec.checksum_ok, None);
}

#[test]
fn checksum_lookup_off_makes_no_extra_requests() {
    let e = env("ck-off");
    let data = Arc::new(pattern(100_000));
    let sums = format!("{}  app-1.0.zip\n", sha256_hex(&data));
    // Asked not to look (the dialog's lookup already ran, or the user cleared it)...
    let srv = ck_server(&e, &data, &[("/files/SHA256SUMS", "text/plain", &sums)], "", false);
    let id = add_ck(&e, srv.port, false);
    let rec = wait_checked(&e, id);
    assert_eq!(rec.checksum, None);
    // ...or the setting is off.
    let mut s = e.engine.settings();
    s.find_checksums = false;
    e.engine.update_settings(s);
    let id = add_ck(&e, srv.port, true);
    let rec = wait_checked(&e, id);
    assert_eq!(rec.checksum, None);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(srv.side_hits.load(Relaxed), 0, "no checksum files were asked for");
}

#[test]
fn new_download_dialog_lookup_reports_the_checksum() {
    let e = env("ck-probe");
    let data = Arc::new(pattern(100_000));
    let sums = format!("SHA256 (app-1.0.zip) = {}\n", sha256_hex(&data));
    let srv = ck_server(&e, &data, &[("/files/CHECKSUMS", "text/plain", &sums)], "", false);
    let url = format!("http://127.0.0.1:{}/files/app-1.0.zip", srv.port);
    let slot = Arc::new(Mutex::new(ProbeState::Idle));
    let lookup = Arc::new(Mutex::new(ChecksumLookup::Idle));
    e.engine.probe(url.clone(), Vec::new(), slot.clone(), lookup.clone());
    let deadline = Instant::now() + Duration::from_secs(15);
    while !matches!(&*lookup.lock(), ChecksumLookup::Done(..)) {
        assert!(Instant::now() < deadline, "lookup timed out");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(*lookup.lock(), ChecksumLookup::Done(url, Some((sha256_hex(&data), ChecksumSource::File("CHECKSUMS".into())))));
}

/// Live check against real sites (GitHub's asset digest, Node.js's SHASUMS256.txt, Ubuntu's
/// SHA256SUMS): `cargo test --release live_checksum_lookup -- --ignored --nocapture`.
#[test]
#[ignore]
fn live_checksum_lookup() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let client = reqwest::Client::builder().user_agent(concat!("ByteRush/", env!("CARGO_PKG_VERSION"))).build().unwrap();
    for url in [
        "https://github.com/smirsyad/byterush/releases/download/v0.2.2/ByteRush-0.2.2-windows-x64.zip",
        "https://nodejs.org/dist/v22.11.0/node-v22.11.0-x64.msi",
        "https://releases.ubuntu.com/24.04/ubuntu-24.04.3-desktop-amd64.iso",
        "https://example.com/nothing-here.zip",
    ] {
        let t = Instant::now();
        let found = rt.block_on(crate::checksum::lookup(&client, url, &[], GITHUB_API));
        println!("{url}\n  -> {found:?} ({} ms)", t.elapsed().as_millis());
    }
}

#[test]
fn progress_file_is_applied_on_load_and_cleared_by_a_full_save() {
    let e = env("progress");
    let id = e.engine.add(AddOptions {
        checksum: None,
        checksum_source: None,
        find_checksum: false,
        overwrite: false,
        url: "http://127.0.0.1:9/files/big.bin".into(),
        file_name: None,
        save_dir: e.dir.clone(),
        connections: 2,
        queue_id: None,
        start: false,
        size_hint: Some(200),
        resumable_hint: true,
        headers: Vec::new(),
    });
    e.engine.0.save();
    let state = e.dir.join("state.json");
    let progress = e.dir.join(PROGRESS_FILE);
    std::fs::write(&progress, format!(r#"{{"{id}":[{{"start":0,"end":100,"downloaded":60}},{{"start":100,"end":200,"downloaded":10}}]}}"#)).unwrap();
    let again = Engine::with_data_file(e.rt.handle().clone(), state.clone());
    let rec = again.items().into_iter().find(|i| i.id == id).unwrap().rec.lock().clone();
    assert_eq!(rec.downloaded(), 70);
    // Looked up through the id index.
    assert!(again.0.find(id).is_some());
    again.0.save();
    assert!(!progress.exists(), "a full save makes the progress file redundant");
}

#[test]
fn portable_marker_moves_the_data_folder() {
    let exe_dir = std::env::current_exe().unwrap().parent().unwrap().to_path_buf();
    let marker = exe_dir.join("portable.txt");
    std::fs::write(&marker, "").unwrap();
    let found = portable_dir();
    std::fs::remove_file(&marker).unwrap();
    assert_eq!(found, Some(exe_dir.join("data")));
    assert_eq!(portable_dir(), None);
}

// ---------------------------------------------------------------------------
// 0.2.4: automatic retries, queue speed limit, log kept across restarts
// ---------------------------------------------------------------------------

fn add_to(e: &Env, url: String, queue_id: Option<u64>) -> u64 {
    e.engine.add(AddOptions {
        checksum: None,
        checksum_source: None,
        find_checksum: false,
        overwrite: false,
        url,
        file_name: None,
        save_dir: e.dir.clone(),
        connections: 2,
        queue_id,
        start: false,
        size_hint: None,
        resumable_hint: false,
        headers: Vec::new(),
    })
}

fn wait_failed(e: &Env, id: u64) -> Arc<Item> {
    let item = e.engine.0.find(id).unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    while !(matches!(item.rec.lock().status, Status::Failed(_)) && !item.is_running()) {
        assert!(Instant::now() < deadline, "did not fail; status {:?}", item.rec.lock().status);
        std::thread::sleep(Duration::from_millis(20));
    }
    item
}

#[test]
fn server_errors_are_retried_later_and_client_errors_are_not() {
    assert!(is_server_error(&anyhow::anyhow!("server responded 503 Service Unavailable")));
    assert!(is_server_error(&anyhow::anyhow!("server keeps refusing connections (rate limited)")));
    assert!(!is_server_error(&anyhow::anyhow!("server responded 404 Not Found")));
    assert!(!is_server_error(&anyhow::anyhow!("server responded 403 Forbidden")));

    let e = env("retrylater");
    let mut st = e.engine.settings();
    st.max_retries = 0;
    st.retry_max = 2;
    e.engine.update_settings(st);
    let mut routes = Routes::new();
    routes.insert("/down.zip".into(), (500, "text/plain", String::new(), Vec::new()));
    routes.insert("/gone.zip".into(), (404, "text/plain", String::new(), Vec::new()));
    let port = e.rt.block_on(serve_paths(Arc::new(routes), false, Arc::new(Default::default())));

    // 404: stays failed, nothing scheduled.
    let gone = add_to(&e, format!("http://127.0.0.1:{port}/gone.zip"), None);
    e.engine.start(gone);
    assert!(wait_failed(&e, gone).retry_at().is_none());

    // 500: scheduled in 2 min, then 5 min, then given up (retry_max = 2).
    let down = add_to(&e, format!("http://127.0.0.1:{port}/down.zip"), None);
    e.engine.start(down);
    let item = wait_failed(&e, down);
    let at = item.retry_at().expect("a server error should schedule a retry");
    assert!((at - util::now_unix() - 120).abs() <= 2, "first retry after 2 minutes");
    assert!(e.engine.drain_events().iter().any(|ev| matches!(ev, Event::Failed { retry_minutes: Some(2), .. })));
    // Due now: the retry tick starts it, it fails again, the next one is 5 minutes out.
    item.retry_at.store(1, Relaxed);
    e.engine.0.tick_retry();
    std::thread::sleep(Duration::from_millis(200));
    let item = wait_failed(&e, down);
    let at = item.retry_at().expect("second retry");
    assert!((at - util::now_unix() - 300).abs() <= 2, "second retry after 5 minutes");
    item.retry_at.store(1, Relaxed);
    e.engine.0.tick_retry();
    std::thread::sleep(Duration::from_millis(200));
    let item = wait_failed(&e, down);
    assert!(item.retry_at().is_none(), "no more than retry_max attempts");
    let retries = item.log_entries().iter().filter(|(_, l)| matches!(l, LogEntry::RetryLater { .. })).count();
    assert_eq!(retries, 2);

    // Starting it by hand gives it its retries back; pausing cancels a scheduled one.
    e.engine.start(down);
    let item = wait_failed(&e, down);
    assert!(item.retry_at().is_some());
    e.engine.pause(down);
    assert!(item.retry_at().is_none());
}

#[test]
fn retry_continues_the_download_once_the_server_is_back() {
    let e = env("retryback");
    let mut st = e.engine.settings();
    st.max_retries = 0;
    st.auto_resume = false; // a lost connection is then retried on the timer too
    e.engine.update_settings(st);
    let port = { std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port() };
    let id = add_to(&e, format!("http://127.0.0.1:{port}/files/data.bin"), None);
    e.engine.start(id);
    let item = wait_failed(&e, id);
    assert!(item.retry_at().is_some());
    let data = Arc::new(pattern(1024 * 1024));
    e.rt.block_on(serve_full(data.clone(), true, 0, None, usize::MAX, usize::MAX, port));
    item.retry_at.store(1, Relaxed);
    e.engine.0.tick_retry();
    let rec = wait(&e, id, 30, |i| i.rec.lock().status == Status::Completed);
    assert_eq!(std::fs::read(rec.path()).unwrap(), *data);
    assert!(item.retry_at().is_none() && item.retries.load(Relaxed) == 0);
}

#[test]
fn queue_speed_limit_is_shared_by_its_downloads() {
    let e = env("queuelimit");
    let data = Arc::new(pattern(1024 * 1024));
    let port = e.rt.block_on(serve(data.clone(), true, 0));
    let qid = e.engine.add_queue("Slow");
    let mut q = e.engine.queues().into_iter().find(|q| q.id == qid).unwrap();
    q.speed_limit_kbps = 512;
    e.engine.update_queue(&q);
    let a = add_to(&e, format!("http://127.0.0.1:{port}/files/a.bin"), Some(qid));
    let b = add_to(&e, format!("http://127.0.0.1:{port}/files/b.bin"), Some(qid));
    let t0 = Instant::now();
    e.engine.start(a);
    e.engine.start(b);
    wait(&e, a, 30, |i| i.rec.lock().status == Status::Completed);
    wait(&e, b, 30, |i| i.rec.lock().status == Status::Completed);
    let secs = t0.elapsed().as_secs_f64();
    // 2 MB through one 512 KB/s limit: about 4 s (each alone would have taken about 2 s).
    assert!(secs > 2.8, "the queue's limit should be shared, took {secs:.1} s");
    // Remembered, and dropping the limit applies to the queue's limiter.
    let again = Engine::with_data_file(e.rt.handle().clone(), { e.engine.0.save(); e.dir.join("state.json") });
    assert_eq!(again.queues().iter().find(|q| q.id == qid).unwrap().speed_limit_kbps, 512);
    q.speed_limit_kbps = 0;
    e.engine.update_queue(&q);
    assert_eq!(e.engine.0.queue_limits.read()[&qid].rate.load(Relaxed), 0);
}

#[test]
fn log_of_unfinished_downloads_survives_a_restart() {
    let e = env("logkeep");
    let mut st = e.engine.settings();
    st.max_retries = 0;
    st.retry_failed = false;
    e.engine.update_settings(st);
    let data = Arc::new(pattern(64 * 1024));
    let port = e.rt.block_on(serve(data.clone(), true, 0));
    let done = add_to(&e, format!("http://127.0.0.1:{port}/files/done.bin"), None);
    e.engine.start(done);
    wait(&e, done, 30, |i| i.rec.lock().status == Status::Completed);
    let dead = { std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port() };
    let failed = add_to(&e, format!("http://127.0.0.1:{dead}/files/x.bin"), None);
    e.engine.start(failed);
    wait_failed(&e, failed);
    // Lots of lines: only the last LOG_KEEP are saved.
    let item = e.engine.0.find(failed).unwrap();
    for part in 0..80 {
        item.log(LogEntry::Retry { part, error: "x".into() });
    }
    e.engine.0.save();
    let again = Engine::with_data_file(e.rt.handle().clone(), e.dir.join("state.json"));
    let log = again.0.find(failed).unwrap().log_entries();
    assert_eq!(log.len(), LOG_KEEP + 1);
    assert_eq!(log.last().unwrap().1, LogEntry::Reopened);
    assert_eq!(log[LOG_KEEP - 1].1, LogEntry::Retry { part: 79, error: "x".into() });
    assert!(again.0.find(done).unwrap().log_entries().is_empty(), "finished downloads don't keep a log");

    // A retry planned before closing is still planned after opening.
    item.log(LogEntry::RetryLater { attempt: 2, max: 3, minutes: 5 });
    e.engine.0.save();
    let again = Engine::with_data_file(e.rt.handle().clone(), e.dir.join("state.json"));
    let it = again.0.find(failed).unwrap();
    let due = it.retry_at().expect("retry kept across the restart");
    assert!((due - util::now_unix() - 300).abs() <= 3);
    assert_eq!(it.retries.load(Relaxed), 2);
    // And after another restart (the log now ends with "reopened").
    again.0.save();
    let third = Engine::with_data_file(e.rt.handle().clone(), e.dir.join("state.json"));
    assert!(third.0.find(failed).unwrap().retry_at().is_some(), "retry kept across a second restart");
}

#[test]
fn zip_is_unpacked_into_its_own_folder_and_never_outside_it() {
    use std::io::Write;
    let e = env("unzip");
    let zip_path = e.dir.join("photos.zip");
    {
        let mut w = ::zip::ZipWriter::new(std::fs::File::create(&zip_path).unwrap());
        let opts = ::zip::write::SimpleFileOptions::default().compression_method(::zip::CompressionMethod::Stored);
        w.start_file("a.txt", opts).unwrap();
        w.write_all(b"hello").unwrap();
        w.start_file("sub/b.txt", opts).unwrap();
        w.write_all(b"world").unwrap();
        // A hostile entry: must not land next to the zip.
        w.start_file("../escaped.txt", opts).unwrap();
        w.write_all(b"nope").unwrap();
        w.finish().unwrap();
    }
    let (folder, files) = extract_archive(&zip_path).unwrap();
    assert_eq!(folder, e.dir.join("photos"));
    assert_eq!(files, 2);
    assert_eq!(std::fs::read(folder.join("a.txt")).unwrap(), b"hello");
    assert_eq!(std::fs::read(folder.join("sub").join("b.txt")).unwrap(), b"world");
    assert!(!e.dir.join("escaped.txt").exists());
    // Unpacking again doesn't mix into the first folder.
    let (again, _) = extract_archive(&zip_path).unwrap();
    assert_eq!(again, e.dir.join("photos (2)"));
    // Not a zip: an error, and no folder left behind.
    let bad = e.dir.join("bad.zip");
    std::fs::write(&bad, b"not a zip").unwrap();
    assert!(extract_archive(&bad).is_err());
    assert!(!e.dir.join("bad").exists());
}

#[test]
fn windows_has_an_icon_for_a_file_type() {
    let (w, h, px) = crate::win32::file_icon(std::path::Path::new("file.txt"), true).expect("an icon for .txt");
    assert!(w >= 16 && h >= 16 && px.len() == w * h * 4);
    assert!(px.chunks_exact(4).any(|p| p[3] > 0), "some of it is visible");
}

/// Writes a jump list for a throwaway app ID, checks Windows accepted it, and removes it again.
#[test]
fn jump_list_is_accepted_by_windows() {
    crate::win32::init_ole();
    let id = "ByteRush.JumpListTest";
    let tasks = [("New download".to_string(), "--new"), ("Open downloads folder".to_string(), "--open-folder")];
    assert_eq!(crate::win32::jump_list_for(id, &tasks), Ok(()));
    assert_eq!(crate::win32::jump_list_for(id, &[]), Ok(()));
}

#[test]
fn tar_tgz_and_7z_are_unpacked_and_kept_inside_their_folder() {
    use std::io::Write;
    let e = env("unpack_more");
    // A tar with a file, a file in a folder, and a hostile "../" entry.
    fn mk_tar(w: Box<dyn std::io::Write>) {
        let mut b = tar::Builder::new(w);
        for (name, data) in [("readme.txt", &b"hello"[..]), ("docs/guide.txt", &b"guide"[..]), ("../escaped.txt", &b"nope"[..])] {
            let mut h = tar::Header::new_gnu();
            h.set_size(data.len() as u64);
            h.set_mode(0o644);
            h.set_entry_type(tar::EntryType::Regular);
            // Written raw, so the builder doesn't refuse "../".
            h.as_old_mut().name[..name.len()].copy_from_slice(name.as_bytes());
            h.set_cksum();
            b.append(&h, data).unwrap();
        }
        b.into_inner().unwrap().flush().unwrap();
    }
    mk_tar(Box::new(std::fs::File::create(e.dir.join("pack.tar")).unwrap()));
    {
        let gz = flate2::write::GzEncoder::new(std::fs::File::create(e.dir.join("pack2.tar.gz")).unwrap(), flate2::Compression::fast());
        let mut b = tar::Builder::new(gz);
        let mut h = tar::Header::new_gnu();
        h.set_size(5);
        h.set_mode(0o644);
        b.append_data(&mut h, "docs/guide.txt", &b"guide"[..]).unwrap();
        b.into_inner().unwrap().finish().unwrap();
    }
    let (f1, n1) = extract_archive(&e.dir.join("pack.tar")).unwrap();
    assert_eq!((f1.clone(), n1), (e.dir.join("pack"), 2));
    assert_eq!(std::fs::read(f1.join("readme.txt")).unwrap(), b"hello");
    assert!(!e.dir.join("escaped.txt").exists(), "nothing outside the folder");
    let (f2, n2) = extract_archive(&e.dir.join("pack2.tar.gz")).unwrap();
    assert_eq!((f2.clone(), n2), (e.dir.join("pack2"), 1));
    assert_eq!(std::fs::read(f2.join("docs").join("guide.txt")).unwrap(), b"guide");
    // 7z, made with the crate's own encoder (test build only).
    let src = e.dir.join("src7");
    std::fs::create_dir_all(src.join("sub")).unwrap();
    std::fs::write(src.join("a.txt"), b"seven").unwrap();
    std::fs::write(src.join("sub").join("b.txt"), b"zip").unwrap();
    sevenz_rust2::compress_to_path(&src, e.dir.join("bundle.7z")).unwrap();
    let (f3, n3) = extract_archive(&e.dir.join("bundle.7z")).unwrap();
    assert_eq!(n3, 2);
    let all = walk(&f3);
    assert!(all.iter().any(|(n, d)| n == "a.txt" && d == b"seven") && all.iter().any(|(n, d)| n == "b.txt" && d == b"zip"), "{all:?}");
    assert_eq!(ArchiveKind::of("Data.TGZ").map(|k| k.1), Some("Data".to_string()));
    assert_eq!(ArchiveKind::of("movie.mp4"), None);
}

fn walk(dir: &std::path::Path) -> Vec<(String, Vec<u8>)> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            out.extend(walk(&p));
        } else {
            out.push((p.file_name().unwrap().to_string_lossy().to_string(), std::fs::read(&p).unwrap()));
        }
    }
    out
}

// ---------------------------------------------------------------------------
// FTP
// ---------------------------------------------------------------------------

/// A small FTP server: anonymous login, SIZE, REST (unless `no_rest`), EPSV/PASV, RETR of
/// `/files/data.bin`. Each data transfer streams from the REST offset.
async fn serve_ftp(data: Arc<Vec<u8>>, no_rest: bool) -> u16 {
    use tokio::io::{AsyncBufReadExt, BufReader};
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let Ok((s, _)) = l.accept().await else { return };
            let data = data.clone();
            tokio::spawn(async move {
                let (r, mut w) = s.into_split();
                let mut r = BufReader::new(r);
                let _ = w.write_all(b"220 test server\r\n").await;
                let mut offset = 0u64;
                let mut pasv: Option<TcpListener> = None;
                let mut line = String::new();
                loop {
                    line.clear();
                    if r.read_line(&mut line).await.unwrap_or(0) == 0 {
                        return;
                    }
                    let cmd = line.trim_end().to_string();
                    let (verb, arg) = cmd.split_once(' ').unwrap_or((cmd.as_str(), ""));
                    let reply = match verb.to_uppercase().as_str() {
                        "USER" => "331 password please".to_string(),
                        "PASS" => "230-welcome\r\n230 logged in".to_string(),
                        "TYPE" => "200 binary".to_string(),
                        "SIZE" if arg == "/files/data.bin" => format!("213 {}", data.len()),
                        "SIZE" => "550 no such file".to_string(),
                        "REST" if no_rest => "502 not implemented".to_string(),
                        "REST" => {
                            offset = arg.parse().unwrap_or(0);
                            format!("350 restarting at {offset}")
                        }
                        "EPSV" => {
                            let pl = TcpListener::bind("127.0.0.1:0").await.unwrap();
                            let p = pl.local_addr().unwrap().port();
                            pasv = Some(pl);
                            format!("229 Entering Extended Passive Mode (|||{p}|)")
                        }
                        "RETR" => {
                            let Some(pl) = pasv.take() else { return };
                            let _ = w.write_all(b"150 sending\r\n").await;
                            let Ok((mut d, _)) = pl.accept().await else { return };
                            let start = offset as usize;
                            offset = 0;
                            for c in data[start.min(data.len())..].chunks(16 * 1024) {
                                if d.write_all(c).await.is_err() {
                                    break;
                                }
                            }
                            drop(d);
                            "226 done".to_string()
                        }
                        "QUIT" => {
                            let _ = w.write_all(b"221 bye\r\n").await;
                            return;
                        }
                        _ => "502 not implemented".to_string(),
                    };
                    if w.write_all(format!("{reply}\r\n").as_bytes()).await.is_err() {
                        return;
                    }
                }
            });
        }
    });
    port
}

#[test]
fn ftp_download_with_several_connections_is_byte_exact() {
    let e = env("ftp");
    let data = Arc::new(pattern(5 * 1024 * 1024 + 123));
    let port = e.rt.block_on(serve_ftp(data.clone(), false));
    let url = format!("ftp://127.0.0.1:{port}/files/data.bin");
    let info = e.rt.block_on(probe(e.engine.0.part_client(), &url, &Vec::new())).unwrap();
    assert_eq!((info.size, info.resumable, info.file_name.as_deref()), (Some(data.len() as u64), true, Some("data.bin")));
    let id = add_to(&e, url, None);
    e.engine.start(id);
    let rec = wait(&e, id, 30, |i| i.rec.lock().status == Status::Completed);
    assert!(rec.total_size == Some(data.len() as u64));
    assert_eq!(std::fs::read(rec.path()).unwrap(), *data);
}

#[test]
fn ftp_without_resume_uses_one_stream() {
    let e = env("ftp_norest");
    let mut st = e.engine.settings();
    st.max_retries = 0;
    st.retry_failed = false;
    e.engine.update_settings(st);
    let data = Arc::new(pattern(3 * 1024 * 1024));
    let port = e.rt.block_on(serve_ftp(data.clone(), true));
    let id = add_to(&e, format!("ftp://127.0.0.1:{port}/files/data.bin"), None);
    e.engine.start(id);
    let rec = wait(&e, id, 30, |i| i.rec.lock().status == Status::Completed);
    assert!(!rec.resumable);
    assert_eq!(std::fs::read(rec.path()).unwrap(), *data);
    // A missing file is a plain failure, not a retry.
    let missing = add_to(&e, format!("ftp://127.0.0.1:{port}/files/none.bin"), None);
    e.engine.start(missing);
    let item = wait_failed(&e, missing);
    assert!(matches!(&item.rec.lock().status, Status::Failed(m) if m.contains("550")), "{:?}", item.rec.lock().status);
}

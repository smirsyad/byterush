#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod autostart;
mod checksum;
mod dropzone;
mod engine;
mod ftp;
mod i18n;
mod integration;
mod model;
mod notify;
mod perf;
mod ui;
mod util;
mod win32;

fn main() -> eframe::Result<()> {
    let at_sign_in = autostart::launched_at_sign_in();
    // A relaunch after a renderer failed to start (see below) runs while the failed copy exits.
    let stage: u8 = std::env::var("BYTERUSH_RENDER_STAGE").ok().and_then(|s| s.parse().ok()).unwrap_or(0);
    // Links from the command line (`--add <url>`, bare links, or files holding links, as Explorer's
    // Send to passes them): a running ByteRush gets them through its local endpoint.
    let links = if stage == 0 { cli_links() } else { Vec::new() };
    if !links.is_empty() && forward_links(&links) {
        return Ok(());
    }
    // A jump-list task (right-click ByteRush on the taskbar): --new, --paste, --open-folder.
    let command = if stage == 0 { cli_command() } else { None };
    if !engine::isolated() && !win32::claim_single_instance() && stage == 0 {
        match command {
            Some(c) => {
                win32::send_command(c);
            }
            // A sign-in launch finding ByteRush already open must not pop its window up.
            None if !at_sign_in => win32::signal_running_instance(),
            None => {}
        }
        return Ok(());
    }
    let rt =tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .thread_name("byterush-worker")
        .enable_all()
        .build()
        .expect("failed to start async runtime");

    let engine = engine::Engine::new(rt.handle().clone());
    notify::init();
    // The registry is the source of truth for "start with Windows": it can be switched off
    // in Task Manager, and the portable build can be moved.
    {
        let mut s = engine.settings();
        let on = if engine::isolated() { s.start_with_windows } else { autostart::refresh() };
        if on != s.start_with_windows {
            s.start_with_windows = on;
            engine.update_settings(s);
        }
    }
    let start_in_tray = at_sign_in && engine.settings().start_minimized;
    engine.start_background();

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("ByteRush")
        .with_app_id("byterush")
        .with_inner_size([1220.0, 760.0])
        .with_min_inner_size([900.0, 560.0])
        .with_decorations(!engine.settings().compact_titlebar)
        // ByteRush registers its own drop target (dropzone.rs): winit's only accepts files,
        // not links dragged from a browser.
        .with_drag_and_drop(false);
    if let Some(icon) = window_icon() {
        viewport = viewport.with_icon(icon);
    }
    // Reopen where it was: same size, position and maximized state, if still on a monitor.
    if let Some(p) = engine.settings().window.filter(|p| p.w >= 600.0 && p.h >= 400.0 && win32::on_screen(p.x, p.y, p.w, p.h)) {
        viewport = viewport.with_inner_size([p.w, p.h]).with_position([p.x, p.y]).with_maximized(p.maximized);
    }
    crate::perf::note("startup: main");
    let picked = std::time::Instant::now();
    let (renderer, backends) = pick_renderer(stage);
    crate::perf::note(&format!("startup: renderer {renderer:?} ({backends:?}) chosen in {:.0} ms", picked.elapsed().as_secs_f64() * 1000.0));
    let mut options = eframe::NativeOptions { viewport, renderer, ..Default::default() };
    // eframe's wgpu setup also enables OpenGL, and just probing it can crash a graphics driver
    // before any window opens (an AMD OpenGL driver did, Nov 2026). wgpu here only ever runs on
    // Vulkan or Direct3D 12; OpenGL is the glow renderer's job.
    if let eframe::egui_wgpu::WgpuSetup::CreateNew(setup) = &mut options.wgpu_options.wgpu_setup {
        setup.instance_descriptor.backends = eframe::wgpu::Backends::from_env().unwrap_or(backends);
        // The integrated GPU: plenty for a 2D interface, and on laptops with two GPUs it keeps
        // the dedicated one asleep (battery) and loads one driver stack, not two (measured:
        // ~140 MB less memory, 31 fewer threads). WGPU_POWER_PREF=high overrides.
        setup.power_preference = eframe::wgpu::PowerPreference::from_env().unwrap_or(eframe::wgpu::PowerPreference::LowPower);
        // BYTERUSH_SOFTWARE=1: Windows' software renderer, for broken GPU drivers (and testing).
        if std::env::var_os("BYTERUSH_SOFTWARE").is_some() {
            setup.native_adapter_selector = Some(std::sync::Arc::new(|adapters: &[eframe::wgpu::Adapter], _| {
                adapters
                    .iter()
                    .find(|a| a.get_info().device_type == eframe::wgpu::DeviceType::Cpu)
                    .cloned()
                    .ok_or_else(|| "no software renderer".to_string())
            }));
        }
    }

    // BYTERUSH_TEST_FAIL_STAGE=<n>: pretend stage n's renderer failed (tests the relaunch).
    let fail_test = std::env::var("BYTERUSH_TEST_FAIL_STAGE").ok().and_then(|s| s.parse::<u8>().ok()) == Some(stage);
    let result = if fail_test {
        Err(eframe::Error::AppCreation("test: renderer failure".into()))
    } else {
        eframe::run_native("ByteRush", options, Box::new(move |cc| Ok(Box::new(ui::App::new(cc, engine, start_in_tray, links)))))
    };
    rt.shutdown_timeout(std::time::Duration::from_secs(1));
    // The renderer couldn't start (no usable GPU driver, a broken one, a VM): try the next one
    // in a fresh process, since a window system can't be set up twice in one. Vulkan, then
    // Direct3D 12 (which includes the software renderer), then OpenGL.
    if let Err(e) = &result {
        if stage < 2 {
            crate::perf::note(&format!("renderer failed at stage {stage}: {e}; relaunching"));
            if let Ok(exe) = std::env::current_exe() {
                let spawned = std::process::Command::new(exe)
                    .args(std::env::args_os().skip(1))
                    .env("BYTERUSH_RENDER_STAGE", (stage + 1).to_string())
                    .spawn();
                if spawned.is_ok() {
                    return Ok(());
                }
            }
        }
    }
    result
}

/// Which renderer, and which wgpu backends, for a start-up `stage` (0 first try; 1 and 2 are
/// relaunches after a failure). wgpu waits for the display without spinning the CPU, while
/// OpenGL drivers on Windows often busy-wait (measured at 120 fps: ~22% of a core versus ~100%),
/// so OpenGL is the last resort.
///
/// Stage 0: Vulkan when a real GPU has Vulkan drivers (what ByteRush is tuned on), otherwise
/// Direct3D 12: GPUs without Vulkan drivers, and Windows' software renderer (WARP) on VMs,
/// remote sessions and PCs without a GPU driver. Stage 1: Direct3D 12. Stage 2: OpenGL.
/// `BYTERUSH_RENDERER=glow|vulkan|dx12` overrides the first try.
fn pick_renderer(stage: u8) -> (eframe::Renderer, eframe::wgpu::Backends) {
    use eframe::wgpu::{self, Backends, DeviceType};
    let (wgpu_r, glow_r) = (eframe::Renderer::Wgpu, eframe::Renderer::Glow);
    match (stage, std::env::var("BYTERUSH_RENDERER").as_deref()) {
        (1, _) => return (wgpu_r, Backends::DX12),
        (2.., _) => return (glow_r, Backends::VULKAN),
        (_, Ok("glow")) => return (glow_r, Backends::VULKAN),
        (_, Ok("vulkan")) => return (wgpu_r, Backends::VULKAN),
        (_, Ok("dx12" | "wgpu")) => return (wgpu_r, Backends::DX12),
        _ => {}
    }
    if std::env::var_os("BYTERUSH_SOFTWARE").is_some() {
        return (wgpu_r, Backends::DX12);
    }
    let adapters = |b: Backends| wgpu::Instance::new(&wgpu::InstanceDescriptor { backends: b, ..Default::default() }).enumerate_adapters(b);
    if adapters(Backends::VULKAN).iter().any(|a| a.get_info().device_type != DeviceType::Cpu) {
        return (wgpu_r, Backends::VULKAN);
    }
    if !adapters(Backends::DX12).is_empty() {
        return (wgpu_r, Backends::DX12);
    }
    (glow_r, Backends::VULKAN)
}

/// A jump-list task on the command line.
fn cli_command() -> Option<u32> {
    std::env::args().skip(1).find_map(|a| match a.as_str() {
        "--new" => Some(win32::command::NEW),
        "--paste" => Some(win32::command::PASTE),
        "--open-folder" => Some(win32::command::OPEN_FOLDER),
        _ => None,
    })
}

/// Links given on the command line: `--add <url>`, bare http(s) links, and files that hold
/// links (`.url` shortcuts, `.txt` lists), which is what Explorer's Send to passes.
fn cli_links() -> Vec<String> {
    let mut links = Vec::new();
    let mut args = std::env::args_os().skip(1).peekable();
    while let Some(a) = args.next() {
        let s = a.to_string_lossy().to_string();
        match s.as_str() {
            "--add" => {
                if let Some(u) = args.next() {
                    links.extend(dropzone::links_in(&u.to_string_lossy()));
                }
            }
            "--autostart" | "--new" | "--paste" | "--open-folder" => {}
            _ if s.starts_with("http://") || s.starts_with("https://") || ftp::is_ftp(&s) => links.extend(dropzone::links_in(&s)),
            _ => {
                let p = std::path::PathBuf::from(&a);
                if p.is_file() {
                    links.extend(dropzone::links_in_file(&p));
                }
            }
        }
    }
    links.dedup();
    links
}

/// Hands links to a ByteRush that's already running, through its local browser-integration
/// endpoint (127.0.0.1, the port from its settings). True when it took them.
fn forward_links(links: &[String]) -> bool {
    use std::io::{Read, Write};
    let port = std::fs::read(engine::data_file())
        .ok()
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
        .and_then(|v| v.get("settings")?.get("port")?.as_u64())
        .unwrap_or(15160) as u16;
    let body = serde_json::json!({ "urls": links }).to_string();
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let Ok(mut s) = std::net::TcpStream::connect_timeout(&addr, std::time::Duration::from_millis(800)) else { return false };
    let _ = s.set_read_timeout(Some(std::time::Duration::from_secs(3)));
    let req = format!(
        "POST /add HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    if s.write_all(req.as_bytes()).is_err() {
        return false;
    }
    let mut resp = String::new();
    let _ = s.take(256).read_to_string(&mut resp);
    resp.starts_with("HTTP/1.1 200")
}

fn window_icon() -> Option<egui::IconData> {
    let img = image::load_from_memory(include_bytes!("../assets/icon-256.png")).ok()?.into_rgba8();
    let (width, height) = img.dimensions();
    Some(egui::IconData { rgba: img.into_raw(), width, height })
}

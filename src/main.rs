#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod autostart;
mod dropzone;
mod engine;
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
    if !win32::claim_single_instance() {
        // A sign-in launch finding ByteRush already open must not pop its window up.
        if !at_sign_in {
            win32::signal_running_instance();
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
        let on = autostart::refresh();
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
    let mut options = eframe::NativeOptions { viewport, renderer: pick_renderer(), ..Default::default() };
    // eframe's wgpu setup also enables OpenGL, and just probing it can crash a graphics driver
    // before any window opens (an AMD OpenGL driver did, Nov 2026). wgpu here only ever runs on
    // Vulkan or Direct3D 12; OpenGL is the glow renderer's job.
    if let eframe::egui_wgpu::WgpuSetup::CreateNew(setup) = &mut options.wgpu_options.wgpu_setup {
        setup.instance_descriptor.backends = eframe::wgpu::Backends::from_env().unwrap_or(eframe::wgpu::Backends::PRIMARY);
        // The integrated GPU: plenty for a 2D interface, and on laptops with two GPUs it keeps
        // the dedicated one asleep (battery) and loads one driver stack, not two (measured:
        // ~140 MB less memory, 31 fewer threads). WGPU_POWER_PREF=high overrides.
        setup.power_preference = eframe::wgpu::PowerPreference::from_env().unwrap_or(eframe::wgpu::PowerPreference::LowPower);
    }

    let result = eframe::run_native(
        "ByteRush",
        options,
        Box::new(move |cc| Ok(Box::new(ui::App::new(cc, engine, start_in_tray)))),
    );
    rt.shutdown_timeout(std::time::Duration::from_secs(1));
    result
}

/// wgpu (Vulkan / Direct3D 12) waits for the display without spinning the CPU, while OpenGL
/// drivers on Windows often busy-wait: measured at 120 fps, ~22% of a core versus ~100%.
/// A failed wgpu start can't be retried in-process, so check for an adapter first and use
/// OpenGL when there is none (old GPUs, some remote sessions). `BYTERUSH_RENDERER=glow|wgpu`
/// overrides the choice.
fn pick_renderer() -> eframe::Renderer {
    match std::env::var("BYTERUSH_RENDERER").as_deref() {
        Ok("glow") => return eframe::Renderer::Glow,
        Ok("wgpu") => return eframe::Renderer::Wgpu,
        _ => {}
    }
    use eframe::wgpu;
    let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
        backends: wgpu::Backends::PRIMARY,
        ..Default::default()
    });
    if instance.enumerate_adapters(wgpu::Backends::PRIMARY).is_empty() {
        eframe::Renderer::Glow
    } else {
        eframe::Renderer::Wgpu
    }
}

fn window_icon() -> Option<egui::IconData> {
    let img = image::load_from_memory(include_bytes!("../assets/icon-256.png")).ok()?.into_rgba8();
    let (width, height) = img.dimensions();
    Some(egui::IconData { rgba: img.into_raw(), width, height })
}

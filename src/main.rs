#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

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
    if !win32::claim_single_instance() {
        win32::signal_running_instance();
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
    engine.start_background();

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("ByteRush")
        .with_app_id("byterush")
        .with_inner_size([1220.0, 760.0])
        .with_min_inner_size([900.0, 560.0])
        .with_decorations(!engine.settings().compact_titlebar);
    if let Some(icon) = window_icon() {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions { viewport, renderer: pick_renderer(), ..Default::default() };

    let result = eframe::run_native(
        "ByteRush",
        options,
        Box::new(move |cc| Ok(Box::new(ui::App::new(cc, engine)))),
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

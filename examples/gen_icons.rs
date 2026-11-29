//! Renders assets/icon.svg into every icon the project ships:
//!   cargo run --example gen_icons --features icons
//!
//! - assets/icon-256.png         window icon (embedded in the app)
//! - assets/icon.ico             Windows .exe icon (16..256 px)
//! - extension/icons/icon-N.png  browser extension icons

use resvg::{tiny_skia, usvg};
use std::path::Path;

fn render(tree: &usvg::Tree, size: u32) -> Vec<u8> {
    let mut pixmap = tiny_skia::Pixmap::new(size, size).expect("pixmap");
    let scale = size as f32 / tree.size().width();
    resvg::render(tree, tiny_skia::Transform::from_scale(scale, scale), &mut pixmap.as_mut());
    pixmap.encode_png().expect("png")
}

/// Renders the icon at `art` pixels centred on a transparent `canvas`-pixel square.
fn render_padded(tree: &usvg::Tree, art: u32, canvas: u32) -> Vec<u8> {
    let mut pixmap = tiny_skia::Pixmap::new(canvas, canvas).expect("pixmap");
    let scale = art as f32 / tree.size().width();
    let offset = (canvas - art) as f32 / 2.0;
    let transform = tiny_skia::Transform::from_scale(scale, scale).post_translate(offset, offset);
    resvg::render(tree, transform, &mut pixmap.as_mut());
    pixmap.encode_png().expect("png")
}

/// ICO file whose entries are PNG images (supported since Windows Vista).
fn ico(images: &[(u32, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&[0, 0, 1, 0]);
    out.extend_from_slice(&(images.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * images.len() as u32;
    for (size, png) in images {
        let dim = if *size >= 256 { 0 } else { *size as u8 };
        out.extend_from_slice(&[dim, dim, 0, 0]);
        out.extend_from_slice(&1u16.to_le_bytes()); // colour planes
        out.extend_from_slice(&32u16.to_le_bytes()); // bits per pixel
        out.extend_from_slice(&(png.len() as u32).to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset += png.len() as u32;
    }
    for (_, png) in images {
        out.extend_from_slice(png);
    }
    out
}

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let svg = std::fs::read(root.join("assets/icon.svg")).expect("read assets/icon.svg");
    let tree = usvg::Tree::from_data(&svg, &usvg::Options::default()).expect("parse svg");

    std::fs::write(root.join("assets/icon-256.png"), render(&tree, 256)).unwrap();

    let ico_sizes = [16, 24, 32, 48, 64, 128, 256];
    let images: Vec<(u32, Vec<u8>)> = ico_sizes.iter().map(|s| (*s, render(&tree, *s))).collect();
    std::fs::write(root.join("assets/icon.ico"), ico(&images)).unwrap();

    let ext = root.join("extension/icons");
    std::fs::create_dir_all(&ext).unwrap();
    for s in [16, 32, 48, 128] {
        std::fs::write(ext.join(format!("icon-{s}.png")), render(&tree, s)).unwrap();
    }

    // Store listing icons.
    let store = root.join("store/assets");
    std::fs::create_dir_all(&store).unwrap();
    // Chrome Web Store: 128x128 with the artwork at 96x96 and 16px transparent padding.
    std::fs::write(store.join("chrome-store-icon-128.png"), render_padded(&tree, 96, 128)).unwrap();
    // Microsoft Edge Add-ons: 300x300 logo.
    std::fs::write(store.join("edge-logo-300.png"), render(&tree, 300)).unwrap();
    println!("icons written");
}

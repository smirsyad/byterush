//! Embeds the ByteRush icon and version info into the Windows executable.

fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    println!("cargo:rerun-if-env-changed=WINDRES");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    if !std::path::Path::new("assets/icon.ico").exists() {
        println!("cargo:warning=assets/icon.ico missing; run `cargo run --example gen_icons --features icons`");
        return;
    }
    let mut res = winresource::WindowsResource::new();
    res.set_icon("assets/icon.ico")
        .set("ProductName", "ByteRush")
        .set("FileDescription", "ByteRush Download Manager")
        .set("CompanyName", "ByteRush");
    if let Ok(path) = std::env::var("WINDRES") {
        res.set_windres_path(&path);
    }
    if let Ok(path) = std::env::var("AR_x86_64_pc_windows_gnu") {
        res.set_ar_path(&path);
    }
    if let Err(e) = res.compile() {
        println!("cargo:warning=could not embed the exe icon: {e}");
    }
}

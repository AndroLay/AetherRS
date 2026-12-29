//! `aetherfiles`: AetherRS File Explorer binary crate.
//! Isolated as its own package so it stays on `panic = "unwind"` (protecting `catch_unwind`
//! around third-party COM `IPreviewHandler` calls) while the rest of the workspace compiles
//! with `[profile.release-abort]` (`panic = "abort"`).
#![windows_subsystem = "windows"]

fn main() {
    aether_rs::crash::install_crash_hook("aetherfiles");
    aether_rs::text_edit::install();
    aether_rs::lang::start();
    std::process::exit(aether_rs::files::frame::fm_main());
}

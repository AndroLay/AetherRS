//! `aetherfiles`: AetherRS File Explorer binary crate.
//! Isolated as its own package so it stays on `panic = "unwind"` (protecting `catch_unwind`
//! around third-party COM `IPreviewHandler` calls) while the rest of the workspace compiles
//! with `[profile.release-abort]` (`panic = "abort"`).
#![windows_subsystem = "windows"]

fn main() {
    aether_files::crash::install_crash_hook("aetherfiles");
    aether_files::text_edit::install();
    aether_files::lang::start();
    std::process::exit(aether_files::files::frame::fm_main());
}

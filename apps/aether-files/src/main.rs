//! `aetherfiles`: AetherRS File Explorer binary crate.
//! Isolated as its own package so it stays on `panic = "unwind"`: a mistake of ours in reading one file must not close the
//! window (`details.rs`). The rest of the workspace compiles with `[profile.release-abort]` (`panic = "abort"`). Code of
//! other programs is kept away by separate processes, not by this (docs/decisions/0002).
#![windows_subsystem = "windows"]

fn main() {
    aether_files::crash::install_crash_hook("aetherfiles");
    aether_files::text_edit::install();
    aether_files::lang::start();
    std::process::exit(aether_files::files::window::run::fm_main());
}

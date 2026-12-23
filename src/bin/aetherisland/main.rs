//! Standalone Aether Island binary (`aetherisland.exe`) — runs on Windows 10/11 without replacing Explorer.
#![windows_subsystem = "windows"]

fn main() {
    aether_rs::crash::install_crash_hook("aetherisland");
    aether_rs::text_edit::install();
    aether_rs::lang::start();
    std::process::exit(aether_rs::shell::standalone::run_standalone_island());
}

//! Standalone Aether Island binary (`aetherisland.exe`) — runs on Windows 10/11 without replacing Explorer.
#![windows_subsystem = "windows"]

fn main() {
    aether_core::crash::install_crash_hook("aetherisland");
    aether_core::text_edit::install();
    aether_core::lang::start();
    std::process::exit(aether_shell_rt::standalone::run_standalone_island());
}

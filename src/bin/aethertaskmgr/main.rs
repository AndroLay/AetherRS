//! Bin aethertaskmgr: titik masuk Task Manager AetherRS (aether_rs::taskmgr::run).
#![windows_subsystem = "windows"]

fn main() {
    aether_rs::crash::install_crash_hook("aethertaskmgr");
    aether_rs::text_edit::install();
    aether_rs::lang::start();
    std::process::exit(aether_rs::taskmgr::run());
}

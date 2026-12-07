//! Bin aethertaskmgr: titik masuk Task Manager AetherRS (aether_rs::taskmgr::run).
#![windows_subsystem = "windows"]

fn main() {
    aether_rs::crash::install_crash_hook("aethertaskmgr");
    std::process::exit(aether_rs::taskmgr::run());
}

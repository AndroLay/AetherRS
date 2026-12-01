//! Bin aethertaskmgr: titik masuk Task Manager AetherRS (aether_rs::taskmgr::run).
#![windows_subsystem = "windows"]

fn main() {
    std::process::exit(aether_rs::taskmgr::run());
}

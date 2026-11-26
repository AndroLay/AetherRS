//! Bin aethertaskmgr: titik masuk Task Manager AetherRS (w12::taskmgr::run).
#![windows_subsystem = "windows"]

fn main() {
    std::process::exit(w12::taskmgr::run());
}

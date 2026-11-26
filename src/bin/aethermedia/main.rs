//! Bin aethermedia: AetherRS Media Player (w12::media::run).
#![windows_subsystem = "windows"]

fn main() {
    std::process::exit(w12::media::run());
}

//! Bin aethermedia: AetherRS Media Player (aether_rs::media::run).
#![windows_subsystem = "windows"]

fn main() {
    std::process::exit(aether_rs::media::run());
}

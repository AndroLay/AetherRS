//! Bin aethermedia: AetherRS Media Player (aether_rs::media::run).
#![windows_subsystem = "windows"]

fn main() {
    aether_rs::crash::install_crash_hook("aethermedia");
    aether_rs::text_edit::install();
    aether_rs::lang::start();
    std::process::exit(aether_rs::media::run());
}

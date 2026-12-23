//! Bin aethersettings: titik masuk AetherRS Settings (aether_rs::aether_settings::run).
#![windows_subsystem = "windows"]

fn main() {
    aether_rs::crash::install_crash_hook("aethersettings");
    aether_rs::text_edit::install();
    aether_rs::lang::start();
    std::process::exit(aether_rs::aether_settings::run());
}

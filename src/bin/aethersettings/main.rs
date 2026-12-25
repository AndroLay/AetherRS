//! aethersettings: the entry point of AetherRS Settings.
#![windows_subsystem = "windows"]

fn main() {
    aether_rs::crash::install_crash_hook("aethersettings");
    aether_rs::text_edit::install();
    aether_rs::lang::start();
    if aether_rs::to_windows::command() {
        return;
    }
    std::process::exit(aether_rs::aether_settings::run());
}

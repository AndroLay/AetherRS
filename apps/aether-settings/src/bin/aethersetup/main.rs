#![windows_subsystem = "windows"]

fn main() {
    aether_core::crash::install_crash_hook("aethersetup");
    aether_core::text_edit::install();
    aether_core::lang::start();
    std::process::exit(aether_settings::installer::run());
}

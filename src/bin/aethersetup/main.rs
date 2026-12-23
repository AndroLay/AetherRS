#![windows_subsystem = "windows"]

fn main() {
    aether_rs::crash::install_crash_hook("aethersetup");
    aether_rs::text_edit::install();
    std::process::exit(aether_rs::installer::run());
}

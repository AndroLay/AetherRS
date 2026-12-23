#![windows_subsystem = "windows"]

fn main() {
    aether_rs::crash::install_crash_hook("aethercleanup");
    aether_rs::text_edit::install();
    std::process::exit(aether_rs::cleanup::run());
}

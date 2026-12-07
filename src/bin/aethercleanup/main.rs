#![windows_subsystem = "windows"]

fn main() {
    aether_rs::crash::install_crash_hook("aethercleanup");
    std::process::exit(aether_rs::cleanup::run());
}

#![windows_subsystem = "windows"]

fn main() {
    aether_rs::crash::install_crash_hook("aethersetup");
    std::process::exit(aether_rs::installer::run());
}

#![windows_subsystem = "windows"]

fn main() {
    aether_rs::crash::install_crash_hook("aetherwall");
    std::process::exit(aether_rs::livewall::run());
}

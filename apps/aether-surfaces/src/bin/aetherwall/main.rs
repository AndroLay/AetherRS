#![windows_subsystem = "windows"]

fn main() {
    aether_core::crash::install_crash_hook("aetherwall");
    std::process::exit(aether_surfaces::livewall::run());
}

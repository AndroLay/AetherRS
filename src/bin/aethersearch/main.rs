#![windows_subsystem = "windows"]

fn main() {
    aether_rs::crash::install_crash_hook("aethersearch");
    std::process::exit(aether_rs::fastsearch::run());
}

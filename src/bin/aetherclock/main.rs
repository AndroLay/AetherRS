#![windows_subsystem = "windows"]

fn main() {
    aether_rs::crash::install_crash_hook("aetherclock");
    std::process::exit(aether_rs::clock::run());
}

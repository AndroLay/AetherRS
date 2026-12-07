#![windows_subsystem = "windows"]

fn main() {
    aether_rs::crash::install_crash_hook("aetherpaint");
    std::process::exit(aether_rs::paint::run());
}

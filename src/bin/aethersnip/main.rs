#![windows_subsystem = "windows"]

fn main() {
    aether_rs::crash::install_crash_hook("aethersnip");
    std::process::exit(aether_rs::snip::run());
}

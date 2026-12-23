//! Bin aetherphotos: AetherRS Photos (aether_rs::photos::run).
#![windows_subsystem = "windows"]

fn main() {
    aether_rs::crash::install_crash_hook("aetherphotos");
    aether_rs::text_edit::install();
    std::process::exit(aether_rs::photos::run());
}

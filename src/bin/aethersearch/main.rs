#![windows_subsystem = "windows"]

fn main() {
    aether_rs::crash::install_crash_hook("aethersearch");
    aether_rs::text_edit::install();
    std::process::exit(aether_rs::fastsearch::run());
}

#![windows_subsystem = "windows"]

fn main() {
    aether_rs::crash::install_crash_hook("aetherclock");
    aether_rs::text_edit::install();
    std::process::exit(aether_rs::clock::run());
}

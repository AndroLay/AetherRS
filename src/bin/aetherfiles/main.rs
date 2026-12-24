//! aetherfiles: the entry point of the file manager.
#![windows_subsystem = "windows"]

fn main() {
    aether_rs::crash::install_crash_hook("aetherfiles");
    aether_rs::text_edit::install();
    aether_rs::lang::start();
    std::process::exit(aether_rs::files::frame::fm_main());
}

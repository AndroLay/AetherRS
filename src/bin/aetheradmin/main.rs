#![windows_subsystem = "windows"]

fn main() {
    aether_rs::crash::install_crash_hook("aetheradmin");
    aether_rs::text_edit::install();
    aether_rs::lang::start();
    std::process::exit(aether_rs::admin::run());
}

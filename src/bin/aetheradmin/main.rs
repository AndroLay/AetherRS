#![windows_subsystem = "windows"]

fn main() {
    aether_rs::crash::install_crash_hook("aetheradmin");
    std::process::exit(aether_rs::admin::run());
}

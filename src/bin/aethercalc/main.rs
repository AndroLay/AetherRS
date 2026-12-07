#![windows_subsystem = "windows"]

fn main() {
    aether_rs::crash::install_crash_hook("aethercalc");
    std::process::exit(aether_rs::calc::run());
}

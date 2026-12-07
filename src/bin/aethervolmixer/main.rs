#![windows_subsystem = "windows"]

fn main() {
    aether_rs::crash::install_crash_hook("aethervolmixer");
    std::process::exit(aether_rs::volmixer::run());
}

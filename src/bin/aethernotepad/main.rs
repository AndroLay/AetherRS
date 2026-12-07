#![windows_subsystem = "windows"]

fn main() {
    aether_rs::crash::install_crash_hook("aethernotepad");
    std::process::exit(aether_rs::notepad::run());
}

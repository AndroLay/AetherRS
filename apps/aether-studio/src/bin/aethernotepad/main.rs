#![windows_subsystem = "windows"]

fn main() {
    aether_studio::crash::install_crash_hook("aethernotepad");
    aether_studio::text_edit::install();
    aether_studio::lang::start();
    std::process::exit(aether_studio::notepad::run());
}

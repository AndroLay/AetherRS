#![windows_subsystem = "windows"]

fn main() {
    aether_rs::crash::install_crash_hook("aethercam");
    std::process::exit(aether_rs::camera::run());
}

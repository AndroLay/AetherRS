#![windows_subsystem = "windows"]

fn main() {
    aether_rs::crash::install_crash_hook("aethercopy");
    std::process::exit(aether_rs::copy_dlg::run());
}

#![windows_subsystem = "windows"]

fn main() {
    aether_utilities::crash::install_crash_hook("aethercopy");
    aether_utilities::text_edit::install();
    aether_utilities::lang::start();
    std::process::exit(aether_utilities::copy_dlg::run());
}

//! aethershell: the entry point of the shell.

#![windows_subsystem = "windows"]

fn main() {
    aether_rs::crash::install_crash_hook("aethershell");
    aether_rs::profile::settle();
    aether_rs::text_edit::install();
    aether_rs::lang::start();
    aether_rs::aether_settings::model::spawn_background_auto_update();
    std::process::exit(aether_rs::shell::core_c4b::w_win_main());
}

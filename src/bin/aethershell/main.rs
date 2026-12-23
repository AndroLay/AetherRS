//! Bin aethershell: titik masuk shell (wWinMain aethershell.cpp:5108-5284) yang memanggil aether_rs::shell::core_c4b::w_win_main.

#![windows_subsystem = "windows"]

fn main() {
    aether_rs::crash::install_crash_hook("aethershell");
    aether_rs::text_edit::install();
    aether_rs::lang::start();
    aether_rs::aether_settings::model::spawn_background_auto_update();
    std::process::exit(aether_rs::shell::core_c4b::w_win_main());
}

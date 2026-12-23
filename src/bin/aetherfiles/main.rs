//! Bin aetherfiles: titik masuk file manager (wWinMain aetherfiles.cpp:704-749) yang memanggil aether_rs::files::frame::fm_main.
//! Status: belum diuji runtime; hanya cargo check.
#![windows_subsystem = "windows"]

fn main() {
    aether_rs::crash::install_crash_hook("aetherfiles");
    aether_rs::text_edit::install();
    aether_rs::lang::start();
    std::process::exit(aether_rs::files::frame::fm_main());
}

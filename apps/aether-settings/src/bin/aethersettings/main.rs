//! aethersettings: the entry point of AetherRS Settings.
#![windows_subsystem = "windows"]

fn main() {
    if let Some(code) = aether_rs::shell_rpc::serve(aether_rs::aether_settings::rpc_handlers::handle_settings) {
        std::process::exit(code);
    }
    aether_rs::crash::install_crash_hook("aethersettings");
    aether_rs::text_edit::install();
    aether_rs::lang::start();
    if aether_rs::to_windows::command() {
        return;
    }
    if let Some(code) = aether_rs::aether_settings::model::run_bg_command() {
        std::process::exit(code);
    }
    std::process::exit(aether_rs::aether_settings::run());
}

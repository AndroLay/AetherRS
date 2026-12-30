//! aethersettings: the entry point of AetherRS Settings.
#![windows_subsystem = "windows"]

fn main() {
    if let Some(code) = aether_shell_core::links::rpc::serve(aether_settings::aether_settings::rpc_handlers::handle_settings) {
        std::process::exit(code);
    }
    aether_core::crash::install_crash_hook("aethersettings");
    aether_core::text_edit::install();
    aether_core::lang::start();
    if aether_shell_core::takeover::to_windows::command() {
        return;
    }
    if let Some(code) = aether_settings::aether_settings::model::run_bg_command() {
        std::process::exit(code);
    }
    std::process::exit(aether_settings::aether_settings::run());
}

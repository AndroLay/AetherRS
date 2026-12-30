//! aethershell: the entry point of the shell.

#![windows_subsystem = "windows"]

fn main() {
    aether_core::crash::install_crash_hook("aethershell");
    if std::env::args().any(|a| a.eq_ignore_ascii_case("--safe-mode")) {
        // v3.1 Watchdog Safe Mode contract: session-only runtime override (never mutates permanent
        // registry/settings.ini; external add-ons rejected and default Look forced in memory).
        aether_shell_core::addons::enable_runtime_safe_mode();
        aether_core::log::log("aethershell: started in --safe-mode (session runtime override; external add-ons paused, default Look active)");
    }
    aether_core::profile::settle();
    aether_core::text_edit::install();
    aether_core::lang::start();
    aether_shell::shell::settings_helper::spawn_bg_auto_update();
    std::process::exit(aether_shell::shell::run::w_win_main());
}

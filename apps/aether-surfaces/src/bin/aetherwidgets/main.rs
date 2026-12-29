//! Standalone AetherRS Desktop Widgets binary (`aetherwidgets.exe`) — runs alongside stock Windows Explorer.
#![windows_subsystem = "windows"]

fn main() {
    aether_core::crash::install_crash_hook("aetherwidgets");
    aether_core::text_edit::install();
    aether_core::lang::start();
    std::process::exit(aether_shell_rt::standalone::run_standalone_widgets());
}

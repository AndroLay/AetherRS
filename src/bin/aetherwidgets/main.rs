//! Standalone AetherRS Desktop Widgets binary (`aetherwidgets.exe`) — runs alongside stock Windows Explorer.
#![windows_subsystem = "windows"]

fn main() {
    aether_rs::crash::install_crash_hook("aetherwidgets");
    aether_rs::text_edit::install();
    aether_rs::lang::start();
    std::process::exit(aether_rs::shell::standalone::run_standalone_widgets());
}

//! Bin aetherphotos: AetherRS Photos (aether_studio::photos::run).
#![windows_subsystem = "windows"]

fn main() {
    if let Some(code) = aether_shell_core::links::rpc::serve(aether_studio::rpc_handlers::handle_photos) {
        std::process::exit(code);
    }
    aether_studio::crash::install_crash_hook("aetherphotos");
    aether_studio::text_edit::install();
    aether_studio::lang::start();
    std::process::exit(aether_studio::photos::run());
}

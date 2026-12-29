#![windows_subsystem = "windows"]

fn main() {
    if let Some(code) = aether_rs::agent::rpc::serve(aether_rs::agent::rpc::handle_cleanup) {
        std::process::exit(code);
    }
    aether_rs::crash::install_crash_hook("aethercleanup");
    aether_rs::text_edit::install();
    aether_rs::lang::start();
    std::process::exit(aether_rs::cleanup::run());
}

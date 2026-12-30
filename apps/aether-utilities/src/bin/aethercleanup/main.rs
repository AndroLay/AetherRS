#![windows_subsystem = "windows"]

fn main() {
    if let Some(code) = aether_shell_core::links::rpc::serve(aether_utilities::rpc_handlers::handle_cleanup) {
        std::process::exit(code);
    }
    aether_utilities::crash::install_crash_hook("aethercleanup");
    aether_utilities::text_edit::install();
    aether_utilities::lang::start();
    std::process::exit(aether_utilities::cleanup::run());
}

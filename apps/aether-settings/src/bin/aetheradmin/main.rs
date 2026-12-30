#![windows_subsystem = "windows"]

fn main() {
    if let Some(code) = aether_shell_core::links::rpc::serve(aether_settings::aether_settings::rpc_handlers::handle_admin) {
        std::process::exit(code);
    }
    aether_core::crash::install_crash_hook("aetheradmin");
    aether_core::text_edit::install();
    aether_core::lang::start();
    std::process::exit(aether_settings::admin::run());
}

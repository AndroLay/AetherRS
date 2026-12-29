#![windows_subsystem = "windows"]

fn main() {
    if let Some(code) = aether_rs::shell_rpc::serve(aether_rs::aether_settings::rpc_handlers::handle_admin) {
        std::process::exit(code);
    }
    aether_rs::crash::install_crash_hook("aetheradmin");
    aether_rs::text_edit::install();
    aether_rs::lang::start();
    std::process::exit(aether_rs::admin::run());
}

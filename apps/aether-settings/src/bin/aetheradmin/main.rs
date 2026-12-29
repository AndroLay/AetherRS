#![windows_subsystem = "windows"]

fn main() {
    if let Some(code) = aether_rs::agent::rpc::serve(aether_rs::agent::rpc::handle_admin) {
        std::process::exit(code);
    }
    aether_rs::crash::install_crash_hook("aetheradmin");
    aether_rs::text_edit::install();
    aether_rs::lang::start();
    std::process::exit(aether_rs::admin::run());
}

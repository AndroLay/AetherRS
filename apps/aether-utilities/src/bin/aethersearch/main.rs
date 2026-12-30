#![windows_subsystem = "windows"]

fn main() {
    if std::env::args().nth(1).as_deref() == Some("--run-index") {
        std::process::exit(aether_utilities::pcindex::run_aside());
    }
    if let Some(code) = aether_shell_core::links::rpc::serve(aether_utilities::rpc_handlers::handle_search) {
        std::process::exit(code);
    }
    aether_utilities::crash::install_crash_hook("aethersearch");
    aether_utilities::text_edit::install();
    aether_utilities::lang::start();
    std::process::exit(aether_utilities::fastsearch::run());
}

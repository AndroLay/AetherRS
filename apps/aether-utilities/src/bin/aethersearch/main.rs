#![windows_subsystem = "windows"]

fn main() {
    if std::env::args().nth(1).as_deref() == Some("--run-index") {
        std::process::exit(aether_rs::pcindex::run_aside());
    }
    if let Some(code) = aether_rs::agent::rpc::serve(aether_rs::agent::rpc::handle_search) {
        std::process::exit(code);
    }
    aether_rs::crash::install_crash_hook("aethersearch");
    aether_rs::text_edit::install();
    aether_rs::lang::start();
    std::process::exit(aether_rs::fastsearch::run());
}

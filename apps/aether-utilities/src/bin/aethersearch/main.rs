#![windows_subsystem = "windows"]

fn main() {
    if let Some(code) = aether_rs::agent::rpc::serve(aether_rs::agent::rpc::handle_search) {
        std::process::exit(code);
    }
    aether_rs::crash::install_crash_hook("aethersearch");
    aether_rs::text_edit::install();
    aether_rs::lang::start();
    std::process::exit(aether_rs::fastsearch::run());
}

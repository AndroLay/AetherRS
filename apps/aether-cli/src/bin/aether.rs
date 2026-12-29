//! `aether`: control AetherRS from a terminal, a script or an AI agent (see apps/aether-cli).

fn main() {
    std::process::exit(aether_cli::agent::cli::main());
}

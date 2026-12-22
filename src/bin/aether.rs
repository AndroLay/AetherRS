//! `aether`: control AetherRS from a terminal, a script or an AI agent (see src/agent).

fn main() {
    std::process::exit(aether_rs::agent::cli::main());
}

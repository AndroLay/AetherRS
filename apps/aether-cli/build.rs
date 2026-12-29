use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let meta = aether_build::emit_build_metadata();
    let root = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("../..");
    // Headless CLI omits multi-resolution icon resource to keep binary lean.
    aether_build::embed_version_manifest_opt(
        Some("aether"),
        "aether.exe",
        "AetherRS command for terminals and AI agents",
        None,
        Some(&root.join("aethershell.manifest")),
        &meta,
    );
}

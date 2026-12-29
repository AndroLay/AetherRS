use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let meta = aether_build::emit_build_metadata();
    let root = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("../..");
    aether_build::embed_version_manifest(
        None,
        "aetherfiles.exe",
        "File Explorer",
        &root.join("assets/icons/aetherfiles.ico"),
        Some(&root.join("aethershell.manifest")),
        &meta,
    );
}

use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let meta = aether_build::emit_build_metadata();
    let root = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("../..");
    let logo = root.join("assets/logo/aetherrs.ico");
    // Only `aetherboot` is in shortcuts; the others work in the background.
    let small = aether_build::small_icon(&logo, 48);
    let manifest = root.join("aethershell.manifest");

    aether_build::embed_raw_rc(Some("aethershell"), &root.join("aethershell.rc"), &[&manifest], false);
    aether_build::embed_version_manifest(Some("aethershell"), "aethershell.exe", "AetherRS Shell", &small, None, &meta);
    aether_build::embed_version_manifest(Some("aetherboot"), "aetherboot.exe", "AetherRS", &logo, Some(&manifest), &meta);
    aether_build::embed_version_manifest(Some("aetherguard"), "aetherguard.exe", "AetherRS Guard", &small, Some(&manifest), &meta);
    aether_build::embed_version_manifest(Some("aethergov"), "aethergov.exe", "AetherRS Governor", &small, Some(&manifest), &meta);
}

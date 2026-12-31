use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let meta = aether_build::emit_build_metadata();
    let root = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("../..");
    let assets = root.join("assets");
    let small = aether_build::small_icon(&assets.join("logo/aetherrs.ico"), 48); // they work in the background
    let manifest = root.join("aethershell.manifest");
    aether_build::embed_rc(Some("aetherwall"), &assets.join("aetherwall.rc"), &meta);
    aether_build::embed_version_manifest(Some("aetherisland"), "aetherisland.exe", "Aether Island", &small, Some(&manifest), &meta);
    aether_build::embed_version_manifest(Some("aetherwidgets"), "aetherwidgets.exe", "AetherRS Desktop Widgets", &small, Some(&manifest), &meta);
}

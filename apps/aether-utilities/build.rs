use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let meta = aether_build::emit_build_metadata();
    let root = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("../..");
    let assets = root.join("assets");
    for bin in [
        "aethersearch",
        "aethercalendar",
        "aetherclock",
        "aethervolmixer",
        "aethercam",
        "aetherrecorder",
        "aethercalc",
        "aethercleanup",
        "aethercopy",
        "aethertaskmgr",
    ] {
        aether_build::embed_rc(Some(bin), &assets.join(format!("{bin}.rc")), &meta);
    }
    aether_build::embed_version_manifest(
        Some("aethertools"),
        "aethertools.exe",
        "AetherRS Daily Tools",
        &assets.join("logo/aetherrs.ico"),
        Some(&root.join("aethershell.manifest")),
        &meta,
    );
}

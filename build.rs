//! Root build script delegated to `crates/aether-build` (supports both MSVC `rc.exe`/`llvm-rc`
//! and GNU `windres` seamlessly while stamping dynamic `CARGO_PKG_VERSION`).

use std::env;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=Cargo.toml");

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR is not set"));
    let meta = aether_build::emit_build_metadata();

    // Shell manifest (RT_MANIFEST, ID 1) linked into `aethershell` and integration tests (ComCtl6).
    let shell_manifest = manifest_dir.join("aethershell.manifest");
    aether_build::embed_raw_rc(
        Some("aethershell"),
        &manifest_dir.join("aethershell.rc"),
        &[&shell_manifest],
        true,
    );

    // Native apps with dedicated `.rc` files under `assets/`.
    let assets_dir = manifest_dir.join("assets");
    for bin in [
        "aethersettings",
        "aethertaskmgr",
        "aetherphotos",
        "aethermedia",
        "aethercleanup",
        "aethernotepad",
        "aethercalc",
        "aetherwall",
        "aetherclock",
        "aethersnip",
        "aethervolmixer",
        "aethercopy",
        "aetheradmin",
        "aethersearch",
        "aethercam",
        "aetherrecorder",
        "aethersetup",
    ] {
        aether_build::embed_rc(Some(bin), &assets_dir.join(format!("{bin}.rc")), &meta);
    }

    // Bins without a dedicated `.rc` (note: `aetherfiles` now builds in `apps/aether-files`).
    let logo_ico = assets_dir.join("logo").join("aetherrs.ico");
    for (bin, desc) in [
        ("aethershell", "AetherRS Shell"),
        ("aetherboot", "AetherRS"),
        ("aetherguard", "AetherRS Guard"),
        ("aethergov", "AetherRS Governor"),
        ("aetherisland", "Aether Island"),
        ("aetherwidgets", "AetherRS Desktop Widgets"),
        ("aethertools", "AetherRS Daily Tools"),
        ("aether", "AetherRS command for terminals and AI agents"),
    ] {
        // Headless CLI `aether.exe` omits the 47 KB multi-resolution icon resource.
        let icon = if bin == "aether" { None } else { Some(logo_ico.as_path()) };
        let manifest = if bin == "aethershell" { None } else { Some(shell_manifest.as_path()) };
        aether_build::embed_version_manifest_opt(
            Some(bin),
            &format!("{bin}.exe"),
            desc,
            icon,
            manifest,
            &meta,
        );
    }
}

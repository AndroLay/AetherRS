//! Root library build script: emits build metadata and embeds the Common Controls v6 manifest
//! into integration tests. All 29 binary executables now compile their own `.rc`/version resources
//! inside their dedicated `apps/aether-*` cluster crates via `crates/aether-build`.

use std::env;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=Cargo.toml");
    let _meta = aether_build::emit_build_metadata();

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR is not set"));
    let shell_manifest = manifest_dir.join("aethershell.manifest");
    // Embed ComCtl6 manifest into integration tests only (`bin = None` would link lib; pass tests-only via helper).
    aether_build::embed_tests_rc(&manifest_dir.join("aethershell.rc"), &[&shell_manifest]);
}

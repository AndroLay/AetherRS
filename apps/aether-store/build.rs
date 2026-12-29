use std::path::PathBuf;

fn main() {
    let meta = aether_build::emit_build_metadata();
    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let rc = manifest_dir.join("../../assets/aetherstore.rc");
    aether_build::embed_rc(None, &rc, &meta);
}

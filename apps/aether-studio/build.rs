use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let meta = aether_build::emit_build_metadata();
    let assets = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("../../assets");
    for bin in ["aetherphotos", "aethermedia", "aethernotepad", "aethersnip"] {
        aether_build::embed_rc(Some(bin), &assets.join(format!("{bin}.rc")), &meta);
    }
}

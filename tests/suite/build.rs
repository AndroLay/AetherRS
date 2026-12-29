use std::env;
use std::path::PathBuf;

fn main() {
    let dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let root = dir.join("../..");
    let rc = root.join("aethershell.rc");
    let manifest = root.join("aethershell.manifest");
    aether_build::embed_tests_rc(&rc, &[&manifest]);
}

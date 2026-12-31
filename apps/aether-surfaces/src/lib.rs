//! AetherRS standalone desktop surfaces cluster (`aetherisland`, `aetherwidgets`, `aetherwall`).
//! 100% detached from root `aether-rs` and full `apps/aether-shell` — depends strictly on Layer 0/1 crates.

#![deny(clippy::undocumented_unsafe_blocks)]
#![deny(dead_code, unused_imports, unused_variables)]

pub use aether_core::{app_frame, crash, ini, lang, log, reg, text_edit, wide};
pub use aether_shell_rt::standalone;

pub mod livewall;

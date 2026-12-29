//! AetherRS standalone desktop surfaces cluster (`aetherisland`, `aetherwidgets`, `aetherwall`).
//! 100% detached from root `aether-rs` and full `apps/aether-shell` — depends strictly on Layer 0/1 crates.

#![allow(dead_code, unused_imports, unused_variables, non_snake_case, non_upper_case_globals)]

pub use aether_core::{app_frame, crash, ini, lang, log, reg, text_edit, wide};
pub use aether_shell_core::{apps, img, wall_library};
pub use aether_shell_rt::standalone;

pub mod media {
    pub use aether_shell_core::media_engine as engine;
    pub use aether_shell_core::media_meta as meta;
}

pub mod livewall;

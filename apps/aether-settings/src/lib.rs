//! AetherRS Settings, System Tools, and Setup installer cluster (`aethersettings`, `aetheradmin`, `aethersetup`).
//! 100% detached from root `aether-rs` — depends strictly on Layer 0/1 crates.

#![deny(dead_code, unused_imports, unused_variables)]

pub use aether_core::{
    app_frame, canvas, crash, envs, fmt, ini, lang, lazy, log, procs, profile, reg, sync,
    text_edit, wide,
};
pub use aether_index::pcindex;
pub use aether_schema::{bar_plan, gov_logic, nl_json, themepack, version, widget_logic};
pub use aether_widget_sdk as widget_sdk;

pub mod media {
    pub use aether_schema::{AUDIO_EXTS as AUDIO, VIDEO_EXTS as VIDEO};
}
pub mod snip {
    pub use aether_core::pe_info::screenshot_dir;
}
pub mod taskmgr {
    pub mod model {
        pub use aether_core::pe_info::version_field;
    }
}

pub mod about_info;
pub mod admin;
pub mod aether_settings;
pub mod installer;
pub(crate) mod os;
pub mod sky;
pub mod updates;
pub mod win_widgets_policy;

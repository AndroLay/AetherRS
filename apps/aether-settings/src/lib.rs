//! AetherRS Settings, System Tools, and Setup installer cluster (`aethersettings`, `aetheradmin`, `aethersetup`).
//! 100% detached from root `aether-rs` — depends strictly on Layer 0/1 crates.

#![deny(dead_code, unused_imports, unused_variables)]

pub use aether_core::{
    app_frame, canvas, crash, envs, fmt, ini, lang, lazy, log, procs, profile, reg, sync,
    text_edit, wide,
};
pub use aether_index::pcindex;
pub use aether_schema::{bar_plan, gov_logic, nl_json, themepack, version, widget_logic};
pub use aether_shell_core::{
    addon_sandbox, addon_store, addons, apps, apps_triggers, audio_outputs, battery, cal_oauth,
    diag_bundle, file_ops, form, gamebar, guide, handlers, icon_convert, logon_task, personal_cfg,
    picfile, places, printers, qs_link, qs_ops, rpc as shell_rpc, shell_ipc, terminal_shell,
    to_windows, tones, wall_library, wifi, win_components, };
pub use aether_widget_sdk as widget_sdk;

pub mod cleanup {
    pub use aether_shell_core::cleanup_scan as scan;
}
pub mod media {
    pub use aether_schema::{AUDIO_EXTS as AUDIO, VIDEO_EXTS as VIDEO};
    pub use aether_shell_core::media_engine as engine;
    pub use aether_shell_core::media_meta as meta;
}
pub mod snip {
    pub use aether_core::pe_info::screenshot_dir;
}
pub mod taskmgr {
    pub use aether_shell_core::app_icons as icons;
    pub mod model {
        pub use aether_core::pe_info::version_field;
    }
}
pub mod tools {
    pub use aether_shell_core::img;
    pub use aether_shell_core::qr;
}

pub mod about_info;
pub mod admin;
pub mod aether_settings;
pub mod installer;
pub(crate) mod os;
pub mod sky;
pub mod updates;
pub mod win_widgets_policy;

//! AetherRS Core Desktop Shell & supervisor cluster (`aethershell`, `aetherboot`, `aethergov`, `aetherguard`).
//! 100% detached from root `aether-rs` — depends strictly on Layer 0/1 crates.

#![deny(unused_imports)]
#![deny(dead_code, unused_variables)]

pub use aether_core::{
    app_frame, canvas, crash, envs, fmt, ini, lang, lazy, log, procs, profile, reg, sync,
    text_edit, wide,
};
pub use aether_core::{w12_lazy, w12_lazy_void};
pub use aether_index::pcindex;
pub use aether_schema::{
    bar_fields, bar_plan, cal_logic, diag, dock_logic, dock_wave, gesture_logic, gov_logic,
    kite as sky, media_calm, nl_json, start_lists, stophosts, switcher_logic, tasks_logic,
    themepack, ui_logic, vdfile, version, why, widget_logic,
};

pub mod files {
    pub use aether_index::content;
}

pub mod features;
pub mod shell;

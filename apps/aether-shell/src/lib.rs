//! AetherRS Core Desktop Shell & supervisor cluster (`aethershell`, `aetherboot`, `aethergov`, `aetherguard`).
//! 100% detached from root `aether-rs` — depends strictly on Layer 0/1 crates.

#![deny(unused_imports)]
#![allow(dead_code, unused_variables, non_snake_case, non_upper_case_globals)]

pub use aether_core::{
    app_frame, canvas, crash, envs, fmt, ini, lang, lazy, log, procs, profile, reg, sync,
    text_edit, wide,
};
pub use aether_core::{w12_lazy, w12_lazy_void};
pub use aether_index::pcindex;
pub use aether_schema::{
    bar_fields, bar_plan, cal_logic, diag, dock_logic, dock_wave, events as schema_events, gesture_logic, gov_logic,
    kite as sky, media_calm, nl_json, start_lists, stophosts, switcher_logic, tasks_logic,
    themepack, ui_logic, vdfile, version, why, widget_logic,
};
pub use aether_shell_core::{
    addon_sandbox, addon_store, addons, apps, apps_triggers, audio_outputs, battery, cal_oauth,
    diag_bundle, events, focus, form, gamebar, guide, handlers, logon_task, notif_db, personal_cfg,
    picfile, places, printers, qs_link, qs_ops, query, rpc as shell_rpc, search, shell_ipc,
    terminal_shell, to_windows, tones, uwp_cleanup, wall_library, watch, wifi, win_components,
    win_widgets_policy, NEW_VERSION,
};

pub mod files {
    pub use aether_index::content;
    pub use aether_shell_core::explorer_takeover as takeover;
    pub use aether_shell_core::fx_model as model;
    pub use aether_shell_core::picker_watch as picker;
}

pub mod features;
pub mod shell;

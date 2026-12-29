//! AetherRS transitional root library facade during §8 true modular migration.
//! All Layer 0/1 shared logic lives in `crates/*`; app clusters migrate to `apps/*` across Langkah 2–7.

#![allow(dead_code, unused_imports, unused_variables, non_snake_case, non_upper_case_globals)]

// ---- Layer 0: `aether-core` ----
pub use aether_core as core;
pub use aether_core::{
    app_frame, canvas, crash, envs, fmt, ini, lang, lazy, log, procs, profile, reg, sync,
    text_edit, wide,
};
pub use aether_core::{w12_lazy, w12_lazy_void};

// ---- Layer 1: `aether-schema` (pure zero-Win32) ----
pub use aether_schema::{
    bar_plan, cal_logic, diag, dock_logic, downloads, events as schema_events, gesture_logic,
    gov_logic, media_calm, nl_json, start_lists, stophosts, switcher_logic, tasks_logic,
    themepack, ui_logic, vdfile, version, why, widget_logic,
};

// ---- Layer 1: `aether-index` (zero-UI search & AEPCIX02 Deflate index) ----
pub use aether_index::{fm_logic, pcindex};

// ---- Layer 1: `aether-shell-core` (OS services, shell IPC, policies, events, RPC) ----
pub use aether_shell_core::{
    addon_sandbox, addon_store, addons, apps, battery, diag_bundle, events, focus, gamebar, guide,
    handlers, logon_task, notif_db, picfile, places, printers, query, rpc as shell_rpc, search,
    shell_ipc, terminal_shell, to_windows, tones, uwp_cleanup, wall_library, watch, wifi,
    win_components, win_widgets_policy,
};

// ---- Layer 1: Zero-dependency SDKs & data crates ----
pub use aether_ical as ical;
pub use aether_island_sdk as island_sdk;
pub use aether_theme as theme;
pub use aether_tz as tz;
pub use aether_widget_sdk as widget_sdk;

// ---- App modules (migrating to `apps/aether-*` in Langkah 2..7) ----
pub mod agent;
pub mod icon_convert;
pub mod shell;
pub mod files;
pub mod form;
pub mod aether_settings;
pub mod taskmgr;
pub mod photos;
pub mod media;
pub mod cleanup;
pub mod notepad;
pub mod calc;
pub mod clock;
pub mod snip;
pub mod livewall;
pub mod volmixer;
pub mod copy_dlg;
pub mod admin;
pub mod updates;
pub mod fastsearch;
pub mod recorder;
pub mod camera;
pub mod installer;
pub mod sky;
pub mod apps_triggers;
pub mod tools;

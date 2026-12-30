//! Dev-only test facade mapping `aether_rs::*` paths onto the true modular
//! Layer 0/1/2 crates (`crates/aether-*` and `apps/aether-*`). Never linked into production binaries.

#![allow(unused_imports)]

pub use aether_core::{
    app_frame, canvas, crash, envs, fmt, ini, lang, lazy, log, procs, profile, reg, sync,
    text_edit, wide,
};
pub use aether_core::{w12_lazy, w12_lazy_void};
pub use aether_index::{fm_logic, pcindex};
pub use aether_schema::{
    bar_plan, cal_logic, diag, dock_logic, downloads, events as schema_events, gesture_logic,
    gov_logic, kite as sky, media_calm, nl_json, start_lists, stophosts, switcher_logic,
    tasks_logic, themepack, ui_logic, vdfile, version, why, widget_logic,
};
pub use aether_shell_core::{
    addon_sandbox, addon_store, addons, apps, apps_triggers, audio_outputs, battery, cal_oauth,
    diag_bundle, events, focus, form, gamebar, guide, handlers, logon_task, notif_db, personal_cfg,
    picfile, places, printers, qs_link, qs_ops, query, rpc as shell_rpc, search, shell_ipc,
    terminal_shell, to_windows, tones, uwp_cleanup, wall_library, watch, wifi, win_components,
    win_widgets_policy, NEW_VERSION,
};
pub use aether_cli::agent;
pub use aether_files::files;
pub use ::aether_settings::{admin, aether_settings, installer, updates};
pub use aether_shell::{features, shell};
pub use aether_studio::{media, notepad, photos, snip};
pub use aether_surfaces::livewall;
pub use aether_utilities::{calc, cleanup, copy_dlg, fastsearch, recorder, taskmgr, tools};

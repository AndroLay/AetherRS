//! Layer 1 (`aether-shell-rt`): shared desktop surface runtime (`core_c1`, `notch`, `widgets`,
//! `island_host`, `downloads`, `popups`, `nightlight`, `standalone`) used by BOTH standalone
//! `apps/aether-surfaces` (`aetherisland.exe`, `aetherwidgets.exe`) and full `apps/aether-shell`
//! (`aethershell.exe`).
//!
//! Strictly excludes Taskbar (`core_c2..c4b`), Start Menu (`start*`), Quick Settings (`qs*`, `flyout`),
//! Alt-Tab/Task View (`overlay`, `tasks_ui`), Screen Recorder, Emoji, Snap, and Hotkeys.

#![allow(dead_code, unused_imports, unused_variables, non_snake_case, non_upper_case_globals)]

pub use aether_core::{
    app_frame, canvas, crash, envs, fmt, ini, lang, lazy, log, procs, profile, reg, sync,
    text_edit, wide,
};
pub use aether_core::{w12_lazy, w12_lazy_void};
pub use aether_schema::{
    bar_fields, bar_plan, dock_style, cal_logic, diag, dock_logic, dock_wave, downloads, gesture_logic, media_calm, nl_json,
    start_lists, stophosts, switcher_logic, tasks_logic, ui_logic, vdfile, version, why,
    widget_logic,
};
pub use aether_shell_core::{
    addons, apps, cal_oauth, focus, form, notif_db, places, qs_link, qs_ops, query, search,
    shell_ipc, terminal_shell, to_windows, tones,
};

pub mod away;
pub mod base_prelude;
pub mod cal_sync;
pub mod core_c1;
pub mod defender_watch;
pub mod hooks;
pub mod island_host;
pub mod lyrics;
pub mod media_worker;
pub mod mica_base;
pub mod monitors;
pub mod nightlight;
pub mod notch;
pub mod notif_worker;
pub mod pill_state;
pub mod popups;
pub mod shell_downloads;
pub mod shell_gfx_base;
pub mod standalone;
pub mod starting;
pub mod state;
pub mod sys_metrics;
pub mod theme_fade;
pub mod widgets;

/// Self-alias namespace so moved modules referencing `crate::shell::*` resolve cleanly inside `aether-shell-rt`.
pub mod shell {
    pub use crate::{
        base_prelude, cal_oauth, cal_sync, core_c1, defender_watch, hooks, island_host,
        lyrics, media_worker, mica_base, monitors, nightlight, notch, notif_worker, pill_state,
        popups, qs_link, qs_ops, shell_downloads as downloads, shell_gfx_base, standalone,
        starting, state, sys_metrics, theme_fade, widgets,
    };
}

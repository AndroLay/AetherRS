//! Layer 1 (`aether-shell-rt`): what the full shell (`apps/aether-shell`) and the separate programs of
//! `apps/aether-surfaces` (`aetherisland.exe`, `aetherwidgets.exe`) both need: reading the settings, drawing, Mica, colours,
//! icons, network, volume, battery and music, and on top of that the notch, the widgets, notifications and downloads.
//!
//! The taskbar, Start, Quick Settings, Alt+Tab, snapping and hotkeys aren't here. What this crate needs of them it calls
//! through `hooks`; in the separate programs those calls do nothing.
//!
//! `prelude` has only what nearly every file needs. Everything else is imported by name.

#![deny(unused_imports)]
#![allow(dead_code, unused_variables, non_snake_case, non_upper_case_globals)]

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
pub mod bar;
pub mod battery;
pub mod calendar_sync;
pub mod clock;
pub mod drawing;
pub mod hooks;
pub mod icons;
pub mod ids;
pub mod island_host;
pub mod lyrics;
pub mod media;
pub mod media_worker;
pub mod mica;
pub mod monitors;
pub mod network;
pub mod nightlight;
pub mod notch;
pub mod notifications;
pub mod paths;
pub mod popups;
pub mod prefs;
pub mod prelude;
pub mod programs;
pub mod session;
pub mod settings;
pub mod shell_downloads;
pub mod standalone;
pub mod starting;
pub mod sys_metrics;
pub mod theme;
pub mod theme_fade;
pub mod volume;
pub mod widgets;
pub mod win;
pub mod window_identity;
pub mod winhttp;

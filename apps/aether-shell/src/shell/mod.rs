//! The desktop itself: taskbar, Start, panels, notch, widgets, Alt+Tab. One thread draws all of it (the message loop is in `core_c4b`).
//! Shared standalone-safe surface modules live in `aether_shell_rt` (Layer 1) and are re-exported here.
pub use aether_shell_core::{cal_oauth, qs_link, qs_ops};
pub use aether_shell_rt::{
    away,
    base_prelude, calendar_sync, core_c1, hooks, island_host, lyrics,
    media_worker, mica_base, monitors, nightlight, notch, notifications, pill_state, popups,
    shell_downloads as downloads, shell_gfx_base, standalone, starting, state, sys_metrics,
    theme_fade, widgets,
};

pub mod prelude;
pub mod core_c2;
pub mod core_c3;
pub mod core_c3b;
pub mod core_c4;
pub mod core_c4b;
mod jumptasks;
pub mod start;
pub mod start_draw;
pub mod start_ctx;
pub mod hotkeys;
pub mod shell_mode;
pub mod run_mode;
pub mod elevate;
pub(crate) use aether_shell_core::foreign_menu;
pub mod other_windows;
pub mod app_watch;
pub mod filesearch;
pub mod icon_worker;
pub mod barhide;
pub mod mirror;
pub mod menu;
pub mod open;
pub mod toast;
pub mod settings_reload;
pub mod startup;
pub mod shell_key;
pub mod foreground;
pub mod keyboard_hook;
pub mod stuck_dialogs;
pub mod window_events;

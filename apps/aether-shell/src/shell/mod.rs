//! The desktop itself: taskbar, Start, panels, notch, widgets, Alt+Tab. One thread draws all of it (it starts in `run`, messages arrive in `messages`).
//! Shared standalone-safe surface modules live in `aether_shell_rt` (Layer 1) and are re-exported here.
#![deny(dead_code, unused_imports, unused_variables)]

pub use aether_shell_core::{cal_oauth, qs_link, qs_ops};
pub use aether_shell_rt::{
    away,
    base_prelude, calendar_sync, core_c1, hooks, island_host, lyrics,
    media_worker, mica_base, monitors, nightlight, notch, notifications, pill_state, popups,
    shell_downloads as downloads, shell_gfx_base, standalone, starting, state, sys_metrics,
    theme_fade, widgets,
};

pub mod prelude;
pub mod shell_mode;
pub mod elevate;
pub(crate) use aether_shell_core::foreign_menu;
pub mod other_windows;
pub mod icon_worker;
pub mod menu;
pub mod open;
pub mod toast;
pub mod settings_reload;
pub mod shell_key;
pub mod foreground;
pub mod keyboard_hook;
pub mod stuck_dialogs;
pub mod window_events;
pub mod points;
pub mod calls;
pub mod command_line;
pub mod crash;
pub mod messages;
pub mod own_windows;
pub mod run;
pub mod settings_helper;
pub mod shell_hook;
pub mod start_key;
pub mod system_changes;
pub mod timers;
pub mod volume_keys;

//! The desktop itself: taskbar, Start, panels, notch, widgets, Alt+Tab. One thread draws all of it (it starts in `run`, messages arrive in `messages`).
//! Shared standalone-safe surface modules live in `aether_shell_rt` (Layer 1) and are re-exported here.
#![deny(dead_code, unused_imports, unused_variables)]

pub use aether_shell_core::{qs_link, qs_ops};
pub use aether_shell_core::agenda::cal_oauth;
pub use aether_shell_rt::{
    away, calendar_sync, hooks, island_host, lyrics, media_worker, monitors, nightlight, notch, notifications, popups, shell_downloads as downloads, standalone, starting, sys_metrics, theme_fade, widgets,
};

pub mod shell_mode;
pub mod elevate;
pub(crate) use aether_shell_core::links::foreign_menu;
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

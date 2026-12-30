//! Layer 1 (`aether-shell-core`): pure shell snapshot types, DPI/monitor geometry, shell IPC,
//! Windows system policy/services, headless RPC bridge, and deterministic `AetherEvent` dispatcher.
//!
//! Strictly contains ZERO global `SyncCell` shell-UI state, ZERO Taskbar/Start/QS UI, and ZERO `aether-ui`
//! dependency so standalone surfaces and detached app clusters can depend on it cleanly.

#![allow(dead_code, unused_imports, unused_variables, non_snake_case, non_upper_case_globals)]
// Extracted legacy shell modules retain strict correctness, suspicious, and perf checks under `-D warnings`.
#![allow(clippy::style, clippy::complexity, clippy::missing_const_for_thread_local)]

pub(crate) use aether_core::{app_frame, ini, lang, log, reg, sync, wide};
pub(crate) use aether_core::{w12_lazy, w12_lazy_void};
pub(crate) use aether_schema::{themepack, why, widget_logic};

pub mod addon_sandbox;
pub mod addon_store;
pub mod addons;
pub mod agent_json;
pub mod agent_link;
pub mod app_icons;
pub mod apps;
pub mod apps_triggers;
pub mod audio_outputs;
pub mod battery;
pub mod cal_oauth;
pub mod calc_engine;
pub mod calc_fx;
pub mod cleanup_scan;
pub mod cleanup_walk;
pub mod diag_bundle;
pub mod events;
pub mod explorer_takeover;
pub mod file_locks;
pub mod file_ops;
pub mod focus;
pub mod foreign_menu;
pub mod form;
pub mod fx_model;
pub mod gamebar;
pub mod guide;
pub mod handlers;
pub mod icon_convert;
pub mod img;
pub mod logon_task;
pub mod media_engine;
pub mod media_meta;
pub mod menu_link;
pub mod notif_db;
pub mod personal_cfg;
pub mod picfile;
pub mod picker_watch;
pub mod places;
pub mod printers;
pub mod qr;
pub mod qs_link;
pub mod qs_ops;
pub mod query;
pub mod rpc;
pub mod screen_tint;
pub mod search;
pub mod secret;
pub mod shell_ipc;
pub mod terminal_shell;
pub mod to_windows;
pub mod tones;
pub mod uwp_cleanup;
pub mod wall_library;
pub mod watch;
pub mod wifi;
pub mod win_components;
pub mod win_widgets_policy;

/// Registry value set by `aethersetup.exe` so `aetherboot.exe` hands off cleanly to a freshly installed shell.
pub const NEW_VERSION: &str = "NewVersion";

/// Stateless snapshot of active media playback (populated by `aether-sensors`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MediaSnap {
    pub title: String,
    pub artist: String,
    pub app_id: String,
    pub playing: bool,
    pub position_ms: u64,
    pub duration_ms: u64,
}

/// Stateless snapshot of system battery / power state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PowerSnap {
    pub has_battery: bool,
    pub on_ac: bool,
    pub battery_saver: bool,
    pub percent: u8,
}

/// Stateless snapshot of local wall-clock time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ClockSnap {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub weekday: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

/// Stateless snapshot of network connectivity.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NetSnap {
    pub online: bool,
    pub wifi: bool,
    pub ssid: String,
    pub signal_pct: u8,
}

/// Pure rectangle in screen pixels for monitor/work-area placement math.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MonitorRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl MonitorRect {
    #[inline]
    pub const fn width(self) -> i32 {
        self.right - self.left
    }

    #[inline]
    pub const fn height(self) -> i32 {
        self.bottom - self.top
    }

    /// Clamp a child window rectangle `(w, h)` so it stays completely inside `self`.
    pub fn clamp_rect(self, x: i32, y: i32, w: i32, h: i32) -> (i32, i32) {
        let max_x = (self.right - w).max(self.left);
        let max_y = (self.bottom - h).max(self.top);
        (x.clamp(self.left, max_x), y.clamp(self.top, max_y))
    }
}

/// Convert DPI (`96`, `120`, `144`, `192`, ...) into scale factor (`1.0`, `1.25`, `1.5`, `2.0`).
#[inline]
pub fn dpi_scale(dpi: u32) -> f32 {
    (dpi.max(96) as f32) / 96.0
}

#[inline]
pub fn dip_to_px(dip: f32, dpi: u32) -> i32 {
    (dip * dpi_scale(dpi)).round() as i32
}

#[inline]
pub fn px_to_dip(px: i32, dpi: u32) -> f32 {
    (px as f32) / dpi_scale(dpi)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn monitor_clamp_handles_tiny_and_normal_bounds() {
        let m = MonitorRect { left: 0, top: 0, right: 1920, bottom: 1080 };
        assert_eq!(m.clamp_rect(1800, 1000, 400, 300), (1520, 780));
        assert_eq!(m.clamp_rect(-50, -20, 400, 300), (0, 0));
        let tiny = MonitorRect { left: 0, top: 0, right: 100, bottom: 80 };
        assert_eq!(tiny.clamp_rect(20, 20, 400, 300), (0, 0));
    }
}

//! Layer 1 (`aether-shell-core`): pure shell snapshot types, DPI/monitor geometry, shell IPC,
//! Windows system policy/services, and the headless RPC bridge.
//!
//! Strictly contains ZERO global `SyncCell` shell-UI state, ZERO Taskbar/Start/QS UI, and ZERO `aether-ui`
//! dependency so standalone surfaces and detached app clusters can depend on it cleanly.

#![deny(dead_code, unused_imports, unused_variables)]
// Extracted legacy shell modules retain strict correctness, suspicious, and perf checks under `-D warnings`.
#![allow(clippy::style, clippy::complexity, clippy::missing_const_for_thread_local)]

pub(crate) use aether_core::{app_frame, ini, lang, log, reg, sync, wide};
pub(crate) use aether_core::{w12_lazy, w12_lazy_void};
pub(crate) use aether_schema::{themepack, why, widget_logic};

pub mod addons;
pub mod agenda;
pub mod calc;
pub mod devices;
pub mod files;
pub mod focus;
pub mod form;
pub mod guide;
pub mod links;
pub mod media;
pub mod personal_cfg;
pub mod places;
pub mod programs;
pub mod qs_link;
pub mod qs_ops;
pub mod quick;
pub mod search;
pub mod takeover;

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

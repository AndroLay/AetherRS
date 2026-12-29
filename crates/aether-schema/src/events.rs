//! Canonical v3.1 `AetherEvent` domain events shared across shell and standalone surfaces.
//!
//! All handlers receiving an `AetherEvent` MUST execute synchronously, non-blockingly, and without
//! heavy disk/network I/O on the UI thread (dispatching via `aether_shell_core::events::dispatch`).

/// Core lifecycle and system-state events routed synchronously through the AetherRS dispatcher.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AetherEvent {
    /// `settings.ini` was written and broadcast (`AetherRS.SettingsChanged`).
    SettingsChanged,
    /// Dark/light theme, wallpaper accent, or DWM colorization changed.
    ThemeChanged { dark: bool, accent_rgb: u32 },
    /// Monitor geometry, count, or DPI scale changed (`WM_DISPLAYCHANGE` / `WM_DPICHANGED`).
    DisplayChanged { dpi: u32, monitors: u32 },
    /// AC/battery state, battery saver, or resume-from-sleep changed (`WM_POWERBROADCAST`).
    PowerStateChanged { on_ac: bool, battery_saver: bool, percent: u8 },
    /// Foreground window or focus-session state changed (`EVENT_SYSTEM_FOREGROUND`).
    FocusChanged { hwnd: isize, fullscreen: bool },
    /// A new notification or live-activity alert arrived.
    NotifArrived { app: String, title: String },
    /// Shell or standalone surface window lifecycle transition (created, minimized, restored, closing).
    WindowLifecycle { surface: &'static str, visible: bool, minimized: bool },
}

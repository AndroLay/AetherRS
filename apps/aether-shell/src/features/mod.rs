//! The parts of the desktop, one folder each. A folder keeps its state to itself; the others call its functions.
//! How a feature is built: `docs/decisions/0001-features-in-the-shell.md`.
#![deny(dead_code, unused_imports, unused_variables)]

pub mod altdrag;
pub mod bar_place;
pub mod calendar;
pub mod capture;
pub mod clipboard;
pub mod crash_watch;
pub mod desktop;
pub mod diagnosis;
pub mod dock;
pub mod emoji;
pub mod explorer_bar;
pub mod game;
pub mod glass;
pub mod kbd;
pub mod look;
pub mod nectarlink;
pub mod net_watch;
pub mod panel;
pub mod panel_area;
pub mod personal;
pub mod power;
pub mod printers;
pub mod quick_settings;
pub mod quiet;
pub mod snap;
pub mod start;
pub mod switcher;
pub mod taskbar_preview;
pub mod tray;
pub mod usb;
pub mod wallpaper;
pub mod wifi;
pub mod windows_compat;
pub mod winx;

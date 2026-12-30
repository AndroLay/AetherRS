//! The parts of the desktop, one folder each. A folder keeps its state to itself; the others call its functions.
//! How a feature is built: `docs/decisions/0001-features-in-the-shell.md`.
#![deny(dead_code, unused_imports, unused_variables)]

pub mod calendar;
pub mod clipboard;
pub mod panel;
pub mod panel_area;
pub mod power;
pub mod quick_settings;
pub mod taskbar_preview;
pub mod tray;
pub mod wifi;

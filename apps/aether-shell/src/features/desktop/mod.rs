//! The desktop of shell mode: the window behind everything, its icons, and its menu.
//!
//! The icons behave like Explorer's: multiple selection (Ctrl, Shift, selection box), keyboard (Enter, Delete, F2, F5, arrows,
//! Ctrl+A/C/X/V, Alt+Enter, menu key), renaming in place, dragging out and dropping. They stay where they are put.

pub mod commands;
mod drag;
pub mod draw;
pub mod icons;
pub mod input;
mod items;
pub mod layer;
pub mod menu;
pub mod minimized;
mod rename;
mod selection;
pub mod slots;
mod state;
pub mod window;

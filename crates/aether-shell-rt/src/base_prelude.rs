//! Lean prelude for standalone-reachable shell modules (`core_c1`, `popups`, `barhide`,
//! `theme_fade`, `notch`, `widgets`).
//!
//! Deliberately excludes full-shell modules (`core_c2`, `core_c3`, `core_c3b`, `core_c4`,
//! `core_c4b`, `start`, `start_draw`, `flyout`, `qs`, `hotkeys`, `snap`, `winx`, `overlay`,
//! `tasks_ui`, `panel`, `calendar`, `filesearch`, `usb`, `nl_ui`, `diag_ui`, `stophosts_ui`,
//! and cross-imports between `notch` and `widgets`). Any reverse call back to the full shell
//! must go through `super::hooks::*`, guaranteeing compiler-enforced DAG separation so
//! `aetherisland.exe` and `aetherwidgets.exe` never link full desktop code.

pub use std::cell::{Cell, RefCell};

pub use crate::log::log;
pub use crate::reg;
pub use crate::sync::SyncCell;
pub use crate::wide::*;

// Pure logic helpers (zero Win32 GUI coupling).
pub use crate::cal_logic::*;
pub use crate::diag::*;
pub use crate::dock_logic::*;
pub use crate::gesture_logic::*;
pub use crate::lazy::*;
pub use crate::nl_json::*;
pub use crate::query::*;
pub use crate::search::*;
pub use crate::start_lists::*;
pub use crate::stophosts::*;
pub use crate::tasks_logic::*;
pub use crate::ui_logic::*;
pub use crate::vdfile::*;

// Strictly base shell modules ONLY.
pub use super::core_c1::*;
pub use super::mica_base::*;
pub use super::pill_state::{items_ensure, layer_present, pills_ensure, Item, PanHitRec, Pill, ITEMS, PILLS, WG_PILL};
pub use super::shell_gfx_base::*;
pub use super::state::*;
pub use super::sys_metrics::*;

// Common Windows types.
pub use windows::core::{h, w, IInspectable, IUnknown, Interface, BOOL, GUID, HRESULT, HSTRING, PCWSTR, PWSTR};
pub use windows::Win32::Foundation::*;
pub use windows::Win32::Graphics::Direct2D::Common::*;
pub use windows::Win32::Graphics::Direct2D::*;
pub use windows::Win32::Graphics::DirectWrite::*;
pub use windows::Win32::Graphics::Gdi::*;
pub use windows::Win32::UI::Input::KeyboardAndMouse::*;
pub use windows::Win32::UI::WindowsAndMessaging::*;
pub use windows_numerics::{Matrix3x2, Vector2};

//! `use super::prelude::*;` gives access to every `pub` item of the shell's modules and to the common Windows types.
//! When two modules have the same name, using it is an error ("ambiguous"): write the full path or import it
//! explicitly.

pub use std::cell::{Cell, RefCell};

pub use crate::log::log;
pub use crate::reg;
pub use crate::sync::SyncCell;
pub use crate::wide::*;

// Plain logic without Win32.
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

// The shell's modules.
pub use super::state::*;
pub use super::sys_metrics::*;
pub use super::shell_gfx_base::*;
pub use super::core_c1::*;
pub use super::core_c2::*;
pub use super::core_c3::*;
pub use super::core_c3b::*;
pub use super::core_c4::*;
pub use super::core_c4b::*;
pub use super::notch::*;
pub use super::start::*;
pub use super::start_draw::*;
pub use super::flyout::*;
pub use super::qs::*;
pub use super::hotkeys::*;
pub use super::snap::*;
pub use super::winx::*;
pub use super::overlay::*;
pub use super::tasks_ui::*;
pub use crate::features::panel::{pan_keys, pan_uri, panel_close, panel_open, panel_resize_current, panel_sub_anim_kick, panel_toggle};
pub use crate::features::panel_area::{pan_down, pan_hit, pan_hit_at, pan_hover};
pub use super::widgets::*;
pub use super::calendar::*;
pub use super::gesture_ui::*;
pub use super::filesearch::*;
pub use super::usb::*;
pub use super::nl_ui::*;
pub use super::diag_ui::*;
pub use super::stophosts_ui::*;

// Common Windows types. Modules may still import others themselves.
pub use windows_numerics::{Matrix3x2, Vector2};
pub use windows::core::{h, w, IInspectable, IUnknown, Interface, BOOL, GUID, HRESULT, HSTRING, PCWSTR, PWSTR};
pub use windows::Win32::Foundation::*;
pub use windows::Win32::Graphics::Direct2D::Common::*;
pub use windows::Win32::Graphics::Direct2D::*;
pub use windows::Win32::Graphics::DirectWrite::*;
pub use windows::Win32::Graphics::Gdi::*;
pub use windows::Win32::UI::Input::KeyboardAndMouse::*;
pub use windows::Win32::UI::WindowsAndMessaging::*;

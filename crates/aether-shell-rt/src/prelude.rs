//! What nearly every file of the shell needs: cells, the log, the registry, wide text, and the common Windows types.
//! Nothing of the shell itself is here, so the `use` lines of a file show which parts it depends on.

pub use std::cell::{Cell, RefCell};

pub use crate::log::log;
pub use crate::reg;
pub use crate::sync::SyncCell;
pub use crate::wide::*;

pub use windows::core::{h, w, IInspectable, IUnknown, Interface, BOOL, GUID, HRESULT, HSTRING, PCWSTR, PWSTR};
pub use windows::Win32::Foundation::*;
pub use windows::Win32::Graphics::Direct2D::Common::*;
pub use windows::Win32::Graphics::Direct2D::*;
pub use windows::Win32::Graphics::DirectWrite::*;
pub use windows::Win32::Graphics::Gdi::*;
pub use windows::Win32::UI::Input::KeyboardAndMouse::*;
pub use windows::Win32::UI::WindowsAndMessaging::*;
pub use windows_numerics::{Matrix3x2, Vector2};

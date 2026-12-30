//! What Windows is asked to do for every program here.

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::HWND;

use crate::wide::{pcw, to_wide_z};

/// Opens a file, a folder, an address, or a page of Windows Settings.
pub(crate) fn open(target: &str) {
    let f = to_wide_z(target);
    // SAFETY: NUL-terminated strings live for the duration of the call.
    unsafe {
        let _ = windows::Win32::UI::Shell::ShellExecuteW(
            None::<HWND>,
            w!("open"),
            pcw(&f),
            PCWSTR::null(),
            PCWSTR::null(),
            windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL,
        );
    }
}

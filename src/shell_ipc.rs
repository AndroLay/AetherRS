//! Requests from other AetherRS programs (Settings, File Explorer, Task Manager, `aethershell --open`) to the
//! running shell. In full shell mode only the shell can open Windows (UWP) apps such as Settings or Camera
//! (through its UWP host), so other programs hand such targets to it instead of calling ShellExecute.

use std::ffi::c_void;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, FindWindowW, SendMessageTimeoutW, HWND_MESSAGE, SMTO_ABORTIFHUNG, WM_COPYDATA,
};

use crate::wide::to_wide_z;

/// COPYDATASTRUCT.dwData of an "open this target" request ("AEOP"). Data: UTF-16 target, NUL-terminated.
pub const OPEN_TAG: usize = 0x4145_4F50;

/// The shell's message window ("AetherRSShellMsg"), if the shell runs.
pub fn shell_msg_window() -> Option<HWND> {
    // SAFETY: only looks up windows by class name.
    unsafe {
        let h = FindWindowW(w!("AetherRSShellMsg"), PCWSTR::null()).unwrap_or_default();
        if !h.0.is_null() {
            return Some(h);
        }
        let h = FindWindowExW(Some(HWND_MESSAGE), None, w!("AetherRSShellMsg"), PCWSTR::null()).unwrap_or_default();
        (!h.0.is_null()).then_some(h)
    }
}

/// Ask the running shell to open `target` the way Start does. true = the shell took the request.
pub fn ask_shell_open(target: &str) -> bool {
    let Some(w) = shell_msg_window() else {
        return false;
    };
    let data = to_wide_z(target);
    let cds = COPYDATASTRUCT {
        dwData: OPEN_TAG,
        cbData: (data.len() * 2) as u32,
        lpData: data.as_ptr() as *mut c_void,
    };
    let mut r: usize = 0;
    // SAFETY: cds and data live for the synchronous call; the receiver copies the string.
    let sent = unsafe {
        SendMessageTimeoutW(
            w,
            WM_COPYDATA,
            WPARAM(0),
            LPARAM(&cds as *const COPYDATASTRUCT as isize),
            SMTO_ABORTIFHUNG,
            5000,
            Some(&mut r),
        )
    };
    sent.0 != 0 && r == 1
}

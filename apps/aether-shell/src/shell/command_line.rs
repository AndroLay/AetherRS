//! What `aethershell.exe` can be asked on the command line while another one is running.

use windows::Win32::System::Threading::Sleep;
use aether_shell_rt::bar::{MODE_CLASSIC, MODE_DOCK, MODE_SEGMENTED};
use aether_shell_rt::ids::{WM_PEEK, WM_SETMODE, WM_W12_DIAG};
use aether_shell_rt::prelude::*;
use crate::diag::w12_diag_parse_cmd;

/// The message window of an AetherRS that is already running; null when there is none.
pub fn find_msg_window() -> HWND {
    unsafe { FindWindowW(w!("AetherRSShellMsg"), PCWSTR::null()) }.unwrap_or(HWND(std::ptr::null_mut()))
}

/// `Ok` = this instance goes on, with its command line and the mode asked for (-1: none). `Err` = the command was for a
/// running instance, or was wrong: end with this exit code.
pub(super) fn read() -> Result<(String, i32), i32> {
    // The arguments are joined with spaces; the original quotes are not kept.
    let cmd_str: String = std::env::args_os()
        .skip(1)
        .map(|a| a.to_string_lossy().into_owned())
        .collect::<Vec<String>>()
        .join(" ");
    let cmd_w = to_wide_z(&cmd_str);
    let has = |flag: &str| cmd_str.contains(flag);

    // --mode segmented|dock|classic changes the mode of the running instance.
    let mut cmd_mode: i32 = -1;
    if has("--mode") {
        cmd_mode = if has("dock") {
            MODE_DOCK
        } else if has("classic") {
            MODE_CLASSIC
        } else if has("split") {
            aether_shell_rt::bar::MODE_SPLIT
        } else {
            MODE_SEGMENTED
        };
        let w = find_msg_window();
        if !w.0.is_null() {
            let _ = unsafe { PostMessageW(Some(w), WM_SETMODE, WPARAM(cmd_mode as usize), LPARAM(0)) };
            return Err(0);
        }
    }
    // --open <target>: the running shell opens target the way Start does (in shell mode, Windows apps open
    // through the UWP host). Exit code 0 = handed over, 1 = the shell is not running.
    if let Some(i) = cmd_str.find("--open ") {
        let target = cmd_str[i + 7..].trim().trim_matches('"').to_string();
        return Err(if aether_shell_core::links::shell_ipc::ask_shell_open(&target) { 0 } else { 1 });
    }
    // --peek.
    if has("--peek") {
        let w = find_msg_window();
        if !w.0.is_null() {
            let _ = unsafe { PostMessageW(Some(w), WM_PEEK, WPARAM(0), LPARAM(0)) };
        }
        return Err(0);
    }
    // --exit waits until the message window is gone (at most 50 x 100 ms).
    if has("--exit") {
        let w = find_msg_window();
        if !w.0.is_null() {
            let _ = unsafe { PostMessageW(Some(w), WM_CLOSE, WPARAM(0), LPARAM(0)) };
            for _ in 0..50 {
                if !unsafe { IsWindow(Some(w)) }.as_bool() {
                    break;
                }
                unsafe { Sleep(100) };
            }
        }
        return Err(0);
    }
    // --diag-cycle. Exit code: 0 sent; 1 no shell is running; 2 invalid arguments.
    {
        let (mut dc, mut dn) = (0i32, 0i32);
        let parsed = w12_diag_parse_cmd(Some(&cmd_w[..]), &mut dc, &mut dn);
        if parsed < 0 {
            return Err(2);
        }
        if parsed > 0 {
            let w = find_msg_window();
            if w.0.is_null() {
                return Err(1);
            }
            let _ = unsafe {
                PostMessageW(Some(w), WM_W12_DIAG, WPARAM(dc as isize as usize), LPARAM(dn as isize))
            };
            return Err(0);
        }
    }
    Ok((cmd_str, cmd_mode))
}

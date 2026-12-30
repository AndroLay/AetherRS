//! What a shortcut or a screen corner can do.

use windows::Win32::Foundation::HWND;
use aether_shell_core::personal_cfg::shortcuts_get;
use aether_shell_rt::prefs::{ini_int, ini_string};
use aether_shell_rt::prelude::*;
use crate::features::snap::tiling;

pub(super) fn run(action: &str) {
    match action {
        "large" | "float" if tiling::tiling_on() => {
            // SAFETY: no parameters.
            let h = unsafe { GetForegroundWindow() };
            if action == "large" {
                tiling::to_first(h);
            } else {
                tiling::toggle_out(h);
            }
            tiling::tile_after(20);
        }
        "large" | "float" => {}
        "ontop" => {
            // SAFETY: no parameters.
            let h = unsafe { GetForegroundWindow() };
            set_on_top(&[h], !is_on_top(h));
        }
        "edit" => crate::shell::widgets::wg_toggle_edit_mode(),
        "nextback" => {
            let video = ini_int("livewall", "on", 0) == 1 && ini_string("livewall", "what", "", 16) == "video";
            if video && aether_shell_core::media::wall_library::next_video().is_some() {
                crate::features::wallpaper::live::sync();
            } else {
                crate::features::wallpaper::slideshow::slideshow_next();
            }
        }
        "nextspace" => crate::features::personal::workspaces::switch_workspace_async(None),
        "settings" => {
            crate::shell::open::open_aether_settings(None);
        }
        "lock" => {
            // SAFETY: no parameters.
            let _ = unsafe { windows::Win32::System::Shutdown::LockWorkStation() };
        }
        a if a.starts_with("app") => {
            let path = shortcuts_get(&format!("{a}path"));
            if !path.trim().is_empty() {
                crate::shell::open::shell_open(path.trim());
            }
        }
        a => crate::features::hotkeys::action_run(a),
    }
}

pub fn is_on_top(h: HWND) -> bool {
    // SAFETY: a plain question about a window.
    unsafe { GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0 }
}

/// Keep windows above all others, or let them go back between them.
pub fn set_on_top(all: &[HWND], on: bool) {
    let mut ok = false;
    for &h in all {
        let mut pid = 0;
        // SAFETY: only windows of other programs; one that is gone or runs as administrator makes the call fail.
        unsafe {
            GetWindowThreadProcessId(h, Some(&mut pid));
            if pid == 0 || pid == windows::Win32::System::Threading::GetCurrentProcessId() {
                continue;
            }
            let after = if on { HWND_TOPMOST } else { HWND_NOTOPMOST };
            ok |= SetWindowPos(h, Some(after), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE).is_ok();
        }
    }
    let (text, sign) = match (ok, on) {
        (true, true) => ("This window stays on top", 0xE718),
        (true, false) => ("This window no longer stays on top", 0xE77A),
        _ => ("Windows does not allow this for this window", 0xE783),
    };
    crate::shell::toast::hk_toast(text, sign);
}

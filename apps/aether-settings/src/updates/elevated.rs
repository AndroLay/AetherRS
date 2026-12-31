//! One update with administrator rights: a copy of this program does it and reports line by line to the window.

use std::sync::Mutex;

use windows::Win32::Foundation::HWND;

use aether_core::proc::{ElevatedResult, run_elevated};
use crate::updates::kinds::{AppUpdate, Step, Work};
use crate::updates::{fetch, kinds};
use crate::updates::state::{window, with};
use crate::updates::windows_update::SEP;

/// WM_COPYDATA id of an elevated app-update status line from `--install-app-updates`.
pub const COPY_APP_PROGRESS: usize = 0x4155_5045;
/// Elevated helper command line for per-machine / admin-required app updates:
/// `--install-app-updates <hwnd> <id> <winget|msstore> [scope]`
pub const ARG_INSTALL_APP: &str = "--install-app-updates";

/// Build the sanitized command line for `--install-app-updates`. Returns `None` if `id` is not a safe package id.
pub fn format_elevated_app_args(window: isize, id: &str, store: bool, scope: &str) -> Option<String> {
    if !fetch::plain(id) {
        return None;
    }
    let src = if store { "msstore" } else { "winget" };
    let sc = match scope {
        "machine" | "user" => scope,
        _ => "any",
    };
    Some(format!("{ARG_INSTALL_APP} {window} {id} {src} {sc}"))
}

/// Last result message reported by an elevated `--install-app-updates` child (keyed by package id).
static ELEVATED_APP_OUT: Mutex<Vec<(String, kinds::Outcome)>> = Mutex::new(Vec::new());

/// Run one app upgrade inside a single UAC-elevated helper (`aethersettings.exe --install-app-updates ...`).
/// Called only when the non-elevated attempt explicitly failed due to missing administrator privileges.
pub(crate) fn run_elevated_app_upgrade(a: &AppUpdate) -> kinds::Outcome {
    let raw = window();
    let Some(args) = format_elevated_app_args(raw, &a.id, a.store, &a.scope) else {
        return Err("Invalid package identifier for elevated update.".into());
    };
    let exe = std::env::current_exe().unwrap_or_default();
    let work_dir = exe.parent().map(std::path::Path::to_path_buf).unwrap_or_else(crate::log::exe_dir);
    ELEVATED_APP_OUT.lock().unwrap_or_else(|e| e.into_inner()).retain(|(k, _)| k != &a.id);
    match run_elevated(HWND(raw as *mut _), &exe, &args, &work_dir, 0) {
        ElevatedResult::Cancelled => Err("Cancelled: administrator permission was not given".into()),
        ElevatedResult::LaunchFailed(err) => {
            Err(format!("Couldn't request administrator permission (0x{err:08X})"))
        }
        ElevatedResult::Exited(code) => {
            let reported = {
                let mut g = ELEVATED_APP_OUT.lock().unwrap_or_else(|e| e.into_inner());
                g.iter().position(|(k, _)| k == &a.id).map(|i| g.remove(i).1)
            };
            match reported {
                Some(Ok(end)) if code == 0 || code == 3010 => Ok(end),
                Some(Err(msg)) => Err(msg),
                _ => kinds::winget_exit_outcome(code),
            }
        }
    }
}

/// Handle a `WM_COPYDATA` (`COPY_APP_PROGRESS`) status line from `--install-app-updates`.
pub fn on_app_progress(line: &str) {
    let mut parts = line.splitn(3, SEP);
    let id = parts.next().unwrap_or("");
    let kind = parts.next().unwrap_or("");
    let text = parts.next().unwrap_or("");
    if id.is_empty() {
        return;
    }
    match kind {
        "w" => {
            with(|s| {
                s.set_step(id, Step::Working(Work { text: text.to_string(), part: None, can_pause: false }));
            });
        }
        "d" => {
            let restart = text == "1";
            let mut g = ELEVATED_APP_OUT.lock().unwrap_or_else(|e| e.into_inner());
            g.retain(|(k, _)| k != id);
            g.push((id.to_string(), Ok(kinds::End::Done { restart })));
        }
        "c" => {
            let mut g = ELEVATED_APP_OUT.lock().unwrap_or_else(|e| e.into_inner());
            g.retain(|(k, _)| k != id);
            g.push((id.to_string(), Err("Cancelled".into())));
        }
        "f" => {
            let mut g = ELEVATED_APP_OUT.lock().unwrap_or_else(|e| e.into_inner());
            g.retain(|(k, _)| k != id);
            g.push((id.to_string(), Err(text.to_string())));
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_plain_name_reaches_the_helper_with_more_rights() {
        let line = |id, scope| format_elevated_app_args(42, id, false, scope);
        assert_eq!(line("Mozilla.Firefox", "user"), Some(format!("{ARG_INSTALL_APP} 42 Mozilla.Firefox winget user")));
        assert!(line("Mozilla.Firefox", "user --force").is_some_and(|l| l.ends_with(" winget any")));
        assert!(format_elevated_app_args(1, "9NBLGGH4NNS1", true, "machine").is_some_and(|l| l.ends_with(" msstore machine")));
        for id in ["", "a b", "a\" --override x", "a&calc"] {
            assert_eq!(line(id, "user"), None, "{id}");
        }
    }
}

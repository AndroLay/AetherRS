//! A click on a notification: brings the program it came from to the front, or starts it.

use windows::core::PWSTR;
use crate::hooks;
use super::defender;
use super::messages::launch_nectarlink;

pub(super) fn exe_stem_of_pid(pid: u32) -> Option<String> {
    let hp = unsafe {
        windows::Win32::System::Threading::OpenProcess(
            windows::Win32::System::Threading::PROCESS_QUERY_LIMITED_INFORMATION,
            false,
            pid,
        )
    }
    .ok()?;
    let mut pbuf = [0u16; 520];
    let mut plen = pbuf.len() as u32;
    let ok = unsafe {
        windows::Win32::System::Threading::QueryFullProcessImageNameW(
            hp,
            windows::Win32::System::Threading::PROCESS_NAME_WIN32,
            PWSTR(pbuf.as_mut_ptr()),
            &mut plen,
        )
    }
    .is_ok();
    let _ = unsafe { windows::Win32::Foundation::CloseHandle(hp) };
    ok.then(|| {
        std::path::Path::new(&String::from_utf16_lossy(&pbuf[..plen as usize]))
            .file_stem()
            .map(|s| s.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default()
    })
}

/// Interactively focus or launch the source application of a notification.
/// Handles NectarLink desktop/tray activation, running Win32/UWP/Electron windows, Windows Security,
/// and `shell:AppsFolder\<aumid>` cleanly — never falling back to broken `ms-actioncenter:`.
pub fn open_notification_app(app: &str, aumid: &str) -> bool {
    open_notification_source(app, aumid, "")
}

/// Returns false when there is no running window and no launch target left,
/// so the caller can tell the user the app is no longer installed.
pub fn open_notification_source(app: &str, aumid: &str, source: &str) -> bool {
    // Windows Security shows its notifications under a name that can't be opened.
    if aumid.eq_ignore_ascii_case(defender::AUMID) {
        hooks::shell_open("ms-settings:windowsdefender");
        return true;
    }
    if aumid == aether_core::pe_info::UPDATE_REMINDER_AUMID {
        let exe = crate::log::exe_dir().join("aethersettings.exe");
        return std::process::Command::new(exe).arg("--page=updates").spawn().is_ok();
    }
    if aumid.starts_with("AetherRS.Printer.") {
        return hooks::printer_click(aumid);
    }
    // Message of a tray icon: the program itself decides what a click does. When it is gone, look for it by name.
    let aumid = match hooks::balloon_click(aumid) {
        Some(true) => return true,
        Some(false) => "",
        None => aumid,
    };
    let is_nl = source.eq_ignore_ascii_case("nectarlink")
        || aumid.to_ascii_lowercase().contains("nectarlink")
        || app.to_ascii_lowercase().contains("nectarlink");
    if is_nl {
        launch_nectarlink();
        return true;
    }

    let app_low = app.trim().to_ascii_lowercase();
    let aumid_low = aumid.to_ascii_lowercase();
    let aumid_token = aumid
        .split(['\\', '/', '!', '_', '.'])
        .filter(|s| {
            s.len() >= 3
                && !s.eq_ignore_ascii_case("microsoft")
                && !s.eq_ignore_ascii_case("windows")
                && !s.eq_ignore_ascii_case("app")
                && !s.eq_ignore_ascii_case("exe")
        })
        .map(|s| s.to_ascii_lowercase())
        .collect::<Vec<_>>();

    // 1. Try focusing an already-running window of the notifying app (instant & works for Win32 + UWP + Electron!).
    if !app_low.is_empty() || !aumid_token.is_empty() {
        use windows::Win32::UI::WindowsAndMessaging::{
            GetTopWindow, GetWindow, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
            ShowWindow, GW_HWNDNEXT, SW_RESTORE,
        };
        let mut h = unsafe { GetTopWindow(None) }.unwrap_or_default();
        let mut guard = 0;
        while !h.0.is_null() && guard < 256 {
            guard += 1;
            if unsafe { IsWindowVisible(h) }.as_bool() && crate::window_identity::is_task_window(h) {
                let mut tbuf = [0u16; 256];
                let tn = unsafe { GetWindowTextW(h, &mut tbuf) }.max(0) as usize;
                let title_low = String::from_utf16_lossy(&tbuf[..tn.min(tbuf.len())]).to_ascii_lowercase();
                let mut pid = 0u32;
                unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
                let exe_low = if pid != 0 { exe_stem_of_pid(pid).unwrap_or_default() } else { String::new() };

                let matched = (!app_low.is_empty()
                    && (title_low.contains(&app_low)
                        || (!exe_low.is_empty() && (exe_low.contains(&app_low) || app_low.contains(&exe_low)))))
                    || aumid_token.iter().any(|tok| {
                        (!exe_low.is_empty() && exe_low.contains(tok)) || title_low.contains(tok)
                    });
                if matched {
                    if unsafe { IsIconic(h) }.as_bool() {
                        let _ = unsafe { ShowWindow(h, SW_RESTORE) };
                    }
                    hooks::activate_window(h);
                    return true;
                }
            }
            h = unsafe { GetWindow(h, GW_HWNDNEXT) }.unwrap_or_default();
        }
    }

    // 2. Special Windows Security toast handler.
    if aumid_low.contains("securitycenter") || aumid_low.contains("defender") || app_low.contains("windows security") {
        hooks::shell_open("windowsdefender:");
        return true;
    }

    // 3. Launch via AppsFolder AUMID if available.
    if !aumid.is_empty() {
        hooks::shell_open(&format!("shell:AppsFolder\\{aumid}"));
        return true;
    }

    // 4. Fallback: try direct launch if app string looks like a path or URI.
    if !app.trim().is_empty() && (app.contains('\\') || app.contains(':')) {
        hooks::shell_open(app.trim());
        return true;
    }
    false
}

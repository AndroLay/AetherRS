//! What `aethersettings.exe` does for the shell, so that the shell needs no package manager or Settings code.

use std::time::Duration;
use windows::Win32::System::SystemInformation::GetTickCount64;
use aether_shell_rt::notch::NtNotif;
use aether_shell_rt::prelude::*;

/// Opens the first-run Setup page once after initial installation without linking `aether_settings::model`.
pub(super) fn open_setup_if_new() {
    if crate::reg::our_dword("SetupPending") == 0 {
        return;
    }
    let _ = std::thread::Builder::new().name("first-setup".into()).stack_size(128 * 1024).spawn(|| {
        std::thread::sleep(Duration::from_secs(4));
        while unsafe { FindWindowW(w!("AetherRSSetup"), PCWSTR::null()) }.is_ok_and(|h| !h.0.is_null()) {
            std::thread::sleep(Duration::from_secs(2));
        }
        if crate::reg::our_dword("SetupPending") != 0 {
            let exe = crate::log::exe_dir().join("aethersettings.exe");
            if exe.is_file() {
                let _ = std::process::Command::new(exe).arg("--page=setup").spawn();
            }
        }
    });
}

/// Runs the daily app-update reminder via `aethersettings.exe --bg-app-updates` so `aethershell.exe`
/// does not link the Windows Package Manager / winget client.
pub(super) fn spawn_bg_app_update_reminder() {
    use std::os::windows::process::CommandExt;
    let _ = std::thread::Builder::new().name("app-reminder".into()).stack_size(192 * 1024).spawn(|| {
        std::thread::sleep(Duration::from_secs(5 * 60));
        loop {
            let enabled = aether_core::ini::IniStore::new()
                .get("updates", "appnotify")
                .and_then(|v| v.trim().parse::<i32>().ok())
                .map(|n| n != 0)
                .unwrap_or(true);
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs());
            let last = crate::reg::get_string(crate::reg::OUR_KEY, "LastAppUpdateCheck")
                .and_then(|s| s.trim().parse::<u64>().ok())
                .unwrap_or(0);
            if enabled && aether_core::pe_info::update_reminder_due(now, last) {
                let exe = crate::log::exe_dir().join("aethersettings.exe");
                if exe.is_file()
                    && std::process::Command::new(exe)
                        .arg("--bg-app-updates")
                        .creation_flags(0x0800_0000)
                        .status()
                        .is_ok()
                {
                    if let Some(raw) = crate::reg::get_string(crate::reg::OUR_KEY, "PendingAppUpdateNotice") {
                        crate::reg::delete_value(crate::reg::OUR_KEY, "PendingAppUpdateNotice");
                        if let Some((title, body)) = raw.split_once('\t') {
                            if !title.is_empty() {
                                super::notifications::push(NtNotif {
                                    app: "Updates".into(),
                                    title: title.into(),
                                    body: body.into(),
                                    aumid: aether_core::pe_info::UPDATE_REMINDER_AUMID.into(),
                                    // SAFETY: only reads the tick counter.
                                    t: unsafe { GetTickCount64() },
                                    ..Default::default()
                                });
                            }
                        }
                    }
                }
            }
            std::thread::sleep(Duration::from_secs(3600));
        }
    });
}

/// Delegates the 12-hour GitHub Releases check to `aethersettings.exe --bg-auto-update` so `aethershell.exe`
/// stays lean and does not link the Settings model or updater client.
pub fn spawn_bg_auto_update() {
    use std::os::windows::process::CommandExt;
    let _ = std::thread::Builder::new().name("bg-upd".into()).stack_size(128 * 1024).spawn(|| {
        std::thread::sleep(std::time::Duration::from_secs(18));
        let enabled = crate::ini::IniStore::new()
            .get("shell", "autoupdate")
            .and_then(|v| v.trim().parse::<i32>().ok())
            .map(|n| n != 0)
            .unwrap_or(true);
        if !enabled {
            return;
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let last = crate::reg::get_string(crate::reg::OUR_KEY, "LastAutoUpdateCheck")
            .and_then(|s| s.trim().parse::<u64>().ok())
            .unwrap_or(0);
        if now.saturating_sub(last) < 12 * 3600 {
            return;
        }
        let exe = crate::log::exe_dir().join("aethersettings.exe");
        if exe.is_file() {
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            let _ = std::process::Command::new(exe)
                .arg("--bg-auto-update")
                .creation_flags(CREATE_NO_WINDOW)
                .spawn();
        }
    });
}

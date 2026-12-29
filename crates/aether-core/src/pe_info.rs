//! Small shared Win32 system utilities lifted out of app modules so `aethershell`, `aetherisland`,
//! `aetherwidgets`, and standalone apps never pull heavy unrelated modules (`updates`, `taskmgr`,
//! `snip`, `clock`, `admin`) just to call a 15-line Windows API helper.

use std::time::Duration;

use windows::core::{w, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, ERROR_SUCCESS, HANDLE};
use windows::Win32::Security::{
    AdjustTokenPrivileges, LookupPrivilegeValueW, LUID_AND_ATTRIBUTES, SE_PRIVILEGE_ENABLED,
    TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY,
};
use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Registry::{
    RegCloseKey, RegGetValueW, RegOpenKeyExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_64KEY,
    RRF_RT_REG_DWORD,
};
use windows::Win32::System::Shutdown::{
    InitiateShutdownW, SHTDN_REASON_FLAG_PLANNED, SHTDN_REASON_MAJOR_OPERATINGSYSTEM,
    SHTDN_REASON_MINOR_UPGRADE, SHUTDOWN_FLAGS, SHUTDOWN_INSTALL_UPDATES, SHUTDOWN_POWEROFF,
    SHUTDOWN_REASON, SHUTDOWN_RESTART,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::Win32::UI::Shell::{FOLDERID_Screenshots, KF_FLAG_CREATE, SHGetKnownFolderPath};

use crate::wide::{pcw, to_wide_z};

/// Notification AUMID marker for update reminders.
pub const UPDATE_REMINDER_AUMID: &str = "aether:updates";

const KEY_REBOOT: &str =
    r"SOFTWARE\Microsoft\Windows\CurrentVersion\WindowsUpdate\Auto Update\RebootRequired";
const KEY_ORCH: &str = r"SOFTWARE\Microsoft\WindowsUpdate\Orchestrator";

/// Read one `StringFileInfo` field (`FileDescription`, `CompanyName`, ...) from a PE file's version resource.
pub fn version_field(path: &str, field: &str) -> Option<String> {
    let p = HSTRING::from(path);
    // SAFETY: local version buffer; `VerQueryValueW` returns a pointer inside `data`.
    unsafe {
        let n = GetFileVersionInfoSizeW(&p, None);
        if n == 0 {
            return None;
        }
        let mut data = vec![0u8; n as usize];
        GetFileVersionInfoW(&p, None, n, data.as_mut_ptr() as _).ok()?;
        let mut tr: *mut u16 = std::ptr::null_mut();
        let mut len = 0u32;
        let lang = if VerQueryValueW(
            data.as_ptr() as _,
            &HSTRING::from(r"\VarFileInfo\Translation"),
            &mut tr as *mut _ as _,
            &mut len,
        )
        .as_bool()
            && len >= 4
        {
            format!("{:04x}{:04x}", *tr, *tr.add(1))
        } else {
            "040904b0".to_string()
        };
        for l in [lang.as_str(), "040904b0", "040904e4"] {
            let q = HSTRING::from(format!(r"\StringFileInfo\{l}\{field}"));
            let mut s: *mut u16 = std::ptr::null_mut();
            if VerQueryValueW(data.as_ptr() as _, PCWSTR(q.as_ptr()), &mut s as *mut _ as _, &mut len)
                .as_bool()
                && len > 1
            {
                let v = String::from_utf16_lossy(std::slice::from_raw_parts(s, len as usize - 1))
                    .trim()
                    .to_string();
                if !v.is_empty() {
                    return Some(v);
                }
            }
        }
        None
    }
}

fn take_cotask_pwstr(p: PWSTR) -> String {
    if p.0.is_null() {
        return String::new();
    }
    // SAFETY: `p` was allocated by `SHGetKnownFolderPath` and is NUL-terminated.
    let s = unsafe { p.to_string().unwrap_or_default() };
    // SAFETY: matches `SHGetKnownFolderPath` allocator.
    unsafe { CoTaskMemFree(Some(p.0 as _)) };
    s
}

/// Resolve the configured screenshot directory (expanding `%VAR%`), falling back to Windows' Screenshots folder.
pub fn screenshot_dir(custom: &str) -> String {
    let custom = custom.trim().trim_matches('"');
    if !custom.is_empty() {
        let mut out = String::new();
        let mut rest = custom;
        while let Some(a) = rest.find('%') {
            let Some(b) = rest[a + 1..].find('%') else { break };
            out.push_str(&rest[..a]);
            let name = &rest[a + 1..a + 1 + b];
            out.push_str(&std::env::var(name).unwrap_or_else(|_| format!("%{name}%")));
            rest = &rest[a + 2 + b..];
        }
        out.push_str(rest);
        return out;
    }
    // SAFETY: returned `PWSTR` is freed immediately by `take_cotask_pwstr`.
    if let Ok(kf) = unsafe { SHGetKnownFolderPath(&FOLDERID_Screenshots, KF_FLAG_CREATE, None) } {
        let d = take_cotask_pwstr(kf);
        if !d.is_empty() {
            return d;
        }
    }
    const USF: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\User Shell Folders";
    const SF: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Shell Folders";
    const SHOTS: &str = "{B7BEDE81-DF94-4682-A7D8-57A52620B86F}";
    crate::reg::get_string(USF, SHOTS)
        .or_else(|| crate::reg::get_string(SF, SHOTS))
        .or_else(|| crate::reg::get_string(USF, "My Pictures").map(|p| format!("{p}\\Screenshots")))
        .or_else(|| std::env::var("USERPROFILE").ok().map(|p| format!("{p}\\Pictures\\Screenshots")))
        .unwrap_or_default()
}

/// Backup folder used when Controlled Folder Access blocks writing to Pictures or OneDrive.
pub fn screenshot_fallback_dir() -> Option<String> {
    std::env::var("LOCALAPPDATA").ok().map(|l| format!("{l}\\AetherRS\\Screenshots"))
}

/// True when a daily app-update check is due (once every 24h; clock rollbacks count as due).
#[inline]
pub fn update_reminder_due(now: u64, last: u64) -> bool {
    now < last || now - last >= 24 * 3600
}

fn hklm_key_exists(path: &str) -> bool {
    let p = to_wide_z(path);
    let mut k = HKEY::default();
    // SAFETY: `p` lives for the call and `k` is closed immediately when opened.
    unsafe {
        let ok = RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            pcw(&p),
            Some(0),
            KEY_READ | KEY_WOW64_64KEY,
            &mut k,
        ) == ERROR_SUCCESS;
        if ok {
            let _ = RegCloseKey(k);
        }
        ok
    }
}

fn hklm_dword(path: &str, name: &str) -> u32 {
    let (p, n) = (to_wide_z(path), to_wide_z(name));
    let (mut v, mut cb) = (0u32, 4u32);
    // SAFETY: `v` is a 4-byte local `u32`.
    let rc = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            pcw(&p),
            pcw(&n),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut v as *mut u32 as _),
            Some(&mut cb),
        )
    };
    if rc == ERROR_SUCCESS { v } else { 0 }
}

/// True when Windows Update has a staged update waiting for restart or shutdown.
pub fn update_reboot_ready() -> bool {
    hklm_key_exists(KEY_REBOOT) || hklm_dword(KEY_ORCH, "ShutdownFlyoutOptions") != 0
}

/// Initiate "Update and restart" / "Update and shut down" using `InitiateShutdownW`.
pub fn update_initiate_shutdown(restart: bool) -> bool {
    let mut tok = HANDLE::default();
    let mut tp = TOKEN_PRIVILEGES { PrivilegeCount: 1, ..Default::default() };
    tp.Privileges[0] = LUID_AND_ATTRIBUTES { Attributes: SE_PRIVILEGE_ENABLED, ..Default::default() };
    // SAFETY: enables `SeShutdownPrivilege` on our own process token and closes the handle.
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut tok).is_ok() {
            if LookupPrivilegeValueW(PCWSTR::null(), w!("SeShutdownPrivilege"), &mut tp.Privileges[0].Luid).is_ok() {
                let _ = AdjustTokenPrivileges(tok, false, Some(&tp), 0, None, None);
            }
            let _ = CloseHandle(tok);
        }
    }
    let flags = SHUTDOWN_FLAGS(
        SHUTDOWN_INSTALL_UPDATES.0
            | if restart { SHUTDOWN_RESTART.0 } else { SHUTDOWN_POWEROFF.0 },
    );
    let reason = SHUTDOWN_REASON(
        SHTDN_REASON_MAJOR_OPERATINGSYSTEM.0
            | SHTDN_REASON_MINOR_UPGRADE.0
            | SHTDN_REASON_FLAG_PLANNED.0,
    );
    // SAFETY: null pointers mean local machine with no custom message.
    let rc = unsafe { InitiateShutdownW(PCWSTR::null(), PCWSTR::null(), 0, flags, reason) };
    if rc != 0 {
        crate::log::log(&format!(
            "update and {}: Windows refused with error {rc}",
            if restart { "restart" } else { "shut down" }
        ));
    }
    rc == 0
}

/// Launch classic Windows Control Panel via `rundll32.exe` without pulling `src/admin/`.
pub fn open_classic_control_panel() -> bool {
    let sys32 = std::env::var("SystemRoot")
        .map(|r| std::path::PathBuf::from(r).join("System32"))
        .unwrap_or_else(|_| std::path::PathBuf::from(r"C:\Windows\System32"));
    let rundll = sys32.join("rundll32.exe");
    std::process::Command::new(rundll)
        .args(["shell32.dll,Control_RunDLL"])
        .spawn()
        .is_ok()
}

/// Start `aetherclock.exe --hidden` once after sign-in if any alarm is enabled in `Clock\state.ini`,
/// without pulling the entire `clock` module into `aethershell.exe` or `aetherisland.exe`.
pub fn wake_clock_alarms_if_any() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let _ = std::thread::Builder::new().name("alarms".into()).spawn(|| {
            std::thread::sleep(Duration::from_secs(20));
            let Some(local) = std::env::var_os("LOCALAPPDATA") else { return };
            let state = std::path::PathBuf::from(local)
                .join("AetherRS")
                .join("Clock")
                .join("state.ini");
            let Ok(text) = std::fs::read_to_string(state) else { return };
            let has_enabled_alarm = text.lines().any(|line| {
                let mut parts = line.split('|');
                parts.next() == Some("A") && parts.nth(2) == Some("1")
            });
            if has_enabled_alarm {
                let exe = crate::log::exe_dir().join("aetherclock.exe");
                if exe.is_file() {
                    let _ = std::process::Command::new(exe).arg("--hidden").spawn();
                }
            }
        });
    });
}

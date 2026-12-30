//! Windows Update and the power menu: when an installed update waits for a restart, Start offers "Update and restart"
//! and "Update and shut down", as the Windows Start menu does.

use crate::log::log;
use crate::wide::{pcw, to_wide_z};
use windows::core::PCWSTR;
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{
    RegCloseKey, RegGetValueW, RegOpenKeyExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_64KEY, RRF_RT_REG_DWORD,
};
use windows::Win32::System::Shutdown::{
    InitiateShutdownW, SHTDN_REASON_FLAG_PLANNED, SHTDN_REASON_MAJOR_OPERATINGSYSTEM, SHTDN_REASON_MINOR_UPGRADE,
    SHUTDOWN_FLAGS, SHUTDOWN_INSTALL_UPDATES, SHUTDOWN_POWEROFF, SHUTDOWN_REASON, SHUTDOWN_RESTART,
};

/// Exists while Windows Update waits for a restart.
const KEY_REBOOT: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\WindowsUpdate\Auto Update\RebootRequired";
/// Windows Update's own note for the power menu: not 0 = offer the update entries.
const KEY_ORCH: &str = r"SOFTWARE\Microsoft\WindowsUpdate\Orchestrator";

fn key_exists(path: &str) -> bool {
    let p = to_wide_z(path);
    let mut k = HKEY::default();
    // SAFETY: p lives for the call; the key is closed.
    unsafe {
        let ok = RegOpenKeyExW(HKEY_LOCAL_MACHINE, pcw(&p), Some(0), KEY_READ | KEY_WOW64_64KEY, &mut k) == ERROR_SUCCESS;
        if ok {
            let _ = RegCloseKey(k);
        }
        ok
    }
}

fn dword(path: &str, name: &str) -> u32 {
    let (p, n) = (to_wide_z(path), to_wide_z(name));
    let (mut v, mut cb) = (0u32, 4u32);
    // SAFETY: v is a u32 of the stated size.
    let rc = unsafe {
        RegGetValueW(HKEY_LOCAL_MACHINE, pcw(&p), pcw(&n), RRF_RT_REG_DWORD, None, Some(&mut v as *mut u32 as _), Some(&mut cb))
    };
    if rc == ERROR_SUCCESS { v } else { 0 }
}

/// An update is ready and only needs a restart or shutdown. Two registry reads; asked when the menu opens.
pub fn ready() -> bool {
    key_exists(KEY_REBOOT) || dword(KEY_ORCH, "ShutdownFlyoutOptions") != 0
}

/// Turn on this process's right to shut the PC down (every user has it, but it starts switched off).
fn allow_shutdown() {
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::Security::{
        AdjustTokenPrivileges, LookupPrivilegeValueW, LUID_AND_ATTRIBUTES, SE_PRIVILEGE_ENABLED, TOKEN_ADJUST_PRIVILEGES,
        TOKEN_PRIVILEGES, TOKEN_QUERY,
    };
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    let mut tok = HANDLE::default();
    let mut tp = TOKEN_PRIVILEGES { PrivilegeCount: 1, ..Default::default() };
    tp.Privileges[0] = LUID_AND_ATTRIBUTES { Attributes: SE_PRIVILEGE_ENABLED, ..Default::default() };
    // SAFETY: our own token; tp lives for the call; the handle is closed.
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut tok).is_ok() {
            if LookupPrivilegeValueW(PCWSTR::null(), windows::core::w!("SeShutdownPrivilege"), &mut tp.Privileges[0].Luid).is_ok() {
                let _ = AdjustTokenPrivileges(tok, false, Some(&tp), 0, None, None);
            }
            let _ = CloseHandle(tok);
        }
    }
}

/// Restart or shut down and let Windows install the update on the way. Programs can still stop it for unsaved work.
/// Never interrupts an active print job. False = refused; the caller uses the ordinary way.
pub fn shut_down(restart: bool) -> bool {
    if aether_shell_core::devices::printers::has_active_print_jobs() {
        log("update restart deferred: active print job in progress");
        return false;
    }
    allow_shutdown();
    let flags = SHUTDOWN_FLAGS(SHUTDOWN_INSTALL_UPDATES.0 | if restart { SHUTDOWN_RESTART.0 } else { SHUTDOWN_POWEROFF.0 });
    let reason = SHUTDOWN_REASON(SHTDN_REASON_MAJOR_OPERATINGSYSTEM.0 | SHTDN_REASON_MINOR_UPGRADE.0 | SHTDN_REASON_FLAG_PLANNED.0);
    // SAFETY: no pointers besides null.
    let rc = unsafe { InitiateShutdownW(PCWSTR::null(), PCWSTR::null(), 0, flags, reason) };
    if rc != 0 {
        log(&format!("update and {}: Windows refused with error {rc}", if restart { "restart" } else { "shut down" }));
    }
    rc == 0
}

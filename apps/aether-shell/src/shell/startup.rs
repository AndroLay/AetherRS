//! Whether AetherRS starts with Windows, and whether it is the shell.

use crate::shell::prelude::*;
use std::ffi::c_void;
use windows::core::BSTR;
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER};
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_BINARY};
use windows::Win32::System::TaskScheduler::ITaskService;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Shell::{SHGetKnownFolderPath, FOLDERID_Startup, KF_FLAG_DEFAULT};

/// CLSID Task Scheduler (`kClsidTaskSched`).
const CLSID_TASK_SCHED: GUID = GUID::from_u128(0x0f87369f_a4e5_4cfc_bd3e_73e6154572dd);

/// The scheduled task "\AetherRS": -1 missing, 0 disabled, 1 enabled.
fn autostart_task() -> i32 {
    let ts: ITaskService = match unsafe {
        CoCreateInstance(&CLSID_TASK_SCHED, None::<&IUnknown>, CLSCTX_INPROC_SERVER)
    } {
        Ok(t) => t,
        Err(_) => return -1,
    };
    let mut r = -1;
    let v = VARIANT::default();
    let root = BSTR::from("\\");
    let name = BSTR::from("AetherRS");
    if unsafe { ts.Connect(&v, &v, &v, &v) }.is_ok() {
        if let Ok(f) = unsafe { ts.GetFolder(&root) } {
            if let Ok(t) = unsafe { f.GetTask(&name) } {
                r = match unsafe { t.Enabled() } {
                    Ok(en) if en.0 != 0 => 1,
                    _ => 0,
                };
            }
        }
    }
    r
}

/// The user's Startup folder.
fn startup_dir() -> Option<String> {
    let p = unsafe { SHGetKnownFolderPath(&FOLDERID_Startup, KF_FLAG_DEFAULT, None) }.ok()?;
    let s = unsafe { from_pcwstr(p.0) };
    unsafe { CoTaskMemFree(Some(p.0 as *const c_void)) };
    Some(s)
}

/// The task is enabled, or the shortcut exists and isn't disabled in StartupApproved.
fn autostart_on() -> bool {
    if autostart_task() == 1 {
        return true;
    }
    let Some(dir) = startup_dir() else {
        return false;
    };
    let lnk = format!("{}\\AetherRS.lnk", dir);
    if !std::path::Path::new(&lnk).exists() {
        return false;
    }
    // StartupApproved: an odd first byte (03) = disabled; no value = enabled
    let mut b = [0u8; 12];
    let mut cb: u32 = b.len() as u32;
    let rc = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\StartupFolder"),
            w!("AetherRS.lnk"),
            RRF_RT_REG_BINARY,
            None,
            Some(b.as_mut_ptr() as *mut c_void),
            Some(&mut cb),
        )
    };
    if rc != ERROR_SUCCESS || cb == 0 {
        return true;
    }
    (b[0] & 1) == 0
}

/// HKCU Winlogon\Shell contains aetherboot.exe. Only reads.
fn shell_mode_configured() -> bool {
    crate::reg::get_string(r"Software\Microsoft\Windows NT\CurrentVersion\Winlogon", "Shell")
        .map(|v| v.to_lowercase().contains("aetherboot.exe"))
        .unwrap_or(false)
}

//! Windows' own banners: turned off per app while ours are shown, and put back as they were.

use windows::core::PWSTR;
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegEnumValueW, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER, KEY_READ,
};

use crate::log::log;
use crate::reg;
use crate::wide::{pcw, to_wide_z};

const NOTIF_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Notifications\Settings";
const BACKUP_KEY: &str = r"Software\AetherRS\BannerBackup";

/// Alarms and calls keep the Windows banner (they must not be missed during full screen).
fn keep_banner(aumid: &str) -> bool {
    let l = aumid.to_ascii_lowercase();
    l.contains("alarms") || l.contains("calling") || l.contains("windows.systemtoast.call")
}

pub(super) fn suppress_banner(aumid: &str) {
    if aumid.is_empty() || keep_banner(aumid) || aumid.contains('\\') {
        return;
    }
    let key = format!(r"{}\{}", NOTIF_KEY, aumid);
    let cur = reg::get_dword(&key, "ShowBanner");
    if cur == Some(0) {
        return;
    }
    if reg::get_dword(BACKUP_KEY, aumid).is_none() {
        let _ = reg::set_dword(BACKUP_KEY, aumid, cur.unwrap_or(2));
    }
    if reg::set_dword(&key, "ShowBanner", 0) {
        log(&format!("notif: Windows banner moved to the notch for {}", aumid));
    }
}

/// The names of the subkeys of HKCU\`path`.
fn subkeys(path: &str) -> Vec<String> {
    let mut out = Vec::new();
    let w = to_wide_z(path);
    let mut k = HKEY::default();
    // SAFETY: k is closed at the end; the name buffer is local.
    unsafe {
        if RegOpenKeyExW(HKEY_CURRENT_USER, pcw(&w), Some(0), KEY_READ, &mut k) != ERROR_SUCCESS {
            return out;
        }
        let mut i = 0u32;
        loop {
            let mut buf = [0u16; 512];
            let mut len = buf.len() as u32;
            let rc = RegEnumKeyExW(k, i, Some(PWSTR(buf.as_mut_ptr())), &mut len, None, None, None, None);
            if rc != ERROR_SUCCESS {
                break;
            }
            out.push(String::from_utf16_lossy(&buf[..len as usize]));
            i += 1;
        }
        let _ = RegCloseKey(k);
    }
    out
}

/// The names of the values in HKCU\`path`.
pub(super) fn values(path: &str) -> Vec<String> {
    let mut out = Vec::new();
    let w = to_wide_z(path);
    let mut k = HKEY::default();
    // SAFETY: k is closed at the end; the name buffer is local.
    unsafe {
        if RegOpenKeyExW(HKEY_CURRENT_USER, pcw(&w), Some(0), KEY_READ, &mut k) != ERROR_SUCCESS {
            return out;
        }
        let mut i = 0u32;
        loop {
            let mut buf = [0u16; 512];
            let mut len = buf.len() as u32;
            let rc = RegEnumValueW(k, i, Some(PWSTR(buf.as_mut_ptr())), &mut len, None, None, None, None);
            if rc != ERROR_SUCCESS {
                break;
            }
            out.push(String::from_utf16_lossy(&buf[..len as usize]));
            i += 1;
        }
        let _ = RegCloseKey(k);
    }
    out
}

/// Turns off the banner of every app known to the notification settings.
pub(super) fn suppress_existing() {
    let keys = subkeys(NOTIF_KEY);
    let mut n = 0;
    for k in keys {
        let key = format!(r"{}\{}", NOTIF_KEY, k);
        if reg::get_dword(&key, "ShowBanner") != Some(0) && !keep_banner(&k) {
            suppress_banner(&k);
            n += 1;
        }
    }
    log(&format!("notif: {} apps moved to the notch", n));
}

/// Restores the original ShowBanner values (called with `notchonly=0`).
pub fn restore_banners() {
    let names = values(BACKUP_KEY);
    if names.is_empty() {
        return;
    }
    let mut n = 0;
    for a in names {
        let key = format!(r"{}\{}", NOTIF_KEY, a);
        match reg::get_dword(BACKUP_KEY, &a) {
            Some(2) => {
                let _ = reg::delete_value(&key, "ShowBanner");
            }
            Some(v) => {
                let _ = reg::set_dword(&key, "ShowBanner", v);
            }
            None => {}
        }
        let _ = reg::delete_value(BACKUP_KEY, &a);
        n += 1;
    }
    log(&format!("notif: Windows banners restored for {} apps", n));
}

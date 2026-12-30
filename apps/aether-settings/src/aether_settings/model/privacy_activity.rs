//! Event-free / on-demand active Microphone & Camera usage inspection (`71-8` / `D5`).
//! Reads official Windows CapabilityAccessManager `ConsentStore` registry keys:
//! an app is actively using the device when `LastUsedTimeStart > 0 && LastUsedTimeStop == 0`.
//! Zero background polling (0% idle CPU).

use aether_core::few::SortFew;
use windows::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ, REG_QWORD,
};

use crate::wide::{from_wide, pcw, to_wide_z};

const CONSENT_BASE: &str = r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MediaActivity {
    pub camera_apps: Vec<String>,
    pub mic_apps: Vec<String>,
}

/// Friendly display name for a ConsentStore subkey (handles `NonPackaged` `#`-delimited paths and AppX PFN).
pub fn friendly_consent_name(raw_key: &str) -> String {
    let trimmed = raw_key.trim();
    if trimmed.contains('#') {
        // NonPackaged keys encode paths with `#`, e.g. `C:#Program Files#App#app.exe`
        let last = trimmed.rsplit('#').next().unwrap_or(trimmed);
        return last.strip_suffix(".exe").or_else(|| last.strip_suffix(".EXE")).unwrap_or(last).to_string();
    }
    // Packaged AppX key: `Publisher.AppName_12345abcde` -> `Publisher.AppName`
    trimmed.split('_').next().unwrap_or(trimmed).to_string()
}

/// Inspect active camera and microphone applications from Windows ConsentStore.
pub fn query_active_media() -> MediaActivity {
    MediaActivity {
        camera_apps: scan_device("webcam"),
        mic_apps: scan_device("microphone"),
    }
}

/// Concise human-readable status summary for Settings > Privacy & Security.
pub fn format_activity_summary(a: &MediaActivity) -> String {
    let cam = if a.camera_apps.is_empty() {
        "Camera: idle".to_string()
    } else {
        format!("Camera in use: {}", a.camera_apps.join(", "))
    };
    let mic = if a.mic_apps.is_empty() {
        "Microphone: idle".to_string()
    } else {
        format!("Microphone in use: {}", a.mic_apps.join(", "))
    };
    format!("{cam} \u{00B7} {mic}")
}

fn scan_device(kind: &str) -> Vec<String> {
    let mut out = Vec::new();
    let base = format!(r"{CONSENT_BASE}\{kind}");
    scan_key(&base, &mut out);
    scan_key(&format!(r"{base}\NonPackaged"), &mut out);
    out.sort_few();
    out.dedup();
    out
}

fn scan_key(subkey: &str, out: &mut Vec<String>) {
    let sub_w = to_wide_z(subkey);
    let mut hkey = HKEY::default();
    // SAFETY: read-only HKCU registry enumeration; handles closed before returning.
    if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, pcw(&sub_w), Some(0), KEY_READ, &mut hkey) }.is_err() {
        return;
    }
    let mut idx = 0u32;
    let mut name_buf = [0u16; 512];
    loop {
        let mut len = name_buf.len() as u32;
        let rc = unsafe {
            RegEnumKeyExW(hkey, idx, Some(windows::core::PWSTR(name_buf.as_mut_ptr())), &mut len, None, None, None, None)
        };
        if rc.is_err() {
            break;
        }
        idx += 1;
        let name = from_wide(&name_buf[..len as usize]);
        if name.eq_ignore_ascii_case("NonPackaged") {
            continue;
        }
        let child_w = to_wide_z(&name);
        let mut child = HKEY::default();
        if unsafe { RegOpenKeyExW(hkey, pcw(&child_w), Some(0), KEY_READ, &mut child) }.is_ok() {
            let start = read_qword(child, "LastUsedTimeStart").unwrap_or(0);
            let stop = read_qword(child, "LastUsedTimeStop").unwrap_or(0);
            unsafe { let _ = RegCloseKey(child); }
            if start > 0 && stop == 0 {
                out.push(friendly_consent_name(&name));
            }
        }
    }
    unsafe { let _ = RegCloseKey(hkey); }
}

fn read_qword(hkey: HKEY, value: &str) -> Option<u64> {
    let vw = to_wide_z(value);
    let mut kind = windows::Win32::System::Registry::REG_VALUE_TYPE(0);
    let mut data = 0u64;
    let mut cb = std::mem::size_of::<u64>() as u32;
    // SAFETY: fixed-size stack u64 buffer with matching byte length.
    let ok = unsafe {
        RegQueryValueExW(hkey, pcw(&vw), None, Some(&mut kind), Some((&raw mut data).cast()), Some(&mut cb))
    }
    .is_ok();
    (ok && kind == REG_QWORD && cb == 8).then_some(data)
}

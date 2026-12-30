//! Finds the folders of OneDrive and of other cloud programs.

use std::path::Path;



fn detect_onedrive_dirs() -> Vec<(String, String)> {
    let mut found: Vec<(String, String)> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for var in ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"] {
        if let Ok(val) = std::env::var(var) {
            let v = val.trim().to_string();
            if !v.is_empty() && Path::new(&v).is_dir() {
                let low = v.to_ascii_lowercase();
                if !seen.contains(&low) {
                    seen.push(low);
                    let lbl = Path::new(&v)
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("OneDrive")
                        .to_string();
                    found.push((lbl, v));
                }
            }
        }
    }
    if found.is_empty() {
        if let Ok(prof) = std::env::var("USERPROFILE") {
            let cand = Path::new(&prof).join("OneDrive");
            if cand.is_dir() {
                found.push(("OneDrive".into(), cand.to_string_lossy().into_owned()));
            }
        }
    }
    found
}

mod cloud_reg {
    use std::ffi::c_void;
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegEnumKeyExW, RegEnumValueW, RegGetValueW, RegOpenKeyExW, HKEY, KEY_READ,
        RRF_RT_REG_DWORD, RRF_RT_REG_SZ,
    };
    use windows::Win32::Foundation::ERROR_SUCCESS;

    fn wz(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub fn str_val(root: HKEY, sub: &str, name: Option<&str>) -> Option<String> {
        let sub_w = wz(sub);
        let name_w = name.map(wz);
        let mut buf = vec![0u16; 2048];
        let mut cb = (buf.len() * 2) as u32;
        // SAFETY: buffers outlive the call; cb is the buffer size in bytes.
        let r = unsafe {
            RegGetValueW(
                root,
                PCWSTR(sub_w.as_ptr()),
                name_w.as_ref().map_or(PCWSTR::null(), |v| PCWSTR(v.as_ptr())),
                RRF_RT_REG_SZ,
                None,
                Some(buf.as_mut_ptr() as *mut c_void),
                Some(&mut cb),
            )
        };
        if r != ERROR_SUCCESS {
            return None;
        }
        let n = (cb as usize / 2).min(buf.len());
        let v = String::from_utf16_lossy(&buf[..n]).trim_end_matches('\0').trim().to_string();
        (!v.is_empty()).then_some(v)
    }

    pub fn dword_val(root: HKEY, sub: &str, name: &str) -> Option<u32> {
        let (sub_w, name_w) = (wz(sub), wz(name));
        let mut v = 0u32;
        let mut cb = 4u32;
        // SAFETY: v and cb are locals that outlive the call.
        let r = unsafe {
            RegGetValueW(
                root,
                PCWSTR(sub_w.as_ptr()),
                PCWSTR(name_w.as_ptr()),
                RRF_RT_REG_DWORD,
                None,
                Some(&mut v as *mut u32 as *mut c_void),
                Some(&mut cb),
            )
        };
        (r == ERROR_SUCCESS).then_some(v)
    }

    fn open(root: HKEY, sub: &str) -> Option<HKEY> {
        let sub_w = wz(sub);
        let mut k = HKEY::default();
        // SAFETY: k receives an opened key that the caller closes.
        (unsafe { RegOpenKeyExW(root, PCWSTR(sub_w.as_ptr()), Some(0), KEY_READ, &mut k) } == ERROR_SUCCESS).then_some(k)
    }

    pub fn subkeys(root: HKEY, sub: &str) -> Vec<String> {
        let mut out = Vec::new();
        let Some(k) = open(root, sub) else { return out };
        for i in 0..256u32 {
            let mut name = [0u16; 260];
            let mut len = name.len() as u32;
            // SAFETY: name/len are locals; k is open.
            let r = unsafe { RegEnumKeyExW(k, i, Some(windows::core::PWSTR(name.as_mut_ptr())), &mut len, None, None, None, None) };
            if r != ERROR_SUCCESS {
                break;
            }
            out.push(String::from_utf16_lossy(&name[..len as usize]));
        }
        // SAFETY: k was opened above.
        let _ = unsafe { RegCloseKey(k) };
        out
    }

    /// String values of a key as `(name, data)`.
    pub fn values(root: HKEY, sub: &str) -> Vec<(String, String)> {
        let mut out = Vec::new();
        let Some(k) = open(root, sub) else { return out };
        for i in 0..64u32 {
            let mut name = [0u16; 260];
            let mut nlen = name.len() as u32;
            let mut data = [0u16; 1024];
            let mut dlen = (data.len() * 2) as u32;
            let mut ty = 0u32;
            // SAFETY: all buffers are locals sized as declared.
            let r = unsafe {
                RegEnumValueW(
                    k,
                    i,
                    Some(windows::core::PWSTR(name.as_mut_ptr())),
                    &mut nlen,
                    None,
                    Some(&mut ty as *mut u32),
                    Some(data.as_mut_ptr() as *mut u8),
                    Some(&mut dlen),
                )
            };
            if r != ERROR_SUCCESS {
                break;
            }
            let n = (dlen as usize / 2).min(data.len());
            let d = String::from_utf16_lossy(&data[..n]).trim_end_matches('\0').to_string();
            out.push((String::from_utf16_lossy(&name[..nlen as usize]), d));
        }
        // SAFETY: k was opened above.
        let _ = unsafe { RegCloseKey(k) };
        out
    }
}

/// Resolve `@dll,-id` style display names.
fn indirect_name(s: &str) -> String {
    if !s.starts_with('@') {
        return s.to_string();
    }
    let src = crate::wide::to_wide_z(s);
    let mut out = [0u16; 260];
    // SAFETY: src is NUL-terminated; out is a local buffer.
    if unsafe { windows::Win32::UI::Shell::SHLoadIndirectString(crate::wide::pcw(&src), &mut out, None) }.is_ok() {
        let n = out.iter().position(|&c| c == 0).unwrap_or(out.len());
        return String::from_utf16_lossy(&out[..n]);
    }
    String::new()
}

/// Every cloud storage folder Windows would show in its navigation pane: `(label, folder path)`.
pub(crate) fn detect_cloud_dirs() -> Vec<(String, String)> {
    use windows::Win32::System::Registry::{HKEY_CLASSES_ROOT, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    let mut found = detect_onedrive_dirs();
    let mut seen: Vec<String> = found.iter().map(|(_, p)| p.trim_end_matches('\\').to_ascii_lowercase()).collect();
    let mut push = |label: String, path: String, found: &mut Vec<(String, String)>| {
        let key = path.trim_end_matches('\\').to_ascii_lowercase();
        if label.trim().is_empty() || !Path::new(&path).is_dir() || seen.contains(&key) {
            return;
        }
        seen.push(key);
        found.push((label.trim().to_string(), path));
    };
    const NS: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Desktop\NameSpace";
    for hive in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        for clsid in cloud_reg::subkeys(hive, NS) {
            if !clsid.starts_with('{') {
                continue;
            }
            let ck = format!(r"CLSID\{clsid}");
            if cloud_reg::dword_val(HKEY_CLASSES_ROOT, &ck, "System.IsPinnedToNameSpaceTree") != Some(1) {
                continue;
            }
            let Some(target) = cloud_reg::str_val(HKEY_CLASSES_ROOT, &format!(r"{ck}\Instance\InitPropertyBag"), Some("TargetFolderPath")) else {
                continue;
            };
            let label = cloud_reg::str_val(HKEY_CLASSES_ROOT, &ck, None)
                .map(|s| indirect_name(&s))
                .or_else(|| cloud_reg::str_val(hive, &format!(r"{NS}\{clsid}"), None))
                .unwrap_or_default();
            push(label, target, &mut found);
        }
    }
    const SRM: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\SyncRootManager";
    for id in cloud_reg::subkeys(HKEY_LOCAL_MACHINE, SRM) {
        let base = format!(r"{SRM}\{id}");
        let label = cloud_reg::str_val(HKEY_LOCAL_MACHINE, &base, Some("DisplayNameResource"))
            .map(|s| indirect_name(&s))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| id.split('!').next().unwrap_or(&id).to_string());
        for (_, path) in cloud_reg::values(HKEY_LOCAL_MACHINE, &format!(r"{base}\UserSyncRoots")) {
            push(label.clone(), path, &mut found);
        }
    }
    found
}

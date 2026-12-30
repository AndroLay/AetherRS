//! Installed Application Storage Usage scanner for AetherRS Disk Cleanup.
//!
//! Reads Windows Uninstall registry entries (HKLM, HKLM\WOW6432Node, HKCU) and distinguishes
//! between Windows' reported `EstimatedSize` and the measured actual disk size of dedicated
//! `InstallLocation` folders so users can see what really takes up space.

use aether_core::few::SortFew;
use std::collections::HashSet;
use std::ffi::c_void;
use std::path::{Path, PathBuf};

use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE,
    KEY_READ, RRF_RT_REG_DWORD, RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ,
};

use super::walk;
use crate::wide::{pcw, to_wide_z};

#[derive(Clone, Debug)]
pub struct InstalledAppSize {
    pub name: String,
    pub publisher: String,
    pub version: String,
    pub install_type: &'static str,
    pub location: Option<PathBuf>,
    pub uninstall_cmd: String,
    /// Size reported by Windows Installer (`EstimatedSize` KB * 1024), if present.
    pub reported_bytes: Option<u64>,
    /// Actual measured folder size on disk when `InstallLocation` is a dedicated app folder.
    pub actual_bytes: Option<u64>,
}

impl InstalledAppSize {
    pub fn sort_bytes(&self) -> u64 {
        self.actual_bytes.or(self.reported_bytes).unwrap_or(0)
    }
}

fn read_str(hkey: HKEY, name: &str) -> Option<String> {
    let w = to_wide_z(name);
    let mut buf = [0u16; 1024];
    let mut cb = (buf.len() * 2) as u32;
    let r = unsafe {
        RegGetValueW(
            hkey,
            PCWSTR::null(),
            pcw(&w),
            RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ,
            None,
            Some(buf.as_mut_ptr() as *mut c_void),
            Some(&mut cb),
        )
    };
    if r != ERROR_SUCCESS {
        return None;
    }
    let n = (cb as usize / 2).min(buf.len());
    let s = String::from_utf16_lossy(&buf[..n]).trim_end_matches('\0').trim().to_string();
    (!s.is_empty()).then_some(s)
}

fn read_dword(hkey: HKEY, name: &str) -> Option<u32> {
    let w = to_wide_z(name);
    let mut val = 0u32;
    let mut cb = 4u32;
    let r = unsafe {
        RegGetValueW(
            hkey,
            PCWSTR::null(),
            pcw(&w),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut val as *mut u32 as *mut c_void),
            Some(&mut cb),
        )
    };
    (r == ERROR_SUCCESS).then_some(val)
}

/// Reject shared root folders (`C:\`, `C:\Program Files`, `C:\Windows`, `%USERPROFILE%`) so we never
/// misattribute the entire Program Files directory to one application.
fn is_dedicated_app_dir(p: &Path) -> bool {
    if !p.is_dir() {
        return false;
    }
    let norm = p.to_string_lossy().replace('/', "\\").trim_end_matches('\\').to_ascii_lowercase();
    if norm.len() <= 3 {
        return false;
    }
    let shared = [
        r"c:\program files",
        r"c:\program files (x86)",
        r"c:\program files\common files",
        r"c:\windows",
        r"c:\windows\system32",
        r"c:\users",
    ];
    if shared.contains(&norm.as_str()) {
        return false;
    }
    if let Some(home) = std::env::var_os("USERPROFILE").map(|s| s.to_string_lossy().trim_end_matches('\\').to_ascii_lowercase()) {
        if norm == home || norm == format!("{home}\\appdata") || norm == format!("{home}\\appdata\\local") || norm == format!("{home}\\appdata\\local\\programs") {
            return false;
        }
    }
    true
}

/// Enumerate installed applications and measure actual disk usage of dedicated install folders in parallel.
pub fn scan_installed_apps() -> Vec<InstalledAppSize> {
    const ROOTS: &[(HKEY, &str, &str)] = &[
        (HKEY_LOCAL_MACHINE, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall", "System"),
        (HKEY_LOCAL_MACHINE, r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall", "System (32-bit)"),
        (HKEY_CURRENT_USER, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall", "User"),
    ];

    let mut apps = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    for &(root, sub, scope) in ROOTS {
        let sub_w = to_wide_z(sub);
        let mut hk = HKEY::default();
        if unsafe { RegOpenKeyExW(root, pcw(&sub_w), Some(0), KEY_READ, &mut hk) } != ERROR_SUCCESS {
            continue;
        }
        for idx in 0..4096u32 {
            let mut kname = [0u16; 260];
            let mut klen = kname.len() as u32;
            let r = unsafe {
                RegEnumKeyExW(hk, idx, Some(PWSTR(kname.as_mut_ptr())), &mut klen, None, None, None, None)
            };
            if r != ERROR_SUCCESS {
                break;
            }
            let sub_name = String::from_utf16_lossy(&kname[..klen as usize]);
            let kw = to_wide_z(&sub_name);
            let mut sk = HKEY::default();
            if unsafe { RegOpenKeyExW(hk, pcw(&kw), Some(0), KEY_READ, &mut sk) } != ERROR_SUCCESS {
                continue;
            }
            let sys_comp = read_dword(sk, "SystemComponent").unwrap_or(0);
            let parent = read_str(sk, "ParentKeyName");
            if sys_comp == 0 && parent.is_none() {
                if let Some(name) = read_str(sk, "DisplayName") {
                    let uninstall = read_str(sk, "UninstallString").unwrap_or_default();
                    let dedup_key = name.to_ascii_lowercase();
                    if !uninstall.is_empty() && seen.insert(dedup_key) {
                        let publisher = read_str(sk, "Publisher").unwrap_or_default();
                        let version = read_str(sk, "DisplayVersion").unwrap_or_default();
                        let reported_bytes = read_dword(sk, "EstimatedSize")
                            .filter(|&kb| kb > 0)
                            .map(|kb| kb as u64 * 1024);
                        let loc = read_str(sk, "InstallLocation")
                            .map(|s| PathBuf::from(s.trim().trim_matches('"')))
                            .filter(|p| is_dedicated_app_dir(p));
                        let install_type = if read_dword(sk, "WindowsInstaller").unwrap_or(0) == 1 {
                            "MSI"
                        } else if scope == "User" {
                            "User"
                        } else {
                            "Win32"
                        };
                        apps.push(InstalledAppSize {
                            name,
                            publisher,
                            version,
                            install_type,
                            location: loc,
                            uninstall_cmd: uninstall,
                            reported_bytes,
                            actual_bytes: None,
                        });
                    }
                }
            }
            let _ = unsafe { RegCloseKey(sk) };
        }
        let _ = unsafe { RegCloseKey(hk) };
    }

    // Measure actual folder sizes in parallel for all apps that report a dedicated InstallLocation.
    let mut dirs_to_measure: Vec<(usize, PathBuf)> = Vec::new();
    for (i, app) in apps.iter().enumerate() {
        if let Some(ref loc) = app.location {
            dirs_to_measure.push((i, loc.clone()));
        }
    }
    if !dirs_to_measure.is_empty() {
        let paths: Vec<PathBuf> = dirs_to_measure.iter().map(|(_, p)| p.clone()).collect();
        let sums = walk::sizes(&paths, &|_, _| true);
        for ((idx, _), (bytes, _)) in dirs_to_measure.into_iter().zip(sums) {
            if bytes > 0 {
                apps[idx].actual_bytes = Some(bytes);
            }
        }
    }

    apps.sort_few_by(|a, b| b.sort_bytes().cmp(&a.sort_bytes()).then_with(|| a.name.cmp(&b.name)));
    apps
}

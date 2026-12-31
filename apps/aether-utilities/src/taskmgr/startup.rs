//! Startup apps like Task Manager: Run keys (HKCU, HKLM, HKLM 32-bit), Startup folders, and apps from the Store
//! (`startup_store.rs`).
//! Enabled/disabled state is stored in `Explorer\StartupApproved\...` (even first byte = enabled), exactly
//! like Windows Task Manager, so both read each other's changes.

use aether_core::few::SortFew;
use windows::core::{HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::{ERROR_MORE_DATA, ERROR_SUCCESS, FILETIME};
use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
use windows::Win32::System::Registry::*;
use windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN32: &str = r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run";
const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved";

#[derive(Clone)]
pub struct Entry {
    /// Registry value name or shortcut file name.
    pub key: String,
    pub name: String,
    pub publisher: String,
    pub command: String,
    /// Exe/shortcut for the icon, location, and properties.
    pub path: String,
    pub enabled: bool,
    pub hklm: bool,
    /// StartupApproved subkey: "Run", "Run32", or "StartupFolder"; empty for an app from the Store.
    pub approved: &'static str,
    /// Source location to display ("Registry (current user)", "Startup folder", ...).
    pub source: &'static str,
    /// Id of an app from the Store, for its icon.
    pub app: Option<String>,
}

fn open(root: HKEY, path: &str, access: REG_SAM_FLAGS) -> Option<HKEY> {
    let mut k = HKEY::default();
    // SAFETY: local output key, closed by the caller.
    (unsafe { RegOpenKeyExW(root, &HSTRING::from(path), Some(0), access, &mut k) } == ERROR_SUCCESS).then_some(k)
}

/// All string values of a key: (name, data).
fn values(root: HKEY, path: &str) -> Vec<(String, String)> {
    let Some(k) = open(root, path, KEY_READ) else { return Vec::new() };
    let mut out = Vec::new();
    let mut i = 0u32;
    // The longest a value's name can be, and room for a long command line.
    let mut name = vec![0u16; 16_384];
    let mut data = vec![0u8; 65_536];
    loop {
        let mut nl = name.len() as u32;
        let mut dl = data.len() as u32;
        let mut ty = REG_VALUE_TYPE::default();
        // SAFETY: local buffers with the lengths passed.
        let r = unsafe { RegEnumValueW(k, i, Some(PWSTR(name.as_mut_ptr())), &mut nl, None, Some(&mut ty.0), Some(data.as_mut_ptr()), Some(&mut dl)) };
        i += 1;
        // One value that is too long must not hide the ones after it.
        if r == ERROR_MORE_DATA {
            continue;
        }
        if r != ERROR_SUCCESS {
            break;
        }
        if ty != REG_SZ && ty != REG_EXPAND_SZ {
            continue;
        }
        let w: Vec<u16> = data[..dl as usize].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        let s = String::from_utf16_lossy(&w[..w.iter().position(|&c| c == 0).unwrap_or(w.len())]);
        out.push((String::from_utf16_lossy(&name[..nl as usize]), s));
    }
    // SAFETY: key opened above.
    unsafe {
        let _ = RegCloseKey(k);
    }
    out
}

/// State from StartupApproved: true when enabled (no value = enabled).
fn approved(root: HKEY, sub: &str, name: &str) -> bool {
    let Some(k) = open(root, &format!(r"{APPROVED}\{sub}"), KEY_READ) else { return true };
    let mut data = [0u8; 16];
    let mut n = data.len() as u32;
    // SAFETY: a local buffer.
    let r = unsafe { RegQueryValueExW(k, &HSTRING::from(name), None, None, Some(data.as_mut_ptr()), Some(&mut n)) };
    // SAFETY: key opened above.
    unsafe {
        let _ = RegCloseKey(k);
    }
    r != ERROR_SUCCESS || n == 0 || data[0] & 1 == 0
}

pub fn expand(s: &str) -> String {
    let src = HSTRING::from(s);
    let mut buf = vec![0u16; 2048];
    // SAFETY: a local buffer.
    let n = unsafe { ExpandEnvironmentStringsW(&src, Some(&mut buf)) } as usize;
    if n == 0 || n > buf.len() {
        return s.to_string();
    }
    String::from_utf16_lossy(&buf[..n - 1])
}

/// Exe from a command line ("C:\a b\x.exe" -arg, or C:\x.exe /arg, or rundll32 ...).
pub fn exe_of(cmd: &str) -> String {
    let c = expand(cmd.trim());
    if let Some(rest) = c.strip_prefix('"') {
        return rest.split('"').next().unwrap_or("").to_string();
    }
    let lower = c.to_ascii_lowercase();
    if let Some(i) = lower.find(".exe") {
        return c[..i + 4].to_string();
    }
    c.split(' ').next().unwrap_or("").to_string()
}

fn startup_folder(common: bool) -> Option<std::path::PathBuf> {
    let base = if common { std::env::var("ProgramData").ok()? } else { std::env::var("APPDATA").ok()? };
    let p = if common {
        std::path::Path::new(&base).join(r"Microsoft\Windows\Start Menu\Programs\StartUp")
    } else {
        std::path::Path::new(&base).join(r"Microsoft\Windows\Start Menu\Programs\Startup")
    };
    p.is_dir().then_some(p)
}

fn make(key: String, command: String, path: String, enabled: bool, hklm: bool, approved: &'static str, source: &'static str) -> Entry {
    let ver = |f: &str| super::model::version_field(&path, f);
    // Many programs are started by a helper; its own name ("Update", "Windows host process") says nothing.
    let file = path.rsplit('\\').next().unwrap_or_default().to_ascii_lowercase();
    let helper = ["update.exe", "rundll32.exe", "cmd.exe", "powershell.exe", "pwsh.exe", "wscript.exe", "conhost.exe"].contains(&file.as_str());
    let name = ver("FileDescription").filter(|s| !s.is_empty() && !helper).unwrap_or_else(|| key.trim_end_matches(".lnk").to_string());
    let publisher = ver("CompanyName").unwrap_or_default();
    Entry { key, name, publisher, command, path, enabled, hklm, approved, source, app: None }
}

pub fn list() -> Vec<Entry> {
    let mut out = Vec::new();
    for (root, path, sub, hklm, src) in [
        (HKEY_CURRENT_USER, RUN, "Run", false, "Registry (current user)"),
        (HKEY_LOCAL_MACHINE, RUN, "Run", true, "Registry (all users)"),
        (HKEY_LOCAL_MACHINE, RUN32, "Run32", true, "Registry 32-bit (all users)"),
    ] {
        for (k, v) in values(root, path) {
            let en = approved(root, sub, &k);
            let exe = exe_of(&v);
            out.push(make(k, v, exe, en, hklm, sub, src));
        }
    }
    for common in [false, true] {
        let Some(dir) = startup_folder(common) else { continue };
        let root = if common { HKEY_LOCAL_MACHINE } else { HKEY_CURRENT_USER };
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.eq_ignore_ascii_case("desktop.ini") {
                continue;
            }
            let p = e.path().to_string_lossy().into_owned();
            let en = approved(root, "StartupFolder", &name);
            let src = if common { "Startup folder (all users)" } else { "Startup folder" };
            out.push(make(name, p.clone(), p, en, common, "StartupFolder", src));
        }
    }
    out.extend(super::startup_store::list());
    out.sort_few_by_key(|a| a.name.to_lowercase());
    out
}

/// Enable/disable like Task Manager. HKLM requires administrator rights.
pub fn set_enabled(e: &Entry, on: bool) -> Result<(), String> {
    if e.approved.is_empty() {
        return super::startup_store::set_enabled(e, on);
    }
    let root = if e.hklm { HKEY_LOCAL_MACHINE } else { HKEY_CURRENT_USER };
    let path = HSTRING::from(format!(r"{APPROVED}\{}", e.approved));
    let mut k = HKEY::default();
    // SAFETY: key created/opened then closed; local data.
    unsafe {
        let r = RegCreateKeyExW(root, &path, Some(0), PCWSTR::null(), REG_OPTION_NON_VOLATILE, KEY_SET_VALUE, None, &mut k, None);
        if r != ERROR_SUCCESS {
            return Err(if e.hklm { "Administrator rights are required to change startup apps for all users".into() } else { format!("Could not open the registry ({})", r.0) });
        }
        let mut data = [0u8; 12];
        data[0] = if on { 2 } else { 3 };
        if !on {
            let ft: FILETIME = GetSystemTimeAsFileTime();
            data[4..8].copy_from_slice(&ft.dwLowDateTime.to_le_bytes());
            data[8..12].copy_from_slice(&ft.dwHighDateTime.to_le_bytes());
        }
        let r = RegSetValueExW(k, &HSTRING::from(e.key.as_str()), Some(0), REG_BINARY, Some(&data));
        let _ = RegCloseKey(k);
        if r != ERROR_SUCCESS {
            return Err(format!("Could not save ({})", r.0));
        }
    }
    Ok(())
}

//! Shared native file actions (Recycle Bin, folder reveal, file activation) usable by all detached apps
//! without cross-cluster dependencies on `apps/aether-files` or `apps/aether-cli`.

use std::path::Path;

use aether_core::wide::{pcw, to_wide_z};
use windows::core::PCWSTR;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Shell::{
    SHFileOperationW, ShellExecuteW, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT,
    FO_DELETE, SHFILEOPSTRUCTW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

/// Move one or more files/folders to the Windows Recycle Bin (`SHFileOperationW` with `FOF_ALLOWUNDO`).
/// When `confirm` is false, deletes silently to the Recycle Bin without UI prompts.
pub fn recycle_paths(owner: HWND, paths: &[String], confirm: bool) -> Result<bool, String> {
    if paths.is_empty() {
        return Ok(false);
    }
    let mut wide: Vec<u16> = Vec::new();
    for p in paths {
        wide.extend(p.encode_utf16());
        wide.push(0);
    }
    wide.push(0);
    let mut flags = FOF_ALLOWUNDO;
    if !confirm {
        flags |= FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT;
    }
    let mut op = SHFILEOPSTRUCTW {
        hwnd: owner,
        wFunc: FO_DELETE,
        pFrom: PCWSTR(wide.as_ptr()),
        fFlags: flags.0 as u16,
        ..Default::default()
    };
    // SAFETY: `wide` is double-NUL terminated and lives across the synchronous call.
    let rc = unsafe { SHFileOperationW(&mut op) };
    if rc == 0 {
        Ok(!op.fAnyOperationsAborted.as_bool())
    } else {
        Err(format!("Recycle Bin operation failed (code {rc})"))
    }
}

/// Open a folder in AetherRS File Explorer (if enabled/installed) or fallback to `ShellExecuteW`.
pub fn open_folder_window(path: &Path) -> bool {
    let ps = path.to_string_lossy();
    if crate::programs::apps::files_own() {
        let exe = aether_core::log::exe_dir().join("aetherfiles.exe");
        if exe.is_file() && aether_core::start::Command::new(&exe).arg(path).spawn().is_ok() {
            return true;
        }
    }
    let pw = to_wide_z(&ps);
    let op = to_wide_z("open");
    // SAFETY: null-terminated wide buffers outlive ShellExecuteW.
    let h = unsafe { ShellExecuteW(None, pcw(&op), pcw(&pw), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL) };
    h.0 as isize > 32
}

/// Reveal a file or folder in File Explorer (selecting the item when possible).
pub fn reveal_path(path: &Path) -> bool {
    if crate::programs::apps::files_own() {
        let exe = aether_core::log::exe_dir().join("aetherfiles.exe");
        if exe.is_file()
            && aether_core::start::Command::new(&exe)
                .args(["--select", &path.to_string_lossy()])
                .spawn()
                .is_ok()
        {
            return true;
        }
    }
    let arg = format!("/select,\"{}\"", path.display());
    let exe = to_wide_z("explorer.exe");
    let params = to_wide_z(&arg);
    let op = to_wide_z("open");
    let h = unsafe { ShellExecuteW(None, pcw(&op), pcw(&exe), pcw(&params), PCWSTR::null(), SW_SHOWNORMAL) };
    h.0 as isize > 32
}

/// Activate a file cleanly: AetherRS built-in handler if configured, then `ShellExecuteW("open")`,
/// and finally `aetherfiles.exe --openwith <path>` if no association exists.
pub fn activate_file_smart(owner: HWND, path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();
    if matches!(
        ext.as_str(),
        "exe" | "lnk" | "bat" | "cmd" | "com" | "msi" | "msc" | "cpl" | "url" | "ps1" | "scr"
    ) {
        return false;
    }
    if crate::programs::apps::open_file(&path.to_string_lossy()) {
        return true;
    }
    if crate::devices::printers::is_3d_model_ext(&ext) && crate::devices::printers::open_in_slicer(path, None) {
        return true;
    }
    let pw = to_wide_z(&path.to_string_lossy());
    let op = to_wide_z("open");
    let h = unsafe { ShellExecuteW(Some(owner), pcw(&op), pcw(&pw), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL) };
    if h.0 as isize > 32 {
        return true;
    }
    let exe = aether_core::log::exe_dir().join("aetherfiles.exe");
    exe.is_file()
        && aether_core::start::Command::new(&exe)
            .args(["--openwith", &path.to_string_lossy()])
            .spawn()
            .is_ok()
}

/// Resolve an active, still-installed AetherRS `Always` override executable path for `ext_with_dot`
/// from `HKCU\Software\AetherRS\FileAssoc` (matching `default_apps` without cross-cluster dependency).
pub fn resolve_aether_override_exe(ext_with_dot: &str) -> Option<String> {
    use windows::Win32::UI::Shell::{AssocQueryStringW, ASSOCF_INIT_IGNOREUNKNOWN, ASSOCSTR_EXECUTABLE};
    let e = ext_with_dot.trim().to_ascii_lowercase();
    let ext = if e.starts_with('.') { e } else { format!(".{e}") };
    let raw = crate::reg::get_string(r"Software\AetherRS\FileAssoc", &ext)?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let target = if !trimmed.contains('|') {
        trimmed
    } else {
        let mut parts = trimmed.splitn(4, '|');
        let p0 = parts.next().unwrap_or("").trim();
        let p1 = parts.next().unwrap_or("").trim();
        let p2 = parts.next().unwrap_or("").trim();
        let looks = |s: &str| {
            s.contains('\\') || s.contains('/') || s.contains('!') || s.to_ascii_lowercase().ends_with(".exe")
        };
        if !p0.is_empty() && !looks(p0) && !p1.is_empty() && looks(p1) {
            p1
        } else if !p0.is_empty() {
            p0
        } else if !p2.is_empty() {
            p2
        } else {
            p1
        }
    };
    if target.is_empty() {
        return None;
    }
    if target.contains('\\') {
        return Path::new(target).is_file().then(|| target.to_string());
    }
    let w = to_wide_z(target);
    let mut buf = [0u16; 1024];
    let mut len = buf.len() as u32;
    let hr = unsafe {
        AssocQueryStringW(
            ASSOCF_INIT_IGNOREUNKNOWN,
            ASSOCSTR_EXECUTABLE,
            pcw(&w),
            PCWSTR::null(),
            Some(windows::core::PWSTR(buf.as_mut_ptr())),
            &mut len,
        )
    };
    if hr.is_ok() && len > 1 {
        let end = buf.iter().position(|&c| c == 0).unwrap_or((len as usize).min(buf.len()));
        let exe = String::from_utf16_lossy(&buf[..end]).trim().to_string();
        if !exe.is_empty() && Path::new(&exe).is_file() {
            return Some(exe);
        }
    }
    None
}

/// Lightweight associated handler descriptor shared between Settings Default Apps and File Explorer.
#[derive(Clone, Debug)]
pub struct AssocHandlerInfo {
    pub ui_name: String,
    pub raw_name: String,
    pub icon_path: String,
    pub subtitle: String,
    pub aumid: Option<String>,
    pub cmd_template: Option<String>,
}

/// Enumerate Windows-registered application handlers for `ext_with_dot` via `SHAssocEnumHandlers`
/// (plus 3D slicers for 3D model extensions) without depending on `apps/aether-files`.
pub fn enumerate_ext_handlers(ext_with_dot: &str) -> Vec<AssocHandlerInfo> {
    use windows::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, COINIT_APARTMENTTHREADED};
    use windows::Win32::UI::Shell::{SHAssocEnumHandlers, ASSOC_FILTER_NONE};
    let e = ext_with_dot.trim().to_ascii_lowercase();
    let ext = if e.is_empty() {
        ".txt".to_string()
    } else if e.starts_with('.') {
        e
    } else {
        format!(".{e}")
    };
    let mut out = Vec::new();
    let mut seen = Vec::<String>::new();
    let raw_ext = ext.trim_start_matches('.');
    if crate::devices::printers::is_3d_model_ext(raw_ext) {
        for s in crate::devices::printers::installed_slicers() {
            let exe_str = s.exe.to_string_lossy().into_owned();
            let key = s.name.to_ascii_lowercase();
            if !seen.contains(&key) {
                seen.push(key);
                out.push(AssocHandlerInfo {
                    ui_name: s.name.to_string(),
                    raw_name: exe_str.clone(),
                    icon_path: exe_str,
                    subtitle: "3D Slicer".to_string(),
                    aumid: None,
                    cmd_template: None,
                });
            }
        }
    }
    let ext_w = to_wide_z(&ext);
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        if let Ok(en) = SHAssocEnumHandlers(pcw(&ext_w), ASSOC_FILTER_NONE) {
            loop {
                let mut item = [None];
                let mut fetched = 0u32;
                if en.Next(&mut item, Some(&mut fetched)).is_err() || fetched == 0 {
                    break;
                }
                let Some(h) = item[0].take() else { break };
                let ui_name = h
                    .GetUIName()
                    .ok()
                    .map(|p| {
                        let s = p.to_string().unwrap_or_default();
                        CoTaskMemFree(Some(p.0.cast()));
                        s
                    })
                    .unwrap_or_default();
                let raw_name = h
                    .GetName()
                    .ok()
                    .map(|p| {
                        let s = p.to_string().unwrap_or_default();
                        CoTaskMemFree(Some(p.0.cast()));
                        s
                    })
                    .unwrap_or_default();
                let mut icon_p = windows::core::PWSTR::null();
                let mut icon_idx = 0i32;
                let icon_path = if h.GetIconLocation(&mut icon_p, &mut icon_idx).is_ok() && !icon_p.is_null() {
                    let s = icon_p.to_string().unwrap_or_default();
                    CoTaskMemFree(Some(icon_p.0.cast()));
                    s
                } else {
                    String::new()
                };
                let label = if ui_name.is_empty() { raw_name.clone() } else { ui_name };
                let key = label.to_ascii_lowercase();
                if !key.is_empty() && !seen.contains(&key) {
                    seen.push(key);
                    out.push(AssocHandlerInfo {
                        ui_name: label,
                        raw_name,
                        icon_path,
                        subtitle: String::new(),
                        aumid: None,
                        cmd_template: None,
                    });
                }
            }
        }
    }
    out
}

/// True when a fullscreen game, D3D exclusive app, or presentation is active (quiet/deferral check).
pub fn is_fullscreen_busy() -> bool {
    use windows::Win32::UI::Shell::{
        SHQueryUserNotificationState, QUNS_BUSY, QUNS_PRESENTATION_MODE,
        QUNS_RUNNING_D3D_FULL_SCREEN,
    };
    unsafe {
        matches!(
            SHQueryUserNotificationState(),
            Ok(QUNS_BUSY | QUNS_RUNNING_D3D_FULL_SCREEN | QUNS_PRESENTATION_MODE)
        )
    }
}

/// Resolve a `.lnk` Windows shortcut to its target file path using `IShellLinkW`.
pub fn shell_link_target(lnk_path: &str) -> Option<String> {
    use windows::core::Interface;
    use windows::Win32::System::Com::{
        CoCreateInstance, IPersistFile, CLSCTX_INPROC_SERVER, STGM_READ,
    };
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink, SLGP_RAWPATH};
    unsafe {
        let sl: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        let pf: IPersistFile = sl.cast().ok()?;
        let w = to_wide_z(lnk_path);
        pf.Load(pcw(&w), STGM_READ).ok()?;
        let mut out = [0u16; 1024];
        sl.GetPath(&mut out, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32).ok()?;
        let end = out.iter().position(|&c| c == 0).unwrap_or(out.len());
        let s = String::from_utf16_lossy(&out[..end]);
        (!s.is_empty()).then_some(s)
    }
}

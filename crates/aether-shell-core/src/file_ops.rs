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
    if crate::apps::files_own() {
        let exe = aether_core::log::exe_dir().join("aetherfiles.exe");
        if exe.is_file() && std::process::Command::new(&exe).arg(path).spawn().is_ok() {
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
    if crate::apps::files_own() {
        let exe = aether_core::log::exe_dir().join("aetherfiles.exe");
        if exe.is_file()
            && std::process::Command::new(&exe)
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
    if crate::apps::open_file(&path.to_string_lossy()) {
        return true;
    }
    if crate::printers::is_3d_model_ext(&ext) && crate::printers::open_in_slicer(path, None) {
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
        && std::process::Command::new(&exe)
            .args(["--openwith", &path.to_string_lossy()])
            .spawn()
            .is_ok()
}

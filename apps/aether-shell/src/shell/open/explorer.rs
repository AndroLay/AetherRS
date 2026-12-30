//! Going from AetherRS to the Windows desktop and back, and the message for programs that need Explorer.

use std::ffi::c_void;
use windows::Win32::Storage::FileSystem::{GetFileAttributesW, INVALID_FILE_ATTRIBUTES};
use windows::Win32::System::Com::{CoTaskMemFree, IBindCtx};
use windows::Win32::System::Threading::{OpenMutexW, SYNCHRONIZATION_ACCESS_RIGHTS};
use windows::Win32::UI::Shell::{IShellItem, SHCreateItemFromParsingName, SIGDN_NORMALDISPLAY};
use aether_shell_rt::ids::WM_W12_NEEDEXP;
use aether_shell_rt::prelude::*;
use aether_shell_rt::session::{DIR, EXPLORER_ON_EXIT, SHELL_MODE};
use aether_shell_rt::win::MSG;
use crate::features::windows_compat;

static NEEDEXP_QUEUE: aether_core::sync::MsgQueue<(usize, String)> = aether_core::sync::MsgQueue::new();

/// Drain queued `WM_W12_NEEDEXP` requests on the UI thread (zero raw pointers in `LPARAM`).
pub fn drain_needexp() -> Vec<(usize, String)> {
    NEEDEXP_QUEUE.drain()
}

/// Send `WM_W12_NEEDEXP` to the shell window via safe `MsgQueue` (`LPARAM(0)`).
pub(crate) fn hk_post_needexp(target: &str) {
    hk_post_needexp_kind(target, 0);
}

/// `kind` 0 = "switch to regular Windows" dialog, 1 = temporary Explorer without a dialog (hk_temp_explorer).
fn hk_post_needexp_kind(target: &str, kind: usize) {
    let _ = NEEDEXP_QUEUE.post(MSG.get(), WM_W12_NEEDEXP, kind, (kind, target.to_string()));
}

/// HKCU key for the switch message (Software\AetherRS).
const AETHER_KEY: &str = "Software\\AetherRS";
/// aetherboot instance mutex name (opened with SYNCHRONIZE).
const BOOT_MUTEX: &str = "AetherRSBootSingleInstance";

/// Path of aetherboot.exe in the app folder (BootExePath). None when the file is missing.
fn boot_exe_path() -> Option<String> {
    let p = format!("{}\\aetherboot.exe", DIR.borrow());
    let w = to_wide_z(&p);
    // SAFETY: w is NUL-terminated and lives for the call.
    let attr = unsafe { GetFileAttributesW(pcw(&w)) };
    (attr != INVALID_FILE_ATTRIBUTES).then_some(p)
}

/// Shell item display name for the message (the SHCreateItemFromParsingName part of HkNeedExplorer). None on failure.
fn shell_display_name(target: &str) -> Option<String> {
    let w = to_wide_z(target);
    // SAFETY: w is NUL-terminated and lives for the call.
    let si: IShellItem = unsafe { SHCreateItemFromParsingName(pcw(&w), None::<&IBindCtx>) }.ok()?;
    // SAFETY: si is valid; the GetDisplayName string must be freed with CoTaskMemFree below.
    let p = unsafe { si.GetDisplayName(SIGDN_NORMALDISPLAY) }.ok()?;
    // SAFETY: p.0 points to a NUL-terminated string from COM.
    let s = unsafe { from_pcwstr(p.0 as *const u16) };
    // SAFETY: p comes from GetDisplayName and has not been freed yet.
    unsafe { CoTaskMemFree(Some(p.0 as *const c_void)) };
    (!s.is_empty()).then_some(s)
}

/// Display name for a launch target in messages ("Windows Settings", "Camera", ...).
pub(crate) fn hk_target_name(target: &str) -> String {
    if aether_shell_core::programs::gamebar::is_gamebar_uri(target) {
        "Xbox Game Bar".to_string()
    } else if target.get(..12).map_or(false, |p| p.eq_ignore_ascii_case("ms-settings:")) {
        if target.get(12..).map_or(false, |p| p.eq_ignore_ascii_case("windowsdefender")) {
            "Windows Security".to_string()
        } else {
            "Settings".to_string()
        }
    } else {
        shell_display_name(target).unwrap_or_else(|| target.to_string())
    }
}

/// An app could not be opened here: offer the Windows desktop for it. The WM_W12_NEEDEXP receiver calls this with the
/// String unpacked from the Box (LPARAM contract).
pub fn hk_need_explorer(target: String) {
    aether_shell_core::takeover::to_windows::offer(&target, &hk_target_name(&target), 0);
}

/// The Windows version of one of our own apps, or None when Windows has none.
pub fn windows_version(exe: &str) -> Option<&'static str> {
    Some(match exe.rsplit(['\\', '/']).next()?.to_ascii_lowercase().as_str() {
        "aetherfiles.exe" => aether_shell_core::takeover::to_windows::FOLDER,
        "aethernotepad.exe" => "shell:AppsFolder\\Microsoft.WindowsNotepad_8wekyb3d8bbwe!App",
        "aethercalc.exe" => "shell:AppsFolder\\Microsoft.WindowsCalculator_8wekyb3d8bbwe!App",
        "aetherclock.exe" => "shell:AppsFolder\\Microsoft.WindowsAlarms_8wekyb3d8bbwe!App",
        "aetherphotos.exe" => "shell:AppsFolder\\Microsoft.Windows.Photos_8wekyb3d8bbwe!App",
        "aethermedia.exe" => "shell:AppsFolder\\Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic",
        "aethercam.exe" => "shell:AppsFolder\\Microsoft.WindowsCamera_8wekyb3d8bbwe!App",
        "aetherrecorder.exe" => "shell:AppsFolder\\Microsoft.WindowsSoundRecorder_8wekyb3d8bbwe!App",
        "aethersnip.exe" => "shell:AppsFolder\\Microsoft.ScreenSketch_8wekyb3d8bbwe!App",
        "aethersettings.exe" => "ms-settings:",
        "aethercleanup.exe" => "ms-settings:storagesense",
        "aethervolmixer.exe" => "ms-settings:apps-volume",
        "aethertaskmgr.exe" => "taskmgr.exe",
        _ => return None,
    })
}

/// Open the Windows version of one of our own apps, past everything that would turn it around to ours again.
pub fn open_windows_version(exe: &str) {
    let Some(t) = windows_version(exe) else { return };
    if t == aether_shell_core::takeover::to_windows::FOLDER {
        // File Explorer needs the Windows desktop; AetherRS comes back when its windows are closed.
        if SHELL_MODE.get() {
            hk_temp_explorer(t.to_string());
        } else {
            super::start_aside("explorer.exe", None, None);
        }
    } else if !SHELL_MODE.get() || t == "taskmgr.exe" {
        super::start_aside(t, None, None);
    } else if let Some(aumid) = t.strip_prefix("shell:AppsFolder\\") {
        super::packaged::hk_launch_packaged(aumid, "", t);
    } else {
        super::packaged::hk_launch_settings_uri(t);
    }
}

/// Temporary Explorer (2026-11-18, user request): shell mode is handed to Explorer so UWP apps can show.
/// aetherboot sees the `TempExplorer` flag, runs Explorer + regular AetherRS, opens `target`, then returns to
/// full AetherRS once no UWP app windows remain.
pub fn hk_temp_explorer(target: String) {
    if !SHELL_MODE.get() {
        super::shell_open(&target);
        return;
    }
    let _ = crate::reg::set_our_dword("TempExplorer", 1);
    shell_switch_to_windows(Some(&target));
}

/// ShellSwitchToWindows: shell mode -> regular Windows. aetherboot sees exit code 0 and starts Explorer.
/// `pending` (may be None) is opened by aetherboot after the Explorer taskbar appears (HKCU\Software\AetherRS OpenAfterSwitch).
/// Does nothing outside shell mode.
fn shell_switch_to_windows(pending: Option<&str>) {
    if !SHELL_MODE.get() {
        return;
    }
    match pending.filter(|p| !p.is_empty()) {
        Some(p) => {
            crate::reg::set_string(AETHER_KEY, "OpenAfterSwitch", p);
        }
        None => {
            crate::reg::delete_value(AETHER_KEY, "OpenAfterSwitch");
        }
    }
    shell_leave();
}

/// Close the shell so that Windows can take over. `aetherboot` asks for this too (`aether:switch-explorer`).
pub fn shell_leave() {
    let mname = to_wide_z(BOOT_MUTEX);
    // SAFETY: mname is NUL-terminated and lives for the call; a handle that opens is closed right away.
    match unsafe { OpenMutexW(SYNCHRONIZATION_ACCESS_RIGHTS(0x0010_0000), false, pcw(&mname)) } {
        Ok(h) => {
            // SAFETY: h is the mutex handle just opened.
            let _ = unsafe { CloseHandle(h) };
        }
        Err(_) => EXPLORER_ON_EXIT.set(true),
    }
    // The UWP host's hidden Explorer is already the shell: it only has to show its taskbar, and nothing may
    // start a second explorer.exe (it would only open a File Explorer window).
    if windows_compat::store_host::detach_to_windows() {
        EXPLORER_ON_EXIT.set(false);
    }
    log("switching to regular Windows (user request)");
    // SAFETY: WM_CLOSE without pointer parameters to the shell window.
    let _ = unsafe { PostMessageW(Some(MSG.get()), WM_CLOSE, WPARAM(0), LPARAM(0)) };
}

/// NormalSwitchToShell: regular Windows -> full AetherRS. Ask for confirmation, then run aetherboot --switch.
pub fn normal_switch_to_shell() {
    if SHELL_MODE.get() {
        return;
    }
    let Some(exe) = boot_exe_path() else {
        return;
    };
    let text = to_wide_z(
        "Windows Explorer will stop and AetherRS will replace the desktop shell for much lower RAM usage.\n\n\
         Open File Explorer windows will close; all other app windows stay open.\n\
         To restore regular Windows 11 anytime, open the AetherRS app and click Stop on the Home page.\n\nContinue?",
    );
    let caption = to_wide_z("AetherRS");
    // SAFETY: text and caption are NUL-terminated and live for the call.
    let r = unsafe {
        crate::lang::MessageBoxW(
            None,
            pcw(&text),
            pcw(&caption),
            MB_YESNO | MB_ICONQUESTION | MB_SETFOREGROUND | MB_TOPMOST,
        )
    };
    if r != IDYES {
        return;
    }
    let dir = DIR.borrow().clone();
    super::shell_exec(Some("open"), &exe, Some("--switch"), Some(dir.as_str()));
}

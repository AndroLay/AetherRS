//! Dismisses prelaunched/cloaked UWP splash windows before Explorer exits.
//!
//! At Windows sign-in, Windows prelaunches UWP apps (such as `SystemSettings.exe`) and hosts
//! system UI surfaces (`CrossDeviceResume.exe`, `SearchHost.exe`, `StartMenuExperienceHost.exe`,
//! etc.) inside cloaked `ApplicationFrameWindow` / `Windows.UI.Core.CoreWindow` windows whose
//! `SplashScreen` uses `BackgroundColor="transparent"` (rendered as the solid Windows accent
//! color). When Explorer shuts down (`WM_USER + 436`), its immersive shell drops `DWM_CLOAKED_SHELL`,
//! which can briefly expose a full-screen solid accent-colored splash window.
//!
//! Calling `dismiss_cloaked_uwp_before_explorer_exit` right before asking Explorer to exit hides
//! and closes those non-interactive prelaunched/cloaked windows (and terminates PLM-suspended
//! background system hosts that ignore `WM_CLOSE`), without touching any visible or minimized
//! user window.

use std::ffi::c_void;

use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, WAIT_OBJECT_0, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::Storage::FileSystem::SYNCHRONIZE;
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, Sleep, TerminateProcess, WaitForSingleObject,
    PROCESS_ACCESS_RIGHTS, PROCESS_NAME_FORMAT, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_TERMINATE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, GetWindowRect, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
    PostMessageW, ShowWindowAsync, SW_HIDE, WM_CLOSE,
};

use crate::log::log;
use crate::wide::{from_wide, pcw, to_wide_z};

/// System/prelaunched UWP processes whose cloaked or hidden windows may flash a full-screen
/// solid accent-color splash screen when Explorer's immersive shell tears down.
const PRELAUNCH_HOSTS: &[&str] = &[
    "SystemSettings.exe",
    "CrossDeviceResume.exe",
    "SearchHost.exe",
    "StartMenuExperienceHost.exe",
    "ShellExperienceHost.exe",
    "ShellHost.exe",
    "AppActions.exe",
    "TextInputHost.exe",
    "WinStore.App.exe",
];

fn is_prelaunch_host(name: &str) -> bool {
    PRELAUNCH_HOSTS.iter().any(|h| name.eq_ignore_ascii_case(h))
}

fn process_image_name(pid: u32) -> String {
    if pid == 0 {
        return String::new();
    }
    // SAFETY: handle is closed before returning.
    let Ok(h) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }) else {
        return String::new();
    };
    let mut buf = [0u16; 260];
    let mut len = buf.len() as u32;
    // SAFETY: buf and len are valid for the duration of the call.
    let ok = unsafe {
        QueryFullProcessImageNameW(h, PROCESS_NAME_FORMAT(0), PWSTR(buf.as_mut_ptr()), &mut len)
    };
    // SAFETY: h was opened above.
    let _ = unsafe { CloseHandle(h) };
    if ok.is_err() {
        return String::new();
    }
    let full = from_wide(&buf[..(len as usize).min(buf.len())]);
    full.rsplit('\\').next().unwrap_or("").to_string()
}

fn window_cloaked(h: HWND) -> u32 {
    let mut cloaked: u32 = 0;
    // SAFETY: cloaked is a valid u32 output buffer.
    let r = unsafe {
        DwmGetWindowAttribute(
            h,
            DWMWA_CLOAKED,
            &mut cloaked as *mut u32 as *mut c_void,
            std::mem::size_of::<u32>() as u32,
        )
    };
    if r.is_ok() { cloaked } else { 0 }
}

fn window_pid(h: HWND) -> u32 {
    let mut pid: u32 = 0;
    // SAFETY: pid is a valid u32 output parameter.
    unsafe { GetWindowThreadProcessId(h, Some(&mut pid as *mut u32)) };
    pid
}

fn window_size(h: HWND) -> (i32, i32) {
    let mut rc = windows::Win32::Foundation::RECT::default();
    // SAFETY: rc is a valid RECT output parameter.
    if unsafe { GetWindowRect(h, &mut rc) }.is_ok() {
        (rc.right - rc.left, rc.bottom - rc.top)
    } else {
        (0, 0)
    }
}

/// Hides and closes cloaked/hidden prelaunched UWP frames and system CoreWindows right before
/// asking Explorer to exit, so dropping `DWM_CLOAKED_SHELL` cannot flash a solid accent-color
/// splash screen. Never touches visible, uncloaked, or minimized user windows.
pub fn dismiss_cloaked_uwp_before_explorer_exit() {
    let afw_cls = to_wide_z("ApplicationFrameWindow");
    let core_cls = to_wide_z("Windows.UI.Core.CoreWindow");

    // (pid, process_name) for PLM-suspended prelaunch hosts that may ignore WM_CLOSE.
    let mut pending_kill: Vec<(u32, String)> = Vec::new();
    let mut dismissed: Vec<String> = Vec::new();

    // 1. Scan ApplicationFrameWindow frames (hosted UWP apps such as prelaunched Settings).
    let mut after: Option<HWND> = None;
    for _ in 0..64 {
        // SAFETY: afw_cls is NUL-terminated.
        let h = unsafe { FindWindowExW(None, after, pcw(&afw_cls), PCWSTR::null()) }
            .unwrap_or_default();
        if h.0.is_null() {
            break;
        }
        after = Some(h);

        // SAFETY: h is a top-level HWND returned by FindWindowExW.
        if unsafe { IsIconic(h) }.as_bool() {
            continue; // User minimized this UWP window: leave it alone.
        }
        // SAFETY: h is a valid HWND.
        let vis = unsafe { IsWindowVisible(h) }.as_bool();
        let cloaked = window_cloaked(h);

        // Find the hosted CoreWindow child (absent on bare/orphaned/suspended splash frames).
        // SAFETY: core_cls is NUL-terminated.
        let child = unsafe { FindWindowExW(Some(h), None, pcw(&core_cls), PCWSTR::null()) }
            .unwrap_or_default();
        let child_pid = if child.0.is_null() { 0 } else { window_pid(child) };
        let child_name = process_image_name(child_pid);

        let is_bare = child.0.is_null();
        let is_inactive_prelaunch = (!vis || cloaked != 0) && is_prelaunch_host(&child_name);
        // A visible bare ApplicationFrameWindow (no CoreWindow) is always an empty splash/zombie frame.
        let is_visible_bare = vis && is_bare;
        // A cloaked bare frame can uncloak into a solid accent-color splash when Explorer exits.
        let is_cloaked_bare = cloaked != 0 && is_bare;

        if is_inactive_prelaunch || is_visible_bare || is_cloaked_bare {
            let (w, ht) = window_size(h);
            // SAFETY: asynchronous hide + close on another process's window (never blocks).
            unsafe {
                let _ = ShowWindowAsync(h, SW_HIDE);
                let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
            let label = if child_name.is_empty() {
                format!("ApplicationFrameWindow(bare,clk={cloaked},{w}x{ht})")
            } else {
                format!("ApplicationFrameWindow({child_name},pid={child_pid},clk={cloaked},{w}x{ht})")
            };
            dismissed.push(label);
            if is_inactive_prelaunch && child_pid != 0 && !pending_kill.iter().any(|(p, _)| *p == child_pid) {
                pending_kill.push((child_pid, child_name));
            }
        }
    }

    // 2. Scan top-level Windows.UI.Core.CoreWindow hosts (CrossDeviceResume, SearchHost, etc.).
    let mut after: Option<HWND> = None;
    for _ in 0..64 {
        // SAFETY: core_cls is NUL-terminated.
        let h = unsafe { FindWindowExW(None, after, pcw(&core_cls), PCWSTR::null()) }
            .unwrap_or_default();
        if h.0.is_null() {
            break;
        }
        after = Some(h);

        // SAFETY: h is a valid HWND.
        let vis = unsafe { IsWindowVisible(h) }.as_bool();
        let cloaked = window_cloaked(h);
        if vis && cloaked == 0 {
            continue; // Actively visible on screen right now: leave it alone.
        }
        let pid = window_pid(h);
        let name = process_image_name(pid);
        if !is_prelaunch_host(&name) {
            continue;
        }
        let (w, ht) = window_size(h);
        // SAFETY: asynchronous hide + close.
        unsafe {
            let _ = ShowWindowAsync(h, SW_HIDE);
            let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
        dismissed.push(format!("CoreWindow({name},pid={pid},clk={cloaked},{w}x{ht})"));
        if pid != 0 && !pending_kill.iter().any(|(p, _)| *p == pid) {
            pending_kill.push((pid, name));
        }
    }

    // 3. Give PLM-suspended prelaunch hosts a brief chance to honor WM_CLOSE; terminate if stuck.
    if !pending_kill.is_empty() {
        // SAFETY: brief wait before checking if WM_CLOSE exited the background host.
        unsafe { Sleep(120) };
        let access = PROCESS_ACCESS_RIGHTS(SYNCHRONIZE.0 | PROCESS_TERMINATE.0);
        for (pid, name) in &pending_kill {
            // SAFETY: handle is closed below.
            let Ok(hp) = (unsafe { OpenProcess(access, false, *pid) }) else {
                continue;
            };
            // SAFETY: hp has SYNCHRONIZE and PROCESS_TERMINATE.
            let exited = unsafe { WaitForSingleObject(hp, 0) } == WAIT_OBJECT_0;
            if !exited {
                let _ = unsafe { TerminateProcess(hp, 0) };
                dismissed.push(format!("terminated-prelaunch({name},pid={pid})"));
            }
            // SAFETY: hp was opened above.
            let _ = unsafe { CloseHandle(hp) };
        }
    }

    if !dismissed.is_empty() {
        log(&format!("uwp-cleanup: dismissed before Explorer exit: {}", dismissed.join(", ")));
    }
}

/// Hides and closes any visible, non-minimized bare `ApplicationFrameWindow` (one with no hosted
/// `Windows.UI.Core.CoreWindow` child), which otherwise renders as an empty solid accent-color
/// splash window during or right after Explorer teardown.
pub fn sweep_bare_uwp_splash_frames() -> u32 {
    let afw_cls = to_wide_z("ApplicationFrameWindow");
    let core_cls = to_wide_z("Windows.UI.Core.CoreWindow");
    let mut swept = 0u32;
    let mut after: Option<HWND> = None;
    for _ in 0..64 {
        // SAFETY: afw_cls is NUL-terminated.
        let h = unsafe { FindWindowExW(None, after, pcw(&afw_cls), PCWSTR::null()) }
            .unwrap_or_default();
        if h.0.is_null() {
            break;
        }
        after = Some(h);

        // SAFETY: h is a valid HWND.
        if !unsafe { IsWindowVisible(h) }.as_bool() || unsafe { IsIconic(h) }.as_bool() {
            continue;
        }
        // SAFETY: core_cls is NUL-terminated.
        let child = unsafe { FindWindowExW(Some(h), None, pcw(&core_cls), PCWSTR::null()) }
            .unwrap_or_default();
        if !child.0.is_null() {
            continue; // Real hosted UWP window with live CoreWindow content.
        }
        let (w, ht) = window_size(h);
        let cloaked = window_cloaked(h);
        // SAFETY: asynchronous hide + close on orphaned bare frame.
        unsafe {
            let _ = ShowWindowAsync(h, SW_HIDE);
            let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
        log(&format!(
            "uwp-cleanup: hid bare ApplicationFrameWindow splash (clk={cloaked}, {w}x{ht})"
        ));
        swept += 1;
    }
    swept
}

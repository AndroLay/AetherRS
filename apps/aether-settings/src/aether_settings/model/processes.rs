//! Which programs of ours are running, and closing them.

use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, WPARAM};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::OpenProcess;
use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowThreadProcessId, PostMessageW, WM_CLOSE};
use windows::core::BOOL;

use crate::wide::from_wide;
use crate::aether_settings::model::kinds::LiveSwitch;
use windows::Win32::System::Threading::{
    PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::WindowsAndMessaging::FindWindowW;
use windows::core::{PCWSTR, w};

/// Gracefully post `WM_CLOSE` to top-level windows belonging to `exe_name` so unsaved documents are never lost.
fn close_windows_for_exe(exe_name: &str, exclude_pid: Option<u32>) -> usize {
    let mut pids: Vec<u32> = Vec::new();
    unsafe {
        if let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) {
            let mut pe = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
            if Process32FirstW(snap, &mut pe).is_ok() {
                loop {
                    let pid = pe.th32ProcessID;
                    if exclude_pid != Some(pid) && from_wide(&pe.szExeFile).eq_ignore_ascii_case(exe_name) {
                        pids.push(pid);
                    }
                    if Process32NextW(snap, &mut pe).is_err() {
                        break;
                    }
                }
            }
            let _ = CloseHandle(snap);
        }
    }
    if pids.is_empty() {
        return 0;
    }
    struct Ctx {
        pids: Vec<u32>,
        closed: usize,
    }
    unsafe extern "system" fn cb(hwnd: HWND, lp: LPARAM) -> BOOL {
        let ctx = &mut *(lp.0 as *mut Ctx);
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid != 0 && ctx.pids.contains(&pid) {
            let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
            ctx.closed += 1;
        }
        BOOL(1)
    }
    let mut ctx = Ctx { pids, closed: 0 };
    unsafe {
        let _ = EnumWindows(Some(cb), LPARAM(&mut ctx as *mut Ctx as isize));
    }
    ctx.closed
}

pub(crate) fn terminate_by_name(exe_name: &str) -> usize {
    use windows::Win32::System::Threading::{TerminateProcess, PROCESS_TERMINATE};
    let mut n = 0usize;
    unsafe {
        if let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) {
            let mut pe = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
            if Process32FirstW(snap, &mut pe).is_ok() {
                loop {
                    if from_wide(&pe.szExeFile).eq_ignore_ascii_case(exe_name) {
                        if let Ok(hp) = OpenProcess(PROCESS_TERMINATE, false, pe.th32ProcessID) {
                            if TerminateProcess(hp, 0).is_ok() {
                                n += 1;
                            }
                            let _ = CloseHandle(hp);
                        }
                    }
                    if Process32NextW(snap, &mut pe).is_err() {
                        break;
                    }
                }
            }
            let _ = CloseHandle(snap);
        }
    }
    n
}

/// Desktop shell / background daemon processes owned by the AetherRS desktop shell.
/// Strictly separate from user-facing apps (`USER_APP_PROCESSES`) so switching desktop modes
/// NEVER terminates user documents, file transfers, or recordings.
pub const DESKTOP_SHELL_PROCESSES: &[&str] = &[
    "aetherboot.exe",
    "aethershell.exe",
    "aetherguard.exe",
    "aethergov.exe",
    "aetherisland.exe",
    "aetherwidgets.exe",
];

/// User-facing AetherRS application processes `(exe, display_name)`.
/// Mode switches MUST NEVER close or kill these. Only explicit uninstallation may ask the user
/// to save & close them politely via `WM_CLOSE`.
pub const USER_APP_PROCESSES: &[(&str, &str)] = &[
    ("aetherfiles.exe", "AetherRS File Explorer"),
    ("aethernotepad.exe", "AetherRS Notepad"),
    ("aethercopy.exe", "AetherRS File Transfer"),
    ("aetherrecorder.exe", "AetherRS Sound Recorder"),
    ("aethercam.exe", "AetherRS Camera"),
    ("aetherphotos.exe", "AetherRS Photos"),
    ("aethermedia.exe", "AetherRS Media Player"),
    ("aethertaskmgr.exe", "AetherRS Task Manager"),
    ("aethercleanup.exe", "AetherRS Disk Cleanup"),
    ("aethertools.exe", "AetherRS Daily Tools"),
    ("aethercalc.exe", "AetherRS Calculator"),
    ("aetherclock.exe", "AetherRS Clock"),
    ("aethercalendar.exe", "Aether Calendar"),
    ("aethersnip.exe", "AetherRS Snipping Tool"),
    ("aethervolmixer.exe", "AetherRS Volume Mixer"),
    ("aetheradmin.exe", "AetherRS System Tools"),
    ("aethersearch.exe", "AetherRS Fast File Search"),
    ("aetherstore.exe", "AetherRS Store"),
    ("aethersettings.exe", "AetherRS Settings"),
];

/// Returns `(exe, display_name)` for each user-facing AetherRS app currently running.
pub fn running_user_apps(exclude_self: bool) -> Vec<(&'static str, &'static str)> {
    let my_pid = std::process::id();
    let mut found: Vec<(&'static str, &'static str)> = Vec::new();
    unsafe {
        if let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) {
            let mut pe = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
            if Process32FirstW(snap, &mut pe).is_ok() {
                loop {
                    let pid = pe.th32ProcessID;
                    if !(exclude_self && pid == my_pid) {
                        let name = from_wide(&pe.szExeFile);
                        if let Some(&pair) = USER_APP_PROCESSES.iter().find(|(exe, _)| name.eq_ignore_ascii_case(exe)) {
                            if !found.iter().any(|(e, _)| e.eq_ignore_ascii_case(pair.0)) {
                                found.push(pair);
                            }
                        }
                    }
                    if Process32NextW(snap, &mut pe).is_err() {
                        break;
                    }
                }
            }
            let _ = CloseHandle(snap);
        }
    }
    found
}

/// Politely asks all open user-facing AetherRS apps to close via `WM_CLOSE` and waits up to
/// `timeout_ms`. NEVER calls `TerminateProcess` on user apps — returns whichever apps stayed open
/// (e.g. unsaved Notepad prompt or active File Transfer / Sound Recorder).
pub fn close_user_apps_gracefully(exclude_self: bool, timeout_ms: u64) -> Vec<(&'static str, &'static str)> {
    let skip_pid = exclude_self.then(std::process::id);
    let open = running_user_apps(exclude_self);
    if open.is_empty() {
        return open;
    }
    for (exe, _) in &open {
        let _ = close_windows_for_exe(exe, skip_pid);
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(timeout_ms);
    loop {
        let still = running_user_apps(exclude_self);
        if still.is_empty() || std::time::Instant::now() >= deadline {
            return still;
        }
        std::thread::sleep(std::time::Duration::from_millis(150));
    }
}

/// Restore normal Windows desktop & taskbar FIRST, then cleanly stop ONLY desktop shell daemons
/// (`aethershell`, `aetherboot`, `aetherisland`, `aetherwidgets`, `aethergov`, `aetherguard`, and
/// optionally `aetherwall`). Open user apps (`USER_APP_PROCESSES`) are NEVER closed or killed.
pub fn stop_desktop_shell_only(dir: &Path, stop_livewall: bool) -> (usize, bool) {
    use windows::Win32::System::Threading::{TerminateProcess, PROCESS_TERMINATE};
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let my_pid = std::process::id();
    let mut stopped = 0usize;

    // Signal aetherboot.exe that this is an intentional stop so it immediately restores
    // Windows Explorer instead of treating a short session as a crash-restart.
    let _ = crate::reg::set_our_dword("StopRequested", 1);

    // 1. Release AetherRS shell cleanly first so "Progman" is freed for Windows explorer.exe
    //    (and aetherboot.exe immediately starts explorer.exe & waits for Shell_TrayWnd).
    let shell_exe = dir.join("aethershell.exe");
    if is_process_running("aethershell.exe") {
        if shell_exe.is_file() {
            if let Ok(mut child) = aether_core::start::Command::new(&shell_exe)
                .arg("--exit")
                .current_dir(dir)
                .creation_flags(CREATE_NO_WINDOW)
                .spawn()
            {
                let _ = child.wait();
            }
            for _ in 0..25 {
                if !is_process_running("aethershell.exe") {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
        }
        // Only if aethershell.exe hung while holding Progman, terminate it so explorer.exe can claim the desktop.
        if is_process_running("aethershell.exe") && !explorer_taskbar_ready() {
            let _ = terminate_by_name("aethershell.exe");
        }
        stopped += 1;
    }

    // 2. Restore normal Windows Explorer & wait until desktop + taskbar (Shell_TrayWnd) are visibly back
    //    BEFORE stopping any remaining AetherRS shell daemons. Retry once if Explorer was slow to claim Progman.
    if !explorer_taskbar_ready() {
        if is_process_running("aetherboot.exe") {
            for _ in 0..20 {
                if explorer_taskbar_ready() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
        }
        for _attempt in 0..2 {
            if explorer_taskbar_ready() {
                break;
            }
            // If explorer.exe is already starting (e.g. launched by aetherboot.exe), wait for its
            // taskbar instead of spawning a second explorer.exe that opens a stray File Explorer window.
            if is_process_running("explorer.exe") {
                for _ in 0..25 {
                    std::thread::sleep(std::time::Duration::from_millis(160));
                    if explorer_taskbar_ready() {
                        break;
                    }
                }
                if explorer_taskbar_ready() {
                    break;
                }
            }
            let exp_path = std::env::var("SystemRoot")
                .map(|r| PathBuf::from(r).join("explorer.exe"))
                .ok()
                .filter(|p| p.is_file())
                .unwrap_or_else(|| PathBuf::from("explorer.exe"));
            aether_core::proc::run(None, &exp_path, &aether_core::proc::PLAIN);
            for _ in 0..40 {
                std::thread::sleep(std::time::Duration::from_millis(200));
                if explorer_taskbar_ready() {
                    break;
                }
            }
        }
    }
    let explorer_ok = explorer_taskbar_ready() || is_explorer_shell() || is_process_running("explorer.exe");

    // 3. Wait for aetherboot.exe to finish observing StopRequested=1 and exit cleanly BEFORE clearing
    //    StopRequested (prevents aetherboot from misinterpreting a fast mode switch as a crash-restart).
    for _ in 0..20 {
        if !is_process_running("aetherboot.exe") {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }

    let gov_exe = dir.join("aethergov.exe");
    if is_process_running("aethergov.exe") && gov_exe.is_file() {
        let _ = aether_core::start::Command::new(&gov_exe)
            .arg("restore")
            .current_dir(dir)
            .creation_flags(CREATE_NO_WINDOW)
            .output();
    }

    if stop_livewall && is_process_running("aetherwall.exe") {
        let _ = close_windows_for_exe("aetherwall.exe", Some(my_pid));
        for _ in 0..10 {
            if !is_process_running("aetherwall.exe") {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(120));
        }
    }

    // Stop ONLY desktop shell daemons (never user apps!).
    unsafe {
        if let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) {
            let mut pe = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
            if Process32FirstW(snap, &mut pe).is_ok() {
                loop {
                    let pid = pe.th32ProcessID;
                    let name = from_wide(&pe.szExeFile);
                    let is_shell_daemon = DESKTOP_SHELL_PROCESSES.iter().any(|r| name.eq_ignore_ascii_case(r))
                        || (stop_livewall && name.eq_ignore_ascii_case("aetherwall.exe"));
                    if pid != my_pid && is_shell_daemon {
                        if let Ok(hp) = OpenProcess(PROCESS_TERMINATE, false, pid) {
                            if TerminateProcess(hp, 0).is_ok() {
                                stopped += 1;
                            }
                            let _ = CloseHandle(hp);
                        }
                    }
                    if Process32NextW(snap, &mut pe).is_err() {
                        break;
                    }
                }
            }
            let _ = CloseHandle(snap);
        }
    }

    let _ = crate::reg::delete_value(crate::reg::OUR_KEY, "StopRequested");
    aether_shell_core::takeover::apps_triggers::stop();
    invalidate_shell_cache();
    (stopped, explorer_ok)
}

pub(crate) fn stop_all_aether_safely(dir: &Path) -> String {
    let (stopped, explorer_ok) = stop_desktop_shell_only(dir, true);
    aether_shell_core::takeover::to_windows::leave_shortcuts();
    let desk = if explorer_ok {
        "The Windows desktop is back"
    } else {
        "started Windows Explorer"
    };
    if stopped == 0 {
        format!("{desk} · AetherRS desktop was off already")
    } else {
        format!("{desk} · AetherRS desktop is off (open apps stayed open)")
    }
}

pub(crate) fn is_process_running(exe_name: &str) -> bool {
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return false;
        };
        let mut pe = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut found = false;
        if Process32FirstW(snap, &mut pe).is_ok() {
            loop {
                if from_wide(&pe.szExeFile).eq_ignore_ascii_case(exe_name) {
                    found = true;
                    break;
                }
                if Process32NextW(snap, &mut pe).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
        found
    }
}

type Switches = std::cell::RefCell<std::collections::HashMap<LiveSwitch, (std::time::Instant, bool)>>;
type ShellRuns = std::cell::Cell<(Option<std::time::Instant>, bool)>;

thread_local! {
    static LIVE_SW_CACHE: Switches = std::cell::RefCell::new(std::collections::HashMap::new());
    static SHELL_RUN_CACHE: ShellRuns = const { std::cell::Cell::new((None, false)) };
}

/// The switches as they were a moment ago; asking Windows for each of them while drawing would be slow.
pub(crate) fn switches_lately<R>(f: impl FnOnce(&Switches) -> R) -> R {
    LIVE_SW_CACHE.with(f)
}

/// Whether the shell ran a moment ago.
pub(crate) fn shell_lately<R>(f: impl FnOnce(&ShellRuns) -> R) -> R {
    SHELL_RUN_CACHE.with(f)
}

pub(crate) fn invalidate_shell_cache() {
    SHELL_RUN_CACHE.with(|c| c.set((None, false)));
    LIVE_SW_CACHE.with(|c| c.borrow_mut().clear());
}

pub(crate) fn explorer_taskbar_ready() -> bool {
    if !is_explorer_shell() {
        return false;
    }
    let tray = unsafe { FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()).unwrap_or_default() };
    !tray.0.is_null()
}

pub(crate) fn is_explorer_shell() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{GetShellWindow, GetWindowThreadProcessId};
    unsafe {
        let sw = GetShellWindow();
        if sw.0.is_null() {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(sw, Some(&mut pid));
        if pid == 0 {
            return false;
        }
        let Ok(hp) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return false;
        };
        let mut buf = [0u16; 512];
        let mut n = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(hp, PROCESS_NAME_WIN32, windows::core::PWSTR(buf.as_mut_ptr()), &mut n).is_ok();
        let _ = CloseHandle(hp);
        if !ok {
            return false;
        }
        let path = String::from_utf16_lossy(&buf[..n as usize]);
        path.rsplit('\\').next().is_some_and(|f| f.eq_ignore_ascii_case("explorer.exe"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_daemons_and_user_apps_never_overlap() {
        for &shell in DESKTOP_SHELL_PROCESSES {
            assert!(
                !USER_APP_PROCESSES.iter().any(|(u, _)| u.eq_ignore_ascii_case(shell)),
                "desktop daemon {shell} must not be in USER_APP_PROCESSES"
            );
        }
        for app in aether_shell_core::programs::apps::ALL_APPS {
            assert!(
                USER_APP_PROCESSES.iter().any(|(u, _)| u.eq_ignore_ascii_case(app.exe)),
                "user app {} missing from USER_APP_PROCESSES",
                app.exe
            );
            assert!(
                !DESKTOP_SHELL_PROCESSES.iter().any(|s| s.eq_ignore_ascii_case(app.exe)),
                "user app {} must NEVER be in DESKTOP_SHELL_PROCESSES",
                app.exe
            );
        }
        for must_keep in ["aetherfiles.exe", "aethertools.exe", "aethersettings.exe", "aethernotepad.exe", "aethercopy.exe", "aetherrecorder.exe"] {
            assert!(USER_APP_PROCESSES.iter().any(|(u, _)| u.eq_ignore_ascii_case(must_keep)));
            assert!(!DESKTOP_SHELL_PROCESSES.iter().any(|s| s.eq_ignore_ascii_case(must_keep)));
        }
    }
}

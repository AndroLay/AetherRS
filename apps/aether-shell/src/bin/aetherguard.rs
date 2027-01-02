//! Watches the shell. Exit code 0 ends the watch; a crash is written to `crash.log`, the Windows taskbar is shown and
//! the shell is started again (at most 3 times in 2 minutes).

#![windows_subsystem = "windows"]

use std::time::Duration;

use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE};
use windows::Win32::Storage::FileSystem::SYNCHRONIZE;
use windows::Win32::System::SystemInformation::{GetTickCount64, GetWindowsDirectoryW};
use windows::Win32::System::Memory::{GetProcessHeap, HeapCompact, HEAP_FLAGS};
use windows::Win32::System::Threading::{
    CreateMutexW, CreateProcessW, GetExitCodeProcess, OpenProcess,
    WaitForSingleObject, INFINITE, PROCESS_ACCESS_RIGHTS,
    PROCESS_CREATION_FLAGS, PROCESS_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION, STARTUPINFOW,
};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, ShowWindowAsync, SW_SHOWNA};

use aether_core::log::exe_dir;
use aether_core::wide::{pcw, to_wide_z};

/// Name of the mutex that allows only one guard.
const MUTEX_NAME: &str = "AetherRSGuardSingleInstance";
/// Class of the Windows taskbar, shown while the shell is dead.
const TRAY_CLASS: &str = "Shell_TrayWnd";
/// Length of the window in which restarts are counted: 2 minutes.
const WINDOW_MS: u32 = 120_000;
/// Most restarts within that window.
const MAX_RESTARTS: u32 = 3;
/// Pause before the shell is started again.
const RESTART_DELAY_MS: u64 = 1500;

/// The pid from the command line: the first digits (after spaces). 0 on failure.
fn parse_pid() -> u32 {
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let line = args.join(" ");
    let digits: String = line
        .trim_start()
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    digits.parse::<u32>().unwrap_or(0)
}

/// Runs `"<exe>" --guarded` (plus `--safe-mode` on repeated crashes) with `dir` as its working folder.
/// The thread handle is closed right away. `None` on failure.
fn launch(exe: &str, dir: &str, safe_mode: bool) -> Option<HANDLE> {
    let app = to_wide_z(exe);
    let mut cl = if safe_mode {
        to_wide_z(&format!("\"{}\" --guarded --safe-mode", exe))
    } else {
        to_wide_z(&format!("\"{}\" --guarded", exe))
    };
    let cwd = to_wide_z(dir);
    let mut si: STARTUPINFOW = unsafe { std::mem::zeroed() };
    si.cb = std::mem::size_of::<STARTUPINFOW>() as u32;
    let mut pi: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
    let ok = unsafe {
        CreateProcessW(
            pcw(&app),
            Some(PWSTR(cl.as_mut_ptr())),
            None,
            None,
            false,
            PROCESS_CREATION_FLAGS(0),
            None,
            pcw(&cwd),
            &si,
            &mut pi,
        )
    };
    if ok.is_err() {
        return None;
    }
    unsafe {
        let _ = CloseHandle(pi.hThread);
    }
    Some(pi.hProcess)
}

/// Shows the Windows taskbar again when its window exists; returns `true` if `Shell_TrayWnd` was found.
fn show_tray(cls: &[u16]) -> bool {
    if let Ok(tray) = unsafe { FindWindowW(pcw(cls), PCWSTR::null()) } {
        if !tray.0.is_null() {
            unsafe {
                let _ = ShowWindowAsync(tray, SW_SHOWNA);
            }
            return true;
        }
    }
    false
}

/// Ensures the user is never left without a taskbar/shell when the guard gives up.
fn ensure_explorer(cls: &[u16]) {
    if show_tray(cls) {
        return;
    }
    let mut buf = [0u16; 260];
    let n = unsafe { GetWindowsDirectoryW(Some(&mut buf)) } as usize;
    let win_dir = if n > 0 && n < buf.len() {
        String::from_utf16_lossy(&buf[..n])
    } else {
        std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into())
    };
    let exe = format!("{}\\explorer.exe", win_dir.trim_end_matches('\\'));
    let app = to_wide_z(&exe);
    let mut cl = to_wide_z(&format!("\"{exe}\""));
    let mut si: STARTUPINFOW = unsafe { std::mem::zeroed() };
    si.cb = std::mem::size_of::<STARTUPINFOW>() as u32;
    let mut pi: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
    let ok = unsafe {
        CreateProcessW(
            pcw(&app),
            Some(PWSTR(cl.as_mut_ptr())),
            None,
            None,
            false,
            PROCESS_CREATION_FLAGS(0),
            None,
            PCWSTR::null(),
            &si,
            &mut pi,
        )
    };
    if ok.is_ok() {
        unsafe {
            let _ = CloseHandle(pi.hThread);
            let _ = CloseHandle(pi.hProcess);
        }
    }
}

fn main() {
    aether_core::crash::install_crash_hook("aetherguard");
    // The shortcuts of the mode "Apps only": without the shell there is nothing else to guard.
    if std::env::args().nth(1).is_some_and(|a| a == "triggers") {
        std::process::exit(aether_shell_core::takeover::apps_triggers::run());
    }
    // Only one guard: leave without doing anything when another one runs.
    let mname = to_wide_z(MUTEX_NAME);
    let mtx = unsafe { CreateMutexW(None, false, pcw(&mname)) };
    let last = unsafe { GetLastError() };
    if last == ERROR_ALREADY_EXISTS {
        return;
    }

    let dir = exe_dir();
    let exe_s = dir.join("aethershell.exe").to_string_lossy().into_owned();
    let dir_s = dir.to_string_lossy().into_owned();
    let tray_cls = to_wide_z(TRAY_CLASS);

    // The process to watch (pid from the arguments). If it can't be opened there is nothing to watch.
    let pid = parse_pid();
    let mut p: Option<HANDLE> = None;
    if pid != 0 {
        let access = PROCESS_ACCESS_RIGHTS(SYNCHRONIZE.0 | PROCESS_QUERY_LIMITED_INFORMATION.0);
        p = unsafe { OpenProcess(access, false, pid) }.ok();
    }

    // Compact freed startup heap blocks without forcing pages into Windows Memory Compression.
    unsafe {
        if let Ok(heap) = GetProcessHeap() {
            let _ = HeapCompact(heap, HEAP_FLAGS(0));
        }
    }

    let mut restarts: u32 = 0;
    let mut window_start: u64 = unsafe { GetTickCount64() };
    while let Some(ph) = p {
        let mut code: u32 = 0;
        unsafe {
            let _ = WaitForSingleObject(ph, INFINITE);
            let _ = GetExitCodeProcess(ph, &mut code);
            let _ = CloseHandle(ph);
        }
        if code == 0 {
            break; // normal exit (e.g. "Exit AetherRS" in the menu): the guard stops too
        }

        let now = unsafe { GetTickCount64() };
        if now.saturating_sub(window_start) > u64::from(WINDOW_MS) {
            restarts = 0;
            window_start = unsafe { GetTickCount64() };
        }
        restarts += 1;
        // v3.1 Watchdog Safe Mode contract: on repeated crash (>= 2 within 2 minutes), restart with
        // temporary `--safe-mode` runtime override (external add-ons rejected, default Look override,
        // zero mutation of permanent user config).
        let use_safe_mode = restarts >= 2;
        let mode = if use_safe_mode { " [safe mode]" } else { "" };
        aether_core::crash::note(format_args!("the shell ended with 0x{code:08X}, restart no. {restarts}{mode}"));
        let _ = show_tray(&tray_cls);
        if restarts > MAX_RESTARTS {
            aether_shell_core::devices::screen_tint::neutral_after_shell();
            ensure_explorer(&tray_cls);
            break; // give up; the Windows taskbar stays visible
        }

        std::thread::sleep(Duration::from_millis(RESTART_DELAY_MS));
        match launch(&exe_s, &dir_s, use_safe_mode) {
            Some(h) => p = Some(h),
            None => {
                aether_shell_core::devices::screen_tint::neutral_after_shell();
                ensure_explorer(&tray_cls);
                break;
            }
        }
    }

    if let Ok(h) = mtx {
        unsafe {
            let _ = CloseHandle(h);
        }
    }
}

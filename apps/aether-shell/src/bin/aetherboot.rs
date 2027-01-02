//! Starts AetherRS at sign-in when it replaces the Windows desktop completely, watches the shell, and brings back
//! Explorer when needed. `HKCU\...\Winlogon\Shell` is only written in `start_explorer` and in the one-time trial in
//! `main`; those writes are off (`WINLOGON_WRITE_ENABLED = false`) and must never be reached from a test.

#![windows_subsystem = "windows"]

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, ERROR_NO_MORE_ITEMS, ERROR_SUCCESS, GetLastError, HANDLE, HWND, LPARAM,
    WAIT_OBJECT_0, WAIT_TIMEOUT, WPARAM,
};
use windows::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_SYSTEM, SYNCHRONIZE,
};
use windows::Win32::System::Com::{COINIT, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx};
use windows::Win32::System::Memory::{GetProcessHeap, HEAP_FLAGS, HeapCompact};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_SET_VALUE, KEY_WOW64_32KEY, KEY_WOW64_64KEY,
    REG_EXPAND_SZ, REG_SAM_FLAGS, REG_SZ, RRF_RT_REG_BINARY, RegCloseKey, RegDeleteValueW, RegEnumValueW, RegGetValueW,
    RegOpenKeyExW,
};
use windows::Win32::System::SystemInformation::{GetTickCount64, GetWindowsDirectoryW};
use windows::Win32::System::Threading::{
    CreateMutexW, CreateProcessW, GetExitCodeProcess, INFINITE, OpenProcess, PROCESS_ACCESS_RIGHTS,
    PROCESS_CREATION_FLAGS, PROCESS_INFORMATION, PROCESS_NAME_FORMAT, PROCESS_QUERY_INFORMATION,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE, PROCESS_VM_READ, QueryFullProcessImageNameW, STARTUPINFOW,
    Sleep, TerminateProcess, WaitForSingleObject,
};
use windows::Win32::System::WindowsProgramming::QueryUnbiasedInterruptTime;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, RegisterHotKey, VK_BACK, VK_SHIFT,
};
use windows::Win32::UI::Shell::{
    CSIDL_COMMON_STARTUP, CSIDL_STARTUP, SHGFP_TYPE_CURRENT, SHGetFolderPathW, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, FindWindowW, GetShellWindow, GetSystemMetrics, GetWindowThreadProcessId, IsWindow, IsWindowVisible,
    MSG, PostMessageW, SMTO_ABORTIFHUNG, SM_CLEANBOOT, SM_SHUTTINGDOWN, SW_SHOWNA, SW_SHOWNORMAL, SendMessageTimeoutW,
    ShowWindowAsync, WM_CLOSE, WM_HOTKEY, WM_USER,
};
use windows::core::{PCWSTR, PWSTR};
use aether_core::log::{boot_log_path, exe_dir, log};
use aether_core::reg::{self, OUR_KEY};
use aether_core::wide::{from_wide, pcw, to_wide_z};
use aether_schema::vdfile::w12_vd_parse_next;
use aether_shell_core::takeover::restart::{Ended, Next, OneApp, Patience, Restarts, Try, Wait};
use aether_shell_core::takeover::watch::{answers, Seen, startup, startup_log, STARTUP_LOG_MS, Watch};
use aether_shell_core::takeover::WM_W12_TAKEOVER;

/// Only used to read and write `Winlogon\Shell` in HKCU.
const WINLOGON: &str = r"Software\Microsoft\Windows NT\CurrentVersion\Winlogon";
/// Writing `Winlogon\Shell` is switched off. Don't turn it on without the project owner's consent.
const WINLOGON_WRITE_ENABLED: bool = false;
const CV: &str = r"Software\Microsoft\Windows\CurrentVersion";
/// Name of the mutex that allows only one instance.
const MUTEX_NAME: &str = "AetherRSBootSingleInstance";
/// Window class of the AetherRS shell.
const SHELL_CLASS: &str = "AetherRSShellMsg";
/// Window class of Explorer's taskbar.
const TRAY_CLASS: &str = "Shell_TrayWnd";
/// Set by the emergency shortcut: no other shell is started, Windows takes over.
/// 1 = the shell was asked to leave, 2 = it did not and may be ended.
static GO_BACK: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

fn go_back_asked() -> bool {
    GO_BACK.load(std::sync::atomic::Ordering::SeqCst) != 0
}

/// `WM_USER + 436`: switch to AetherRS completely.
const MSG_SWITCH: u32 = WM_USER + 436;

fn del_value(sub: &str, name: &str) {
    let _ = reg::delete_value(sub, name);
}

/// `StartupApproved\<sub>`: an odd first byte means disabled. HKCU is checked, then HKLM; `false` when either one
/// disables the entry.
fn approved(sub: &str, name: &str) -> bool {
    let path = to_wide_z(&format!(r"{}\Explorer\StartupApproved\{}", CV, sub));
    let nm = to_wide_z(name);
    for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        let mut b = [0u8; 16];
        let mut cb: u32 = b.len() as u32;
        let rc = unsafe {
            RegGetValueW(
                root,
                pcw(&path),
                pcw(&nm),
                RRF_RT_REG_BINARY,
                None,
                Some(b.as_mut_ptr() as *mut c_void),
                Some(&mut cb),
            )
        };
        if rc == ERROR_SUCCESS && cb > 0 && (b[0] & 1) != 0 {
            return false;
        }
    }
    true
}

/// Substring search that ignores case.
fn is_ours(s: &str) -> bool {
    let low = s.to_lowercase();
    low.contains("aethershell.exe") || low.contains("aetherboot.exe") || low.contains("aetherguard.exe")
}

/// A small replacement for `ExpandEnvironmentStringsW`: replaces `%NAME%` with the environment variable. Unknown
/// names are left as they are.
fn expand_env(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    loop {
        let Some(a) = rest.find('%') else { break };
        let after = &rest[a + 1..];
        let Some(b) = after.find('%') else { break };
        out.push_str(&rest[..a]);
        let name = &after[..b];
        match std::env::var(name) {
            Ok(v) if !name.is_empty() => out.push_str(&v),
            _ => {
                out.push('%');
                out.push_str(name);
                out.push('%');
            }
        }
        rest = &after[b + 1..];
    }
    out.push_str(rest);
    out
}

/// Wraps `CreateProcessW` (flags 0). Gives `hProcess`; `hThread` is closed right away. On failure `Err` holds the
/// Win32 error for the log. `app` = lpApplicationName (`None` = NULL), `cwd` = lpCurrentDirectory (`None` = inherit).
fn create_process(app: Option<&str>, cmd: &str, cwd: Option<&Path>) -> Result<HANDLE, u32> {
    let app_w = app.map(to_wide_z);
    let cwd_w = cwd.map(|p| to_wide_z(&p.to_string_lossy()));
    let mut cmd_w = to_wide_z(cmd);
    let app_p = app_w.as_ref().map_or(PCWSTR::null(), |v| pcw(v));
    let cwd_p = cwd_w.as_ref().map_or(PCWSTR::null(), |v| pcw(v));
    let mut si: STARTUPINFOW = unsafe { std::mem::zeroed() };
    si.cb = std::mem::size_of::<STARTUPINFOW>() as u32;
    let mut pi: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
    let res = unsafe {
        CreateProcessW(
            app_p,
            Some(PWSTR(cmd_w.as_mut_ptr())),
            None,
            None,
            false.into(),
            PROCESS_CREATION_FLAGS(0),
            None,
            cwd_p,
            &si,
            &mut pi,
        )
    };
    match res {
        Ok(()) => {
            unsafe {
                let _ = CloseHandle(pi.hThread);
            }
            Ok(pi.hProcess)
        }
        Err(_) => Err(unsafe { GetLastError() }.0),
    }
}

/// Starts one Run/RunOnce entry, then waits 150 ms.
fn launch(what: &str, cmdline: &str) {
    let ex = expand_env(cmdline);
    match create_process(None, &ex, None) {
        Ok(h) => {
            unsafe {
                let _ = CloseHandle(h);
            }
            log(&format!("startup: {}", what));
        }
        Err(code) => log(&format!("startup FAILED ({}): {} = {}", code, what, ex)),
    }
    unsafe { Sleep(150) };
}

/// The `Run` or `RunOnce` entries of one hive. A `RunOnce` entry is deleted before it runs, except names that start
/// with `!` (deleted afterwards); names with `*` are skipped. `Run` entries only run when `StartupApproved` allows
/// them.
fn run_key(root: HKEY, wow: REG_SAM_FLAGS, approved_sub: &str, once: bool) {
    let path = to_wide_z(&format!(r"{}\{}", CV, if once { "RunOnce" } else { "Run" }));
    let access = REG_SAM_FLAGS(KEY_READ.0 | wow.0 | if once { KEY_SET_VALUE.0 } else { 0 });
    let mut k = HKEY::default();
    if unsafe { RegOpenKeyExW(root, pcw(&path), Some(0), access, &mut k) } != ERROR_SUCCESS {
        return;
    }
    const MAXV: usize = 64;
    let mut entries: Vec<(Vec<u16>, Vec<u16>)> = Vec::new();
    let mut i: u32 = 0;
    while entries.len() < MAXV {
        let mut name = vec![0u16; 260];
        let mut data = vec![0u16; 1024];
        let mut cn: u32 = name.len() as u32;
        let mut cd: u32 = (data.len() * 2 - 2) as u32;
        let mut ty: u32 = 0;
        let rc = unsafe {
            RegEnumValueW(
                k,
                i,
                Some(PWSTR(name.as_mut_ptr())),
                &mut cn,
                None,
                Some(&mut ty as *mut u32),
                Some(data.as_mut_ptr() as *mut u8),
                Some(&mut cd as *mut u32),
            )
        };
        i += 1;
        if rc == ERROR_NO_MORE_ITEMS {
            break;
        }
        if rc != ERROR_SUCCESS || (ty != REG_SZ.0 && ty != REG_EXPAND_SZ.0) || name[0] == 0 {
            continue;
        }
        let end = ((cd / 2) as usize).min(data.len() - 1);
        data[end] = 0;
        entries.push((name, data));
    }
    for (name_buf, data_buf) in &entries {
        let name = from_wide(name_buf);
        let cmd = from_wide(data_buf);
        if is_ours(&cmd) || cmd.is_empty() {
            continue;
        }
        if once {
            if name.starts_with('*') {
                continue; // Safe Mode only
            }
            let deferred = name.starts_with('!');
            if !deferred {
                let _ = unsafe { RegDeleteValueW(k, pcw(name_buf)) };
            }
            launch(&name, &cmd);
            if deferred {
                let _ = unsafe { RegDeleteValueW(k, pcw(name_buf)) };
            }
        } else if approved(approved_sub, &name) {
            launch(&name, &cmd);
        }
    }
    unsafe {
        let _ = RegCloseKey(k);
    }
}

/// Files in the Startup folder that are allowed (`StartupFolder`). Folders, hidden files and system files are
/// skipped, and so are `desktop.ini` and `AetherRS.lnk`.
fn run_folder(csidl: u32) {
    let mut buf = [0u16; 260];
    let hr = unsafe { SHGetFolderPathW(None, csidl as i32, None, SHGFP_TYPE_CURRENT.0 as u32, &mut buf) };
    if hr.is_err() {
        return;
    }
    let dir = PathBuf::from(from_wide(&buf));
    let Ok(rd) = std::fs::read_dir(&dir) else {
        return;
    };
    let skip = FILE_ATTRIBUTE_DIRECTORY.0 | FILE_ATTRIBUTE_HIDDEN.0 | FILE_ATTRIBUTE_SYSTEM.0;
    let dir_w = to_wide_z(&dir.to_string_lossy());
    for ent in rd.flatten() {
        let attrs = ent
            .metadata()
            .map(|m| std::os::windows::fs::MetadataExt::file_attributes(&m))
            .unwrap_or(0);
        if attrs & skip != 0 {
            continue;
        }
        let name = ent.file_name().to_string_lossy().into_owned();
        if name.eq_ignore_ascii_case("desktop.ini") || name.eq_ignore_ascii_case("AetherRS.lnk") {
            continue;
        }
        if !approved("StartupFolder", &name) {
            continue;
        }
        let full = dir.join(&name).to_string_lossy().into_owned();
        let full_w = to_wide_z(&full);
        let r = unsafe {
            ShellExecuteW(
                None,
                PCWSTR::null(),
                pcw(&full_w),
                PCWSTR::null(),
                pcw(&dir_w),
                SW_SHOWNORMAL,
            )
        };
        let code = r.0 as isize;
        if code > 32 {
            log(&format!("startup: {}", name));
        } else {
            log(&format!("startup FAILED ({}): {}", code as i32, full));
        }
        unsafe { Sleep(150) };
    }
}

fn run_startup_items() {
    run_key(HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY, "Run", false);
    run_key(HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY, "Run32", false);
    run_key(HKEY_CURRENT_USER, REG_SAM_FLAGS(0), "Run", false);
    run_key(HKEY_CURRENT_USER, REG_SAM_FLAGS(0), "Run", true);
    run_folder(CSIDL_COMMON_STARTUP);
    run_folder(CSIDL_STARTUP);
}

/// `FindWindowW(class, NULL)`: `Some` when a window of that class exists.
fn find_window(class: &str) -> Option<HWND> {
    let cls = to_wide_z(class);
    match unsafe { FindWindowW(pcw(&cls), PCWSTR::null()) } {
        Ok(h) if !h.0.is_null() => Some(h),
        _ => None,
    }
}

/// Does the desktop (shell) window belong to `explorer.exe`?
fn explorer_is_shell() -> bool {
    let sw = unsafe { GetShellWindow() };
    if sw.0.is_null() {
        return false;
    }
    let mut pid: u32 = 0;
    unsafe { GetWindowThreadProcessId(sw, Some(&mut pid as *mut u32)) };
    let h = match unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) } {
        Ok(h) => h,
        Err(_) => return false,
    };
    let mut buf = [0u16; 260];
    let mut n: u32 = buf.len() as u32;
    let mut r = false;
    let ok = unsafe {
        QueryFullProcessImageNameW(h, PROCESS_NAME_FORMAT(0), PWSTR(buf.as_mut_ptr()), &mut n)
    };
    if ok.is_ok() {
        let p = from_wide(&buf);
        let base = p.rsplit('\\').next().unwrap_or("");
        r = base.eq_ignore_ascii_case("explorer.exe");
    }
    let _ = unsafe { CloseHandle(h) };
    r
}

/// Runs `"<aethershell.exe>" --shell` with the program folder as its working folder. Gives the process handle; a
/// failure is logged.
fn start_shell() -> Option<HANDLE> {
    let dir = exe_dir();
    let exe = dir.join("aethershell.exe");
    let exe_s = exe.to_string_lossy().into_owned();
    let cl = format!("\"{}\" --shell", exe_s);
    match create_process(Some(&exe_s), &cl, Some(&dir)) {
        Ok(h) => Some(h),
        Err(code) => {
            log(&format!("aethershell.exe could not be started ({})", code));
            None
        }
    }
}

/// A shell that is already running is watched, not started again. Without this the second instance would leave
/// through the mutex with code 0, which reads as "closed by the user".
fn adopt_running_shell() -> Option<HANDLE> {
    let w = find_window(SHELL_CLASS)?;
    let mut pid: u32 = 0;
    let tid = unsafe { GetWindowThreadProcessId(w, Some(&mut pid as *mut u32)) };
    if tid == 0 || pid == 0 {
        return None;
    }
    let access = PROCESS_ACCESS_RIGHTS(SYNCHRONIZE.0 | PROCESS_QUERY_INFORMATION.0 | PROCESS_VM_READ.0 | PROCESS_TERMINATE.0);
    match unsafe { OpenProcess(access, false, pid) } {
        Ok(p) => {
            log(&format!("watching the shell that is already running (pid {})", pid));
            if !explorer_is_shell() {
                // It may have begun beside Explorer, which is gone. A shell that is the desktop already ignores this.
                // SAFETY: our own window. Posted: becoming the desktop needs calls that a sent message does not allow.
                let _ = unsafe { PostMessageW(Some(w), WM_W12_TAKEOVER, WPARAM(2), LPARAM(0)) };
            }
            Some(p)
        }
        Err(_) => None,
    }
}

/// Brings back the windows hidden by virtual desktops, from `vdesk-hidden.txt`. Broken lines are skipped; the file is
/// deleted after reading.
fn restore_hidden_windows() {
    use std::io::Read;
    let path = exe_dir().join("vdesk-hidden.txt");
    let file = match std::fs::File::open(&path) {
        Ok(f) => f,
        Err(_) => return,
    };
    let mut data: Vec<u8> = Vec::new();
    // At most 16 KB; a failed read counts as 0 bytes.
    if file.take(16 * 1024).read_to_end(&mut data).is_err() {
        data.clear();
    }
    let mut cur: &[u8] = &data;
    loop {
        let mut hv: u64 = 0;
        let mut pid: u32 = 0;
        if w12_vd_parse_next(&mut cur, &mut hv, &mut pid) {
            let h = HWND(hv as usize as *mut c_void);
            let alive = unsafe { IsWindow(Some(h)) }.as_bool();
            if alive {
                let mut wp: u32 = 0;
                let tid = unsafe { GetWindowThreadProcessId(h, Some(&mut wp as *mut u32)) };
                let visible = unsafe { IsWindowVisible(h) }.as_bool();
                if tid != 0 && wp == pid && !visible {
                    unsafe {
                        let _ = ShowWindowAsync(h, SW_SHOWNA);
                    }
                }
            }
        } else {
            // Broken line: skip past the next '\n'; stop when there is none.
            match cur.iter().position(|&b| b == b'\n') {
                Some(k) => cur = &cur[k + 1..],
                None => break,
            }
        }
    }
    let _ = std::fs::remove_file(&path);
}

/// The Windows folder, falling back to `SystemRoot` / `C:\Windows` if `GetWindowsDirectoryW` fails.
fn windows_dir() -> String {
    let mut buf = [0u16; 260];
    let n = unsafe { GetWindowsDirectoryW(Some(&mut buf[..])) } as usize;
    if n > 0 {
        let s = from_wide(&buf[..n.min(buf.len())]);
        if !s.is_empty() {
            return s;
        }
    }
    std::env::var("SystemRoot")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| r"C:\Windows".to_string())
}

/// A SYNCHRONIZE handle for process `pid`; `None` when pid is 0 or on failure.
fn open_sync(pid: u32) -> Option<HANDLE> {
    if pid == 0 {
        return None;
    }
    let access = PROCESS_ACCESS_RIGHTS(SYNCHRONIZE.0);
    let r = unsafe { OpenProcess(access, false, pid) };
    r.ok()
}

/// Starts Explorer as the fallback shell. This writes `HKCU\...\Winlogon\Shell` (deleted, then restored): NEVER run
/// it from a test.
fn start_explorer(why: &str) {
    let shutting_down = unsafe { GetSystemMetrics(SM_SHUTTINGDOWN) };
    if shutting_down != 0 {
        return;
    }
    restore_hidden_windows();
    aether_shell_core::takeover::handlers::give_back(); // also after a crash, when the shell could not do it itself
    aether_shell_core::devices::screen_tint::neutral_after_shell();
    // The AetherRS UWP host can leave its hidden Explorer as the shell (switch to regular Windows). A second
    // explorer.exe would only open a File Explorer window.
    if explorer_is_shell() {
        log(&format!("Explorer is already the shell; not started again ({why})"));
        show_hidden_taskbar();
        return;
    }
    // For the log (Explorer has been seen alive without a taskbar): the state of the shell windows before Explorer
    // starts.
    let shell_w = unsafe { GetShellWindow() };
    let sw = if shell_w.0.is_null() {
        "none"
    } else if explorer_is_shell() {
        "belongs to explorer"
    } else {
        "belongs to another process"
    };
    log(&format!(
        "before starting Explorer: taskbar {}, shell window {}",
        if find_window(TRAY_CLASS).is_some() { "present" } else { "absent" },
        sw
    ));
    let ex = format!("{}\\explorer.exe", windows_dir());
    // Keeps the original Shell value in ShellPending before deleting it, so that it can be restored (see
    // aether-startup.ps1).
    let saved = reg::get_string(WINLOGON, "Shell");
    let mut had = false;
    // Without WINLOGON_WRITE_ENABLED this block is skipped: Winlogon\Shell and ShellPending stay untouched.
    if let Some(value) = saved.as_deref().filter(|_| WINLOGON_WRITE_ENABLED) {
        had = reg::set_string(OUR_KEY, "ShellPending", value);
        if had {
            // Writes Winlogon\Shell: NEVER run this from a test.
            del_value(WINLOGON, "Shell");
        }
    }
    let cmd = format!("\"{}\"", ex);
    let launched = match create_process(Some(ex.as_str()), &cmd, None) {
        Ok(h) => {
            unsafe {
                let _ = CloseHandle(h);
            }
            true
        }
        Err(_) => false,
    };
    log(&format!(
        "explorer.exe started as the fallback shell: {}{}",
        why,
        if launched { "" } else { " (FAILED)" }
    ));
    let mut i: u32 = 0;
    while launched && i < 60 && find_window(TRAY_CLASS).is_none() {
        unsafe { Sleep(200) };
        i += 1;
    }
    if launched {
        let tray = if find_window(TRAY_CLASS).is_some() { "ready" } else { "not there yet" };
        log(&format!("Explorer taskbar {} after {} ms", tray, i * 200));
        // If AetherRS crashed abruptly while uwp_host had auto-hidden Explorer's taskbar,
        // restore StuckRects3 and unhide Shell_TrayWnd so recovery never leaves a missing taskbar.
        show_hidden_taskbar();
    }
    if !had {
        return;
    }
    if reg::get_string(OUR_KEY, "ShellPending").is_none() {
        log("Shell value not restored: shell mode was turned off while waiting");
        return;
    }
    del_value(OUR_KEY, "ShellPending");
    let value = saved.unwrap_or_default();
    // Writes Winlogon\Shell: NEVER run this from a test.
    if WINLOGON_WRITE_ENABLED && reg::set_string(WINLOGON, "Shell", &value) {
        let tray = if find_window(TRAY_CLASS).is_some() {
            "present"
        } else {
            "not there yet"
        };
        log(&format!(
            "Shell value restored after {} ms (Explorer taskbar {})",
            i * 200,
            tray
        ));
    }
}

/// An update is being installed: `HKCU\Software\AetherRS\Updating` is not 0, or `updating.flag` in the program folder
/// is less than 5 minutes old. The file is needed because a registry value written by a deploy from another session
/// is not always visible here (it kept reading 0).
fn updating() -> bool {
    if reg::our_dword("Updating") != 0 {
        return true;
    }
    let flag = exe_dir().join("updating.flag");
    match std::fs::metadata(&flag).and_then(|m| m.modified()) {
        Ok(t) => t.elapsed().map(|d| d.as_secs() < 300).unwrap_or(true),
        Err(_) => false,
    }
}

/// Waits while an update is being installed.
fn wait_while_updating() {
    let mut i: u32 = 0;
    while i < 400 && updating() {
        unsafe { Sleep(300) };
        i += 1;
    }
}

/// Explorer was the hidden helper of a shell that had to be ended: its taskbar is still hidden and set to hide itself.
fn show_hidden_taskbar() {
    use windows::Win32::UI::Shell::{SHAppBarMessage, ABM_SETSTATE, ABS_AUTOHIDE, APPBARDATA};
    const SAVED: &str = "UwpHostTaskbar"; // `uwp_host::SAVED_TASKBAR`
    let Some(t) = find_window(TRAY_CLASS) else { return };
    if let Some(v) = reg::get_binary(OUR_KEY, SAVED) {
        let hides = v.get(8).is_some_and(|b| b & 1 != 0);
        let mut d = APPBARDATA { cbSize: std::mem::size_of::<APPBARDATA>() as u32, hWnd: t, ..Default::default() };
        d.lParam = LPARAM(if hides { ABS_AUTOHIDE as isize } else { 0 });
        // SAFETY: `d` lives for the call.
        unsafe { SHAppBarMessage(ABM_SETSTATE, &mut d) };
        del_value(OUR_KEY, SAVED);
    }
    // SAFETY: a request to a window, whoever owns it.
    let _ = unsafe { ShowWindowAsync(t, SW_SHOWNA) };
}

/// Windows is the desktop now: leave the way back, and ask what did not work when the user wanted to leave.
fn windows_leads(ask: bool) {
    aether_core::lang::start();
    aether_shell_core::takeover::to_windows::leave_shortcuts();
    if ask {
        aether_shell_core::takeover::to_windows::ask_why();
    }
}

/// `--to-windows`: the running `aetherboot` brings Windows back. Without one, this process does it.
fn to_windows() {
    if aether_shell_core::takeover::to_windows::signal() {
        return;
    }
    log("switch to Windows: no aetherboot is waiting; doing it here");
    let com_flags = COINIT(COINIT_APARTMENTTHREADED.0 | COINIT_DISABLE_OLE1DDE.0);
    let _ = unsafe { CoInitializeEx(None, com_flags) };
    ask_shell_to_leave();
    unsafe { Sleep(500) };
    start_explorer("the user switched to Windows");
    windows_leads(true);
}

/// Ask the shell to close, which gives everything back it changed. A shell that does not answer is ended.
fn ask_shell_to_leave() {
    let ready = find_window(SHELL_CLASS).is_some_and(answers);
    if ready && aether_shell_core::links::shell_ipc::ask_shell_open("aether:switch-explorer") {
        for _ in 0..60 {
            if find_window(SHELL_CLASS).is_none() {
                return;
            }
            unsafe { Sleep(100) };
        }
    }
    log("the shell did not leave by itself; it is ended");
    GO_BACK.store(2, std::sync::atomic::Ordering::SeqCst);
    end_shell();
}

/// What was opened after the switch, so that a temporary Explorer knows when it is closed again.
enum Opened {
    App,
    Folder,
    /// The process and the folder its program is in.
    Program(HANDLE, String),
}

impl Opened {
    fn still_open(&self) -> bool {
        match self {
            Opened::App => uwp_windows_open(),
            Opened::Folder => unsafe { FindWindowExW(None, None, windows::core::w!("CabinetWClass"), PCWSTR::null()) }.is_ok_and(|h| !h.0.is_null()),
            Opened::Program(p, dir) => (unsafe { WaitForSingleObject(*p, 0) } == WAIT_TIMEOUT) || (!dir.is_empty() && window_from(dir)),
        }
    }
}

/// The program file of a process, in small letters.
fn program_of(p: HANDLE) -> String {
    use windows::Win32::System::Threading::{QueryFullProcessImageNameW, PROCESS_NAME_WIN32};
    let (mut b, mut n) = ([0u16; 1024], 1024u32);
    // SAFETY: the buffer has the stated size.
    let ok = unsafe { QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n) }.is_ok();
    if ok { from_wide(&b).to_lowercase() } else { String::new() }
}

/// Is a window open of a program in this folder? Many programs start another one and leave.
fn window_from(dir: &str) -> bool {
    use windows::Win32::System::Threading::PROCESS_QUERY_LIMITED_INFORMATION;
    use windows::Win32::UI::WindowsAndMessaging::{GetTopWindow, GetWindow, GetWindowTextLengthW, GW_HWNDNEXT};
    // SAFETY: plain questions about windows; each process handle is closed again.
    unsafe {
        let mut h = GetTopWindow(None).unwrap_or_default();
        while !h.0.is_null() {
            if IsWindowVisible(h).as_bool() && GetWindowTextLengthW(h) > 0 {
                let mut pid = 0;
                GetWindowThreadProcessId(h, Some(&mut pid));
                if let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
                    let exe = program_of(p);
                    let _ = CloseHandle(p);
                    if exe.starts_with(dir) {
                        return true;
                    }
                }
            }
            h = GetWindow(h, GW_HWNDNEXT).unwrap_or_default();
        }
    }
    false
}

/// Opens the `OpenAfterSwitch` target after switching to Explorer.
fn open_after_switch() -> Option<Opened> {
    let target = reg::get_string(OUR_KEY, "OpenAfterSwitch")?;
    del_value(OUR_KEY, "OpenAfterSwitch");
    // Only settings pages, apps, folders and programs that are there are accepted (case is ignored).
    let starts_with_ci =
        |p: &str| target.get(..p.len()).is_some_and(|s| s.eq_ignore_ascii_case(p));
    let app = starts_with_ci("ms-settings:") || starts_with_ci("shell:AppsFolder\\");
    let folder = target.strip_prefix(aether_shell_core::takeover::to_windows::FOLDER);
    let p = Path::new(&target);
    let program = p.is_absolute() && p.is_file() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe") || e.eq_ignore_ascii_case("lnk"));
    if !app && !program && !folder.is_some_and(|f| f.is_empty() || Path::new(f).is_dir()) {
        log(&format!("OpenAfterSwitch ignored: {}", target));
        return None;
    }
    let mut i: u32 = 0;
    while i < 100 && find_window(TRAY_CLASS).is_none() {
        unsafe { Sleep(200) };
        i += 1;
    }
    unsafe { Sleep(2500) };
    if let Some(f) = folder {
        let mut c = aether_core::start::Command::new(format!("{}\\explorer.exe", windows_dir()));
        if !f.is_empty() {
            c.arg(f);
        }
        log(&format!("opened File Explorer of Windows: {}", c.spawn().is_ok()));
        return Some(Opened::Folder);
    }
    if program {
        return open_program(p);
    }
    let verb = to_wide_z("open");
    let file = to_wide_z(&target);
    let r = unsafe {
        ShellExecuteW(
            None,
            pcw(&verb),
            pcw(&file),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    let code = r.0 as isize as i32;
    log(&format!(
        "opened after switching to Explorer: {} (result {})",
        target, code
    ));
    Some(Opened::App)
}

fn open_program(path: &Path) -> Option<Opened> {
    use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
    let file = to_wide_z(&path.to_string_lossy());
    let dir = to_wide_z(&path.parent().unwrap_or(path).to_string_lossy());
    let mut sei = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | SEE_MASK_NOCLOSEPROCESS,
        lpFile: pcw(&file),
        lpDirectory: pcw(&dir),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // SAFETY: every buffer lives until the call returns.
    let r = unsafe { ShellExecuteExW(&mut sei) };
    log(&format!("opened with the Windows desktop: {} ({})", path.file_name().unwrap_or_default().to_string_lossy(), if r.is_ok() { "started" } else { "failed" }));
    if r.is_err() || sei.hProcess.is_invalid() {
        return None;
    }
    let exe = program_of(sei.hProcess);
    let dir = exe.rsplit_once('\\').map(|(d, _)| format!("{d}\\")).unwrap_or_default();
    // In the folder of Windows are too many other programs.
    let dir = if dir.starts_with(&windows_dir().to_lowercase()) { String::new() } else { dir };
    Some(Opened::Program(sei.hProcess, dir))
}

/// Switches from Explorer to AetherRS completely. `true` when Explorer has left; otherwise the earlier AetherRS shell
/// is started again.
///
/// `keep`: the shell runs beside Explorer and stays open; it becomes the desktop once Explorer has gone.
fn switch_from_explorer(keep: bool) -> bool {
    if keep {
        // Started a moment ago: a slow PC needs longer for it than Windows needs for its startup programs. Asked too
        // early it would never hear that it is the desktop now, and the screen would stay black without icons.
        for _ in 0..150 {
            if find_window(SHELL_CLASS).is_some() {
                break;
            }
            // SAFETY: waits only.
            unsafe { Sleep(100) };
        }
    }
    let msg = find_window(SHELL_CLASS);
    let had_aether = msg.is_some();
    let keep = msg.filter(|_| keep);
    if let Some(m) = keep {
        // SAFETY: our own window; the shell gives Explorer its taskbar settings back, which must be done before it ends.
        unsafe { SendMessageTimeoutW(m, WM_W12_TAKEOVER, WPARAM(1), LPARAM(0), SMTO_ABORTIFHUNG, 5000, None) };
    } else if let Some(m) = msg {
        let mut pid: u32 = 0;
        unsafe { GetWindowThreadProcessId(m, Some(&mut pid as *mut u32)) };
        let p = open_sync(pid);
        unsafe {
            let _ = PostMessageW(Some(m), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
        if let Some(h) = p {
            unsafe {
                let _ = WaitForSingleObject(h, 8000);
                let _ = CloseHandle(h);
            }
        }
    }
    let mut epid: u32 = 0;
    let sw = unsafe { GetShellWindow() };
    if !sw.0.is_null() {
        unsafe { GetWindowThreadProcessId(sw, Some(&mut epid as *mut u32)) };
    }
    let ep = open_sync(epid);
    OLD_EXPLORER_PID.store(epid, std::sync::atomic::Ordering::Relaxed);
    // Dismiss cloaked/prelaunched UWP splash frames (e.g. SystemSettings) before Explorer tears
    // down its immersive shell and drops DWM_CLOAKED_SHELL.
    aether_shell_core::takeover::uwp_cleanup::dismiss_cloaked_uwp_before_explorer_exit();
    // AetherRS has a window of this class as well: only the one of Explorer is meant.
    if let Some(tray) = window_of(TRAY_CLASS, epid) {
        unsafe {
            let _ = PostMessageW(Some(tray), MSG_SWITCH, WPARAM(0), LPARAM(0));
        }
    }
    // Poll every 100 ms (up to 25 s) for either Explorer exit OR shell-window release. Explorer
    // often drops Progman within ~0.5 s while its process lingers for 20+ s; waiting 15 s on the
    // process handle before checking explorer_is_shell() left the desktop blank and exposed.
    let mut gone = false;
    for _ in 0..250 {
        aether_shell_core::takeover::uwp_cleanup::sweep_bare_uwp_splash_frames();
        let exited = ep
            .map(|h| unsafe { WaitForSingleObject(h, 0) } == WAIT_OBJECT_0)
            .unwrap_or(false);
        if exited || !explorer_is_shell() {
            gone = true;
            break;
        }
        unsafe { Sleep(100) };
    }
    if let Some(h) = ep {
        unsafe {
            let _ = CloseHandle(h);
        }
    }
    if gone {
        log("switched to AetherRS only: Explorer has exited");
        explorer_left();
        if let Some(m) = keep {
            // SAFETY: our own window. Posted: becoming the desktop needs calls that a sent message does not allow.
            let _ = unsafe { PostMessageW(Some(m), WM_W12_TAKEOVER, WPARAM(2), LPARAM(0)) };
        }
        return true;
    }
    log("switching to AetherRS only FAILED: Explorer did not exit within 25 s");
    if let Some(m) = keep {
        // SAFETY: as above.
        let _ = unsafe { PostMessageW(Some(m), WM_W12_TAKEOVER, WPARAM(3), LPARAM(0)) };
    } else if had_aether {
        let dir = exe_dir();
        let shell_s = dir.join("aethershell.exe").to_string_lossy().into_owned();
        let cmd = format!("\"{}\"", shell_s);
        if let Ok(h) = create_process(Some(shell_s.as_str()), &cmd, Some(dir.as_path())) {
            unsafe {
                let _ = CloseHandle(h);
            }
        }
    }
    false
}

/// The top window of a class that belongs to a process.
fn window_of(class: &str, pid: u32) -> Option<HWND> {
    let cls = to_wide_z(class);
    let mut after = None;
    // Few windows share such a class; the limit only guards against a list that changes meanwhile.
    for _ in 0..32 {
        // SAFETY: the text lives for the call; `after` is a window or nothing.
        let h = unsafe { FindWindowExW(None, after, pcw(&cls), PCWSTR::null()) }.ok().filter(|h| !h.0.is_null())?;
        let mut p = 0u32;
        // SAFETY: `p` lives for the call.
        unsafe { GetWindowThreadProcessId(h, Some(&mut p)) };
        if p == pid {
            return Some(h);
        }
        after = Some(h);
    }
    None
}

/// Started by the sign-in task, before Explorer opens the startup programs: AetherRS appears beside Explorer, Explorer
/// opens the programs behind it, then it goes. `false` = nothing to do here, the `Run` entry decides.
fn sign_in_early() -> bool {
    // The ways back to Windows' own desktop: Safe Mode, and holding Shift while signing in, which also makes Windows
    // leave out the startup programs.
    // SAFETY: plain questions to Windows.
    let plain = || unsafe { GetSystemMetrics(SM_CLEANBOOT) != 0 || GetAsyncKeyState(i32::from(VK_SHIFT.0)) < 0 };
    // "Start with Windows" and Windows' own list of startup apps switch the `Run` entry; the task obeys it.
    let Some(run) = reg::get_string(RUN, "AetherRS").filter(|r| !r.trim().is_empty() && approved("Run", "AetherRS")) else {
        log("sign-in task: Start with Windows is off");
        return false;
    };
    // SAFETY: a plain question to Windows.
    let tick = || unsafe { GetTickCount64() };
    let from = tick();
    // Explorer needs a moment for its desktop and taskbar.
    loop {
        // Asked again and again: people press the key a moment after they have signed in.
        if plain() {
            log("sign-in task: Safe Mode or Shift; Windows' own desktop stays");
            return false;
        }
        if explorer_is_shell() && find_window(TRAY_CLASS).is_some() {
            break;
        }
        if tick() - from > 120_000 {
            log("sign-in task: Explorer did not appear within 2 minutes");
            return false;
        }
        // SAFETY: waits only.
        unsafe { Sleep(50) };
    }
    if !start_shell_beside() {
        return false;
    }
    log(&format!("sign-in task: AetherRS starts beside Explorer, {} ms after Explorer was awaited", tick() - from));
    // Set to run beside Windows: that was all.
    run.to_ascii_lowercase().contains("aetherboot.exe")
}

fn start_shell_beside() -> bool {
    let dir = exe_dir();
    let exe = dir.join("aethershell.exe").to_string_lossy().into_owned();
    match create_process(Some(&exe), &format!("\"{exe}\""), Some(&dir)) {
        // SAFETY: our own handle, closed once.
        Ok(h) => drop(unsafe { CloseHandle(h) }),
        Err(e) => {
            log(&format!("aethershell.exe could not be started beside Explorer ({e})"));
            return false;
        }
    }
    true
}

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

/// The Explorer process that held the desktop before the switch (set by `switch_from_explorer`).
static OLD_EXPLORER_PID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Closes every File Explorer window (`CabinetWClass`) with WM_CLOSE and gives their number.
fn close_cabinet_windows() -> u32 {
    let cls = to_wide_z("CabinetWClass");
    let mut n = 0u32;
    let mut after: Option<HWND> = None;
    loop {
        let h = unsafe { FindWindowExW(None, after, pcw(&cls), PCWSTR::null()) }.unwrap_or_default();
        if h.0.is_null() {
            break;
        }
        unsafe {
            let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
        n += 1;
        after = Some(h);
        if n > 32 {
            break;
        }
    }
    n
}

/// For the folder windows Windows opens by itself after this, see `files::takeover`.
fn explorer_left() {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    reg::set_string(OUR_KEY, aether_shell_core::takeover::explorer_takeover::EXPLORER_LEFT, &now.to_string());
}

/// Clean-up after the switch. Explorer sometimes gives up the desktop but its process stays (hundreds of MB). After
/// 20 s it is ended if it is no longer the shell. Winlogon (AutoRestartShell) then starts a new Explorer that can't
/// become the shell, because AetherRS holds the desktop, and only opens a File Explorer window; such windows are
/// closed for 40 s, so that this process leaves by itself.
fn explorer_cleanup() {
    let pid = OLD_EXPLORER_PID.load(std::sync::atomic::Ordering::Relaxed);
    if pid == 0 {
        return;
    }
    let access = PROCESS_ACCESS_RIGHTS(SYNCHRONIZE.0 | PROCESS_TERMINATE.0);
    let Ok(h) = (unsafe { OpenProcess(access, false, pid) }) else {
        return; // has left already
    };
    let exited = unsafe { WaitForSingleObject(h, 20_000) } == WAIT_OBJECT_0;
    if exited {
        unsafe {
            let _ = CloseHandle(h);
        }
        log("cleanup: the old Explorer exited by itself");
        return;
    }
    if explorer_is_shell() {
        unsafe {
            let _ = CloseHandle(h);
        }
        log("cleanup: Explorer owns the desktop again; not stopped");
        return;
    }
    let ok = unsafe { TerminateProcess(h, 1) }.is_ok();
    unsafe {
        let _ = CloseHandle(h);
    }
    explorer_left();
    log(&format!("cleanup: the old Explorer (pid {pid}) did not exit within 20 s, stopped: {ok}"));
    let mut closed = 0u32;
    for _ in 0..40 {
        unsafe { Sleep(1000) };
        if explorer_is_shell() {
            log("cleanup: a new Explorer owns the desktop; no more windows are closed");
            return;
        }
        closed += close_cabinet_windows();
    }
    log(&format!("cleanup done: {closed} replaced File Explorer windows closed"));
}

/// A UWP app window (an `ApplicationFrameWindow` of ApplicationFrameHost) that is visible and not cloaked by DWM.
/// Minimized apps count; closed or suspended ones don't.
fn uwp_windows_open() -> bool {
    let cls = to_wide_z("ApplicationFrameWindow");
    let mut after: Option<HWND> = None;
    for _ in 0..64 {
        let h = unsafe { FindWindowExW(None, after, pcw(&cls), PCWSTR::null()) }.unwrap_or_default();
        if h.0.is_null() {
            return false;
        }
        after = Some(h);
        if !unsafe { IsWindowVisible(h) }.as_bool() {
            continue;
        }
        let mut cloaked: u32 = 0;
        let r = unsafe {
            windows::Win32::Graphics::Dwm::DwmGetWindowAttribute(
                h,
                windows::Win32::Graphics::Dwm::DWMWA_CLOAKED,
                &mut cloaked as *mut u32 as *mut c_void,
                std::mem::size_of::<u32>() as u32,
            )
        };
        if r.is_ok() && cloaked != 0 {
            continue;
        }
        return true;
    }
    false
}

/// Explorer for a while, for UWP apps. Explorer starts as the shell, the target opens, and AetherRS runs on top in
/// normal mode. When no UWP window has been open for 20 s (or the app never appeared within 60 s), AetherRS takes
/// over completely again. true = back in full shell mode (the caller starts aethershell --shell).
fn temp_explorer_session() -> bool {
    start_explorer("temporary, for one app");
    let opened = open_after_switch().unwrap_or(Opened::App);
    let dir = exe_dir();
    let shell_s = dir.join("aethershell.exe").to_string_lossy().into_owned();
    // AetherRS in normal mode on top of Explorer, once Explorer's taskbar is ready (start_explorer has waited for
    // it).
    unsafe { Sleep(1500) };
    if find_window(SHELL_CLASS).is_none() {
        let cmd = format!("\"{}\"", shell_s);
        if let Ok(h) = create_process(Some(shell_s.as_str()), &cmd, Some(dir.as_path())) {
            unsafe {
                let _ = CloseHandle(h);
            }
        }
    }
    log("temporary Explorer: waiting until the app is closed");
    let start: u64 = unsafe { GetTickCount64() };
    let mut app = OneApp::default();
    loop {
        unsafe { Sleep(2000) };
        if unsafe { GetSystemMetrics(SM_SHUTTINGDOWN) } != 0 {
            return false;
        }
        if !explorer_is_shell() {
            log("temporary Explorer: it no longer owns the desktop; no longer watching");
            return false;
        }
        if reg::our_dword("TempExplorerKeep") != 0 {
            log("temporary Explorer: cancelled (TempExplorerKeep), staying in Windows");
            return false;
        }
        if go_back_asked() {
            log("temporary Explorer: the user stays in Windows");
            windows_leads(true);
            return false;
        }
        let open = opened.still_open() || uwp_windows_open();
        if app.over(open, 2000, unsafe { GetTickCount64() }.saturating_sub(start)) {
            break;
        }
    }
    log(&format!(
        "temporary Explorer: {} -> back to AetherRS only",
        if app.seen() { "the app is closed" } else { "no app appeared within 60 s" }
    ));
    if !switch_from_explorer(false) {
        return false;
    }
    let _ = std::thread::Builder::new().name("w12-expclean".into()).spawn(explorer_cleanup);
    true
}

/// Waits until the shell has ended. A shell that no longer answers is ended here, so the loop in `main` starts it
/// again the way it does after a crash.
fn look_after(p: HANDLE, started: u64) {
    let mut w = Watch::default();
    // Time with and without sleep: the difference is how long the PC slept.
    let now = || {
        let mut awake = 0u64;
        // SAFETY: `awake` lives for the call.
        unsafe {
            let _ = QueryUnbiasedInterruptTime(&mut awake);
            (GetTickCount64(), awake / 10_000)
        }
    };
    let mut last = now();
    loop {
        // SAFETY: `p` stays open until `main` closes it.
        if unsafe { WaitForSingleObject(p, w.wait_ms()) } != WAIT_TIMEOUT {
            return;
        }
        if GO_BACK.load(std::sync::atomic::Ordering::SeqCst) == 2 {
            // Pressed before the shell had its window, or it does not leave.
            // SAFETY: our own shell, opened with the right to end it.
            let _ = unsafe { TerminateProcess(p, FROZEN) };
            return;
        }
        let seen = match find_window(SHELL_CLASS) {
            None => Seen::Missing,
            Some(h) if answers(h) => Seen::Answers,
            Some(_) => Seen::Silent,
        };
        let t = now();
        let (gap, awake) = (t.0.saturating_sub(last.0), t.1.saturating_sub(last.1));
        last = t;
        if !w.look(seen, gap, gap.saturating_sub(awake), t.0.saturating_sub(started)) {
            continue;
        }
        // SAFETY: a plain question to Windows.
        if updating() || unsafe { GetSystemMetrics(SM_SHUTTINGDOWN) } != 0 {
            continue;
        }
        log(&if seen == Seen::Missing {
            "the shell never got ready; starting it again".to_string()
        } else {
            format!("the shell has not answered for {} s; starting it again", w.silent_ms() / 1000)
        });
        keep_picture(p);
        // SAFETY: our own shell, opened with the right to end it.
        if let Err(e) = unsafe { TerminateProcess(p, FROZEN) } {
            log(&format!("the frozen shell could not be ended: {e}"));
        }
        // SAFETY: as above. If it could not be ended, this waits as it always did.
        let _ = unsafe { WaitForSingleObject(p, INFINITE) };
        return;
    }
}

/// Ctrl+Alt+Shift+Backspace brings Windows back, whatever state the desktop is in. It lives here and not in the shell,
/// so it also works when the shell is frozen. Only for this session: the next sign-in is AetherRS again.
/// Also waits for the other programs that ask for Windows (`to_windows::signal`).
fn listen_for_emergency() {
    let listen = || {
        use windows::Win32::System::Threading::CreateEventW;
        use windows::Win32::UI::WindowsAndMessaging::{MsgWaitForMultipleObjects, PeekMessageW, PM_REMOVE, QS_ALLINPUT};
        const ID: i32 = 1;
        // SAFETY: a shortcut and a message loop of this thread; `m` lives for each call.
        unsafe {
            if let Err(e) = RegisterHotKey(None, ID, MOD_CONTROL | MOD_ALT | MOD_SHIFT | MOD_NOREPEAT, u32::from(VK_BACK.0)) {
                log(&format!("the emergency shortcut is not available: {e}"));
            }
            let asked = CreateEventW(None, false, false, aether_shell_core::takeover::to_windows::EVENT).ok();
            let list: Vec<HANDLE> = asked.into_iter().collect();
            let mut m = MSG::default();
            loop {
                let r = MsgWaitForMultipleObjects(Some(&list), false, INFINITE, QS_ALLINPUT);
                let mut go = !list.is_empty() && r == WAIT_OBJECT_0;
                if go {
                    log("a program asked for Windows: Windows takes over");
                }
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                    let on = aether_core::ini::IniStore::new().get("shell", "emergencykey").unwrap_or_default();
                    if m.message == WM_HOTKEY && on.trim() != "0" {
                        log("the emergency shortcut was pressed: Windows takes over");
                        go = true;
                    }
                }
                if !go || updating() || go_back_asked() {
                    continue;
                }
                GO_BACK.store(1, std::sync::atomic::Ordering::SeqCst);
                ask_shell_to_leave();
            }
        }
    };
    let _ = std::thread::Builder::new().name("w12-emergency".into()).stack_size(256 * 1024).spawn(listen);
}

/// What every thread of the frozen shell was doing, as a small file that stays on this PC (`logs\\frozen.dmp`). Without
/// it the reason for a frozen or grey screen can't be found afterwards. Only the last one is kept.
fn keep_picture(p: HANDLE) {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::System::Diagnostics::Debug::{MiniDumpWithThreadInfo, MiniDumpWriteDump};
    use windows::Win32::System::Threading::GetProcessId;
    let dir = exe_dir().join("logs");
    let _ = std::fs::create_dir_all(&dir);
    let Ok(f) = std::fs::File::create(dir.join("frozen.dmp")) else { return };
    // SAFETY: our own shell and our own file, both open until the call returns.
    let r = unsafe { MiniDumpWriteDump(p, GetProcessId(p), HANDLE(f.as_raw_handle()), MiniDumpWithThreadInfo, None, None, None) };
    log(&match r {
        Ok(()) => "what the shell was doing is kept in logs\\frozen.dmp".to_string(),
        Err(e) => format!("what the shell was doing could not be kept: {e}"),
    });
}

/// Ends the shell at once; `look_after` notices it.
fn end_shell() {
    let Some(h) = find_window(SHELL_CLASS) else { return };
    let mut pid = 0;
    // SAFETY: the process that owns our own shell window, opened with the right to end it and closed again.
    unsafe {
        GetWindowThreadProcessId(h, Some(&mut pid));
        if let Ok(p) = OpenProcess(PROCESS_TERMINATE, false, pid) {
            let _ = TerminateProcess(p, FROZEN);
            let _ = CloseHandle(p);
        }
    }
}

/// How a shell ends that was frozen.
const FROZEN: u32 = 0xAE00_0001;

/// Windows starts the programs of the sign-in itself and is only then replaced. It writes down when it is done; if that
/// can't be read, 20 seconds have to do.
///
/// `early`: AetherRS is on the screen already and nobody waits, but Windows has not even begun yet.
///
/// `false`: they are still being started after a very long time, so Explorer has to stay.
fn wait_for_startup_programs(early: bool) -> bool {
    let patience = Patience::new(early);
    // SAFETY: a plain question to Windows.
    let tick = || unsafe { GetTickCount64() };
    let from = tick();
    if store_programs_at_startup() {
        let ms = patience.store_ms;
        log(&format!("sign-in: apps from the Store start with Windows; waiting at least {} s", ms / 1000));
        unsafe { Sleep(ms) };
    }
    // What lies in the Startup folders comes last and is not written down.
    let quiet = if startup_folder_used() { 6_000 } else { 3_000 };
    loop {
        unsafe { Sleep(500) };
        let gone = tick() - from;
        let now = startup_log(quiet, STARTUP_LOG_MS).map(|l| startup(&l, quiet));
        match patience.look(now, gone) {
            Wait::On => {}
            Wait::Started => {
                log(&format!("sign-in: Windows has started its programs; switching after {gone} ms"));
                return true;
            }
            Wait::ExplorerStays => {
                log(&format!("sign-in: Windows is still starting programs after {} s; Explorer stays, so none is lost", gone / 1000));
                return false;
            }
            Wait::Enough => {
                log(&format!("sign-in: nothing more to wait for after {} s ({now:?})", gone / 1000));
                return true;
            }
        }
    }
}

fn startup_folder_used() -> bool {
    [CSIDL_STARTUP, CSIDL_COMMON_STARTUP].iter().any(|id| {
        let mut buf = [0u16; 260];
        // SAFETY: the buffer has the size the function expects.
        if unsafe { SHGetFolderPathW(None, *id as i32, None, SHGFP_TYPE_CURRENT.0 as u32, &mut buf) }.is_err() {
            return false;
        }
        std::fs::read_dir(PathBuf::from(from_wide(&buf))).is_ok_and(|d| {
            d.flatten().any(|e| {
                let n = e.file_name().to_string_lossy().into_owned();
                !n.eq_ignore_ascii_case("desktop.ini") && approved("StartupFolder", &n)
            })
        })
    })
}

/// Whether an app from the Store is switched on under Startup apps (2 = by the user, 4 = by a policy).
fn store_programs_at_startup() -> bool {
    const APPS: &str = r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\SystemAppData";
    reg::subkeys(APPS).iter().any(|app| {
        reg::subkeys(&format!("{APPS}\\{app}"))
            .iter()
            .any(|task| matches!(reg::get_dword(&format!("{APPS}\\{app}\\{task}"), "State"), Some(2 | 4)))
    })
}

fn main() {
    aether_core::crash::install_crash_hook("aetherboot");
    if std::env::args_os().skip(1).any(|a| a == "--to-windows") {
        return to_windows();
    }
    let name = to_wide_z(MUTEX_NAME);
    let mtx = unsafe { CreateMutexW(None, false, pcw(&name)) };
    let last = unsafe { GetLastError() };
    if last == ERROR_ALREADY_EXISTS {
        return;
    }
    // boot.log is limited to 256 KB; a larger file is deleted before use.
    let boot_log = boot_log_path();
    if let Ok(md) = std::fs::metadata(&boot_log) {
        if md.len() > 256 * 1024 {
            let _ = std::fs::remove_file(&boot_log);
        }
    }
    let com_flags = COINIT(COINIT_APARTMENTTHREADED.0 | COINIT_DISABLE_OLE1DDE.0);
    let _ = unsafe { CoInitializeEx(None, com_flags) };
    if let Ok(profile) = std::env::var("USERPROFILE") {
        let _ = std::env::set_current_dir(profile);
    }
    if WINLOGON_WRITE_ENABLED && reg::our_dword("ShellTestOnce") != 0 {
        // Writes Winlogon\Shell: NEVER run this from a test.
        del_value(WINLOGON, "Shell");
        del_value(OUR_KEY, "ShellTestOnce");
        log("one-time test: per-user Shell value removed; the next sign-in uses Explorer");
    }
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let cmd = args.join(" ");
    let sw = cmd.contains("--switch");
    del_value(OUR_KEY, aether_shell_core::addons::PAUSED);
    let mut early = false;
    // --login (Run in HKCU at sign-in): give Explorer time to start the Startup programs before AetherRS replaces it.
    if cmd.contains("--task") {
        early = sign_in_early();
        if !early {
            return;
        }
        if !wait_for_startup_programs(true) {
            return; // AetherRS stays beside Explorer for this session
        }
    } else if sw && cmd.contains("--login") && explorer_is_shell() {
        if !wait_for_startup_programs(false) {
            log("sign-in: starting AetherRS beside Explorer");
            start_shell_beside();
            return;
        }
    }
    if sw && explorer_is_shell() && !switch_from_explorer(early) {
        return;
    }
    if sw && OLD_EXPLORER_PID.load(std::sync::atomic::Ordering::Relaxed) != 0 {
        let _ = std::thread::Builder::new().name("w12-expclean".into()).spawn(explorer_cleanup);
    }
    // --no-startup: AetherRS is the whole desktop and only its starter is new (an update). An Explorer that is there now
    // is the hidden one that helps a Windows app; the loop below closes it when the new shell starts.
    if explorer_is_shell() && !(cmd.contains("--no-startup") && find_window(SHELL_CLASS).is_some()) {
        log("Explorer is the shell already; aetherboot stops");
        return;
    }
    let mut started_programs = sw || cmd.contains("--no-startup");
    log(&format!(
        "starting shell mode{}",
        if started_programs {
            " (without Startup apps: switched during a session)"
        } else {
            ""
        }
    ));
    aether_shell_core::takeover::to_windows::came_back(sw && !early && !cmd.contains("--login"));
    listen_for_emergency();
    let mut restarts = Restarts::new(unsafe { GetTickCount64() });
    let mut replaced = false;
    loop {
        wait_while_updating();
        if go_back_asked() {
            start_explorer("the user switched to Windows");
            windows_leads(true);
            break;
        }
        let mut shell_proc = adopt_running_shell();
        if shell_proc.is_none() {
            // AetherRS only enters shell mode when there is no Progman (`shell/shell_mode.rs`, `free_to_start`). A restart
            // after an update can meet an Explorer that is still alive; without this step the shell would run without
            // shell mode and stopHosts would never run.
            if explorer_is_shell() {
                log("Explorer still owns the desktop while the shell restarts; closing Explorer first");
                if !switch_from_explorer(false) {
                    log("Explorer has not exited; the shell starts, probably without shell mode");
                }
            }
            shell_proc = start_shell();
        }
        let Some(p) = shell_proc else {
            start_explorer("the shell could not be started");
            break;
        };
        let shell_started: u64 = unsafe { GetTickCount64() };
        if !started_programs {
            started_programs = true;
            let mut i: u32 = 0;
            while i < 75 && find_window(SHELL_CLASS).is_none() {
                unsafe { Sleep(200) };
                i += 1;
            }
            unsafe { Sleep(1000) };
            run_startup_items();
        } else {
            let mut i: u32 = 0;
            while i < 40 && find_window(SHELL_CLASS).is_none() {
                unsafe { Sleep(200) };
                i += 1;
            }
        }
        // Windows can be quicker than the new shell and start its own desktop in the moment between the two. Then
        // both would be there. Explorer goes, and AetherRS becomes the only desktop without starting again.
        if std::mem::take(&mut replaced) {
            let mut i: u32 = 0;
            while i < 30 && !explorer_is_shell() {
                unsafe { Sleep(200) };
                i += 1;
            }
            if explorer_is_shell() {
                log("Explorer came back while the shell started again; closing it");
                if switch_from_explorer(true) {
                    let _ = std::thread::Builder::new().name("w12-expclean".into()).spawn(explorer_cleanup);
                }
            }
        }
        // Compact freed heap segments before blocking on WaitForSingleObject without spiking Memory Compression.
        unsafe {
            if let Ok(heap) = GetProcessHeap() {
                let _ = HeapCompact(heap, HEAP_FLAGS(0));
            }
        }
        look_after(p, shell_started);
        // Read RIGHT AWAY: a deploy installs its files in under 1 s and then removes the marker. Read after a pause,
        // it was often gone, the update looked like "closed by the user", and Explorer was started.
        let upd_at_exit = updating();
        let mut code: u32 = 0;
        let _ = unsafe { GetExitCodeProcess(p, &mut code) };
        let _ = unsafe { CloseHandle(p) };
        // Windows starts Explorer when the desktop is gone. After a freeze or a crash the shell should be back first.
        // The installer has put a new version in place and asked the old one to end: no reason to wait either.
        let new_version = reg::our_dword(aether_shell_core::NEW_VERSION) != 0;
        if new_version {
            del_value(OUR_KEY, aether_shell_core::NEW_VERSION);
            log("the new version takes over");
        } else if code == 0 {
            unsafe { Sleep(500) };
        }
        let shutting_down = unsafe { GetSystemMetrics(SM_SHUTTINGDOWN) };
        if shutting_down != 0 {
            break;
        }
        let alive_ms = unsafe { GetTickCount64() }.saturating_sub(shell_started);
        let ended = Ended {
            code,
            ran_ms: alive_ms,
            go_back: go_back_asked(),
            new_version,
            turned_off: reg::our_dword("StopRequested") != 0,
            updating: upd_at_exit || updating(),
            another: find_window(SHELL_CLASS).is_some(),
            for_one_app: reg::our_dword("TempExplorer") != 0,
        };
        log(&format!(
            "shell ended: code=0x{:08X}, ran for {} s, Updating={}, deploy={}",
            code,
            alive_ms / 1000,
            reg::our_dword("Updating"),
            ended.updating
        ));
        match ended.next() {
            Next::Again => {
                if ended.updating && !ended.go_back {
                    log("deploy: waiting for the new shell");
                }
            }
            Next::NewVersion => replaced = true,
            Next::TurnedOff => {
                del_value(OUR_KEY, "StopRequested");
                start_explorer("AetherRS was turned off in Settings");
                open_after_switch();
                break;
            }
            Next::ForOneApp => {
                del_value(OUR_KEY, "TempExplorer");
                if !temp_explorer_session() {
                    break; // stays in Explorer (switching back failed or the session ended)
                }
                // Back in full shell mode: the loop starts aethershell --shell.
                restarts = Restarts::new(unsafe { GetTickCount64() });
            }
            Next::Closed => {
                start_explorer("AetherRS was closed by the user");
                windows_leads(false);
                open_after_switch();
                break;
            }
            Next::Failed => {
                if code == 0 {
                    log(&format!("shell exited with code 0 after {alive_ms} ms (too soon); treated as a failed start"));
                }
                log(&format!("shell exited, code=0x{:08X} after {} ms", code, alive_ms));
                replaced = true;
                let wait = match restarts.failed(unsafe { GetTickCount64() }) {
                    Try::After(ms) => ms,
                    Try::WithoutAddons(ms) => {
                        log("add-ons rest until the next sign-in");
                        reg::set_our_dword(aether_shell_core::addons::PAUSED, 1);
                        ms
                    }
                    Try::GiveUp => {
                        start_explorer("the shell crashed more than 3 times in 2 minutes");
                        windows_leads(true);
                        break;
                    }
                };
                unsafe { Sleep(wait) };
            }
        }
    }
    if let Ok(h) = mtx {
        unsafe {
            let _ = CloseHandle(h);
        }
    }
}

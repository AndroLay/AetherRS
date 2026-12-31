//! Process actions: end task / process tree, efficiency mode, priority, open file location,
//! properties, run new task, and restart as administrator.

use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, WPARAM};
use windows::Win32::System::Threading::{
    GetPriorityClass, OpenProcess, QueryFullProcessImageNameW, SetPriorityClass, SetProcessInformation, TerminateProcess,
    ProcessPowerThrottling, PROCESS_NAME_WIN32,
    IDLE_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS, PROCESS_CREATION_FLAGS, PROCESS_POWER_THROTTLING_CURRENT_VERSION,
    PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_STATE, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_SET_INFORMATION, PROCESS_TERMINATE,
};
use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_INVOKEIDLIST, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW};
use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowThreadProcessId, IsWindowVisible, PostMessageW, SW_SHOWNORMAL, WM_CLOSE};

/// Action result for the status message.
pub type Res = Result<(), String>;

pub(super) fn err_text(e: windows::core::Error) -> String {
    if e.code().0 as u32 == 0x8007_0005 {
        "Access denied. Run Task Manager as administrator to change this process.".into()
    } else {
        e.message().to_string()
    }
}

/// Core Windows processes; ending any of them logs off the session or crashes the machine.
const CRITICAL_IMAGES: &[&str] = &[
    "csrss.exe", "wininit.exe", "winlogon.exe", "smss.exe", "services.exe", "lsass.exe", "system", "registry",
];

/// Image name of an open process handle, lowercased (empty when the query fails).
fn image_name(h: windows::Win32::Foundation::HANDLE) -> String {
    let mut buf = [0u16; 512];
    let mut len = buf.len() as u32;
    // SAFETY: `len` is the capacity of `buf`, which outlives the call.
    let ok = unsafe {
        QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, windows::core::PWSTR(buf.as_mut_ptr()), &mut len).is_ok()
    };
    if !ok {
        return String::new();
    }
    let path = String::from_utf16_lossy(&buf[..len as usize]);
    path.rsplit('\\').next().unwrap_or("").to_ascii_lowercase()
}

/// Windows itself depends on it.
pub(super) fn is_critical(h: windows::Win32::Foundation::HANDLE) -> bool {
    CRITICAL_IMAGES.contains(&image_name(h).as_str())
}

pub fn terminate(pid: u32) -> Res {
    if pid <= 4 {
        return Err("System processes cannot be ended".into());
    }
    // SAFETY: the handle is closed before returning.
    unsafe {
        let h = OpenProcess(PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION, false, pid).map_err(err_text)?;
        if is_critical(h) {
            let _ = CloseHandle(h);
            return Err("This is a critical Windows process and cannot be ended".into());
        }
        let r = TerminateProcess(h, 1).map_err(err_text);
        let _ = CloseHandle(h);
        r
    }
}

/// Gracefully close (or force-terminate if needed) a non-critical app and relaunch its executable (`71-17` / `C6`).
pub fn restart_process(pid: u32) -> Res {
    if pid <= 4 {
        return Err("System processes cannot be restarted".into());
    }
    let path = unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).map_err(err_text)?;
        let img = image_name(h);
        if CRITICAL_IMAGES.contains(&img.as_str()) {
            let _ = CloseHandle(h);
            return Err("Critical Windows processes cannot be restarted here".into());
        }
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, windows::core::PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
        let _ = CloseHandle(h);
        if !ok || len == 0 {
            return Err("Could not locate the process executable".into());
        }
        String::from_utf16_lossy(&buf[..len as usize])
    };
    let closed_soft = close_windows(pid);
    if closed_soft {
        std::thread::sleep(std::time::Duration::from_millis(600));
    }
    // If still running after soft close, terminate before relaunching.
    let _ = terminate(pid);
    std::thread::sleep(std::time::Duration::from_millis(200));
    aether_core::start::Command::new(&path)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Process stopped, but relaunch failed: {e}"))
}

/// End a process together with all its descendants (children first).
pub fn terminate_tree(pid: u32, procs: &[(u32, u32, i64)]) -> Res {
    fn collect(pid: u32, procs: &[(u32, u32, i64)], out: &mut Vec<u32>) {
        let me = procs.iter().find(|p| p.0 == pid).map(|p| p.2).unwrap_or(0);
        for p in procs.iter().filter(|p| p.1 == pid && p.0 != pid && p.2 >= me) {
            if !out.contains(&p.0) {
                collect(p.0, procs, out);
            }
        }
        out.push(pid);
    }
    let mut all = Vec::new();
    collect(pid, procs, &mut all);
    let mut first_err = None;
    for p in all {
        if let Err(e) = terminate(p) {
            first_err.get_or_insert(e);
        }
    }
    first_err.map_or(Ok(()), Err)
}

/// "End task" for apps: ask its windows to close first (data saved), force when `force`.
pub fn close_windows(pid: u32) -> bool {
    unsafe extern "system" fn cb(h: HWND, lp: LPARAM) -> windows::core::BOOL {
        // SAFETY: lp points to the caller's (pid, count).
        let st = &mut *(lp.0 as *mut (u32, u32));
        let mut p = 0u32;
        GetWindowThreadProcessId(h, Some(&mut p));
        if p == st.0 && IsWindowVisible(h).as_bool() {
            let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
            st.1 += 1;
        }
        true.into()
    }
    let mut st = (pid, 0u32);
    // SAFETY: the callback only uses st during enumeration.
    unsafe {
        let _ = EnumWindows(Some(cb), LPARAM(&mut st as *mut _ as isize));
    }
    st.1 > 0
}

/// Efficiency mode (Windows 11): execution throttling + low priority. `on = false` restores normal.
pub fn efficiency(pid: u32, on: bool) -> Res {
    // SAFETY: the handle is closed before returning; local struct.
    unsafe {
        let h = OpenProcess(PROCESS_SET_INFORMATION | PROCESS_QUERY_LIMITED_INFORMATION, false, pid).map_err(err_text)?;
        let st = PROCESS_POWER_THROTTLING_STATE {
            Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
            ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
            StateMask: if on { PROCESS_POWER_THROTTLING_EXECUTION_SPEED } else { 0 },
        };
        let r1 = SetProcessInformation(h, ProcessPowerThrottling, &st as *const _ as _, std::mem::size_of_val(&st) as u32);
        let r2 = SetPriorityClass(h, if on { IDLE_PRIORITY_CLASS } else { NORMAL_PRIORITY_CLASS });
        let _ = CloseHandle(h);
        r1.map_err(err_text)?;
        r2.map_err(err_text)
    }
}

/// Current priority class (0 when unreadable).
pub fn priority(pid: u32) -> u32 {
    // SAFETY: the handle is closed before returning.
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return 0 };
        let p = GetPriorityClass(h);
        let _ = CloseHandle(h);
        p
    }
}

pub fn set_priority(pid: u32, class: u32) -> Res {
    // SAFETY: the handle is closed before returning.
    unsafe {
        let h = OpenProcess(PROCESS_SET_INFORMATION, false, pid).map_err(err_text)?;
        let r = SetPriorityClass(h, PROCESS_CREATION_FLAGS(class)).map_err(err_text);
        let _ = CloseHandle(h);
        r
    }
}

/// Read `(process_affinity_mask, system_affinity_mask)` for `pid`.
pub fn affinity(pid: u32) -> Option<(usize, usize)> {
    use windows::Win32::System::Threading::GetProcessAffinityMask;
    // SAFETY: the handle is closed before returning; local out-params.
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let (mut pm, mut sm) = (0usize, 0usize);
        let ok = GetProcessAffinityMask(h, &mut pm, &mut sm).is_ok();
        let _ = CloseHandle(h);
        ok.then_some((pm, sm))
    }
}

/// Toggle a single logical CPU bit in `cur_mask` within `sys_mask`, returning `None` if it would
/// leave zero processors enabled.
pub fn toggle_affinity_bit(cur_mask: usize, sys_mask: usize, cpu_idx: usize) -> Option<usize> {
    if cpu_idx >= usize::BITS as usize {
        return None;
    }
    let bit = 1usize << cpu_idx;
    if (sys_mask & bit) == 0 {
        return None;
    }
    let next = (cur_mask ^ bit) & sys_mask;
    (next != 0).then_some(next)
}

/// Apply CPU affinity `mask` to `pid`.
pub fn set_affinity(pid: u32, mask: usize) -> Res {
    use windows::Win32::System::Threading::SetProcessAffinityMask;
    if mask == 0 {
        return Err("At least one processor must remain enabled".into());
    }
    // SAFETY: the handle is closed before returning.
    unsafe {
        let h = OpenProcess(PROCESS_SET_INFORMATION, false, pid).map_err(err_text)?;
        let r = SetProcessAffinityMask(h, mask).map_err(err_text);
        let _ = CloseHandle(h);
        r
    }
}

/// Pure helper: split `sys_mask` into its lower (`upper == false`) or upper (`upper == true`) half
/// of enabled logical CPUs. Falls back to `sys_mask` when fewer than 2 CPUs are present.
pub fn half_affinity_mask(sys_mask: usize, upper: bool) -> usize {
    let total = sys_mask.count_ones();
    if total < 2 {
        return sys_mask;
    }
    let half = total / 2;
    let mut out = 0usize;
    let mut seen = 0u32;
    for cpu in 0..(usize::BITS as usize) {
        let bit = 1usize << cpu;
        if sys_mask & bit != 0 {
            if (!upper && seen < half) || (upper && seen >= half) {
                out |= bit;
            }
            seen += 1;
        }
    }
    if out == 0 { sys_mask } else { out }
}

/// Launch Windows Resource Monitor (`resmon.exe`).
pub fn open_resource_monitor() -> Res {
    exec(PCWSTR::null(), "resmon.exe", "", false)
}

fn exec(verb: PCWSTR, file: &str, params: &str, mask_idlist: bool) -> Res {
    let f = HSTRING::from(file);
    let p = HSTRING::from(params);
    let mut sei = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | if mask_idlist { SEE_MASK_INVOKEIDLIST } else { Default::default() },
        lpVerb: verb,
        lpFile: PCWSTR(f.as_ptr()),
        lpParameters: if params.is_empty() { PCWSTR::null() } else { PCWSTR(p.as_ptr()) },
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // SAFETY: strings live for the duration of the call.
    unsafe { ShellExecuteExW(&mut sei) }.map_err(|e| e.message().to_string())
}

/// Open the file's folder with the file selected (via the active File Explorer).
pub fn open_location(path: &str) -> Res {
    exec(PCWSTR::null(), "explorer.exe", &format!("/select,\"{path}\""), false)
}

pub fn properties(path: &str) -> Res {
    exec(w!("properties"), path, "", true)
}

/// Run a new task; `admin` = request administrator rights (UAC).
pub fn run_task(cmd: &str, admin: bool) -> Res {
    let c = cmd.trim();
    if c.is_empty() {
        return Err("Type the name of a program, folder, document, or Internet resource".into());
    }
    let (file, args) = if let Some(rest) = c.strip_prefix('"') {
        match rest.find('"') {
            Some(i) => (rest[..i].to_string(), rest[i + 1..].trim().to_string()),
            None => (rest.to_string(), String::new()),
        }
    } else if std::path::Path::new(c).exists() {
        (c.to_string(), String::new())
    } else {
        match c.split_once(' ') {
            Some((a, b)) => (a.to_string(), b.trim().to_string()),
            None => (c.to_string(), String::new()),
        }
    };
    exec(if admin { w!("runas") } else { PCWSTR::null() }, &file, &args, false)
}

/// Restart this app as administrator; true on success (the caller then closes itself).
pub fn relaunch_admin(page: &str) -> bool {
    let Ok(me) = std::env::current_exe() else { return false };
    exec(w!("runas"), &me.to_string_lossy(), &format!("--page={page}"), false).is_ok()
}

/// Is this process running with administrator rights?
pub fn is_admin() -> bool {
    use windows::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    // SAFETY: own process token, closed before returning.
    unsafe {
        let mut t = Default::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut t).is_err() {
            return false;
        }
        let mut e = TOKEN_ELEVATION::default();
        let mut n = 0u32;
        let ok = GetTokenInformation(t, TokenElevation, Some(&mut e as *mut _ as _), std::mem::size_of_val(&e) as u32, &mut n).is_ok();
        let _ = CloseHandle(t);
        ok && e.TokenIsElevated != 0
    }
}

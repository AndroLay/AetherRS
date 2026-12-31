//! Shared process, window-classification, and quick-note file helpers.
//!
//! Extracted from `shell` so standalone tools (`aether`, `aetherfiles`, etc.) can query process
//! command lines, identify taskbar-eligible windows, and append quick notes without pulling in
//! shell global state or UI modules.

use std::path::Path;

use windows::core::PWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, RECT};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::{
    GetCurrentProcessId, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
    PROCESS_QUERY_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_READ,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetForegroundWindow, GetWindow, GetWindowLongW, GetWindowRect, GetWindowTextLengthW, GetWindowThreadProcessId,
    IsIconic, IsWindowVisible, GWL_EXSTYLE, GW_OWNER, WS_EX_APPWINDOW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
};

/// Read another 64-bit process's command line directly from its PEB via
/// `NtQueryInformationProcess` + `ReadProcessMemory`. Fast (~0.2 ms), zero external processes.
pub fn process_cmdline(pid: u32) -> Option<String> {
    // SAFETY: the reader only opens the target process for reading and always closes its handle.
    unsafe { read_process_cmdline(pid) }
}

unsafe fn read_process_cmdline(pid: u32) -> Option<String> {
    #[repr(C)]
    struct ProcessBasicInfo {
        _reserved1: usize,
        peb_base_address: usize,
        _reserved2: [usize; 2],
        _unique_pid: usize,
        _reserved3: usize,
    }
    #[repr(C)]
    struct UnicodeString {
        length: u16,
        max_length: u16,
        _pad: u32,
        buffer: usize,
    }
    #[link(name = "ntdll")]
    extern "system" {
        fn NtQueryInformationProcess(
            handle: HANDLE,
            info_class: u32,
            info: *mut std::ffi::c_void,
            info_len: u32,
            ret_len: *mut u32,
        ) -> i32;
    }

    // SAFETY: read-only process handle, closed on every return path below.
    let h = unsafe { OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, false, pid) }.ok()?;
    // SAFETY: plain numbers, for which zeros are valid.
    let mut pbi: ProcessBasicInfo = unsafe { std::mem::zeroed() };
    let mut ret: u32 = 0;
    // SAFETY: the output is ours, with its size.
    let st = unsafe {
        NtQueryInformationProcess(
            h,
            0, // ProcessBasicInformation
            &mut pbi as *mut _ as *mut std::ffi::c_void,
            std::mem::size_of::<ProcessBasicInfo>() as u32,
            &mut ret,
        )
    };
    if st != 0 || pbi.peb_base_address == 0 {
        // SAFETY: ours, and closed once.
        let _ = unsafe { CloseHandle(h) };
        return None;
    }
    // 64-bit PEB: ProcessParameters pointer at offset 0x20; RTL_USER_PROCESS_PARAMETERS.CommandLine at offset 0x70.
    let mut proc_params: usize = 0;
    // SAFETY: a failed read gives an error, and the size given is the one of our own buffer.
    let ok1 = unsafe {
        ReadProcessMemory(
            h,
            (pbi.peb_base_address + 0x20) as *const std::ffi::c_void,
            &mut proc_params as *mut _ as *mut std::ffi::c_void,
            std::mem::size_of::<usize>(),
            None,
        )
    }
    .is_ok();
    if !ok1 || proc_params == 0 {
        // SAFETY: ours, and closed once.
        let _ = unsafe { CloseHandle(h) };
        return None;
    }
    // SAFETY: plain numbers, for which zeros are valid.
    let mut cmd_us: UnicodeString = unsafe { std::mem::zeroed() };
    // SAFETY: a failed read gives an error, and the size given is the one of our own buffer.
    let ok2 = unsafe {
        ReadProcessMemory(
            h,
            (proc_params + 0x70) as *const std::ffi::c_void,
            &mut cmd_us as *mut _ as *mut std::ffi::c_void,
            std::mem::size_of::<UnicodeString>(),
            None,
        )
    }
    .is_ok();
    if !ok2 || cmd_us.length == 0 || cmd_us.buffer == 0 {
        // SAFETY: ours, and closed once.
        let _ = unsafe { CloseHandle(h) };
        return None;
    }
    // Its length is a small number, so this is at most 64 KB.
    let mut buf = vec![0u16; cmd_us.length as usize / 2];
    // SAFETY: a failed read gives an error, and the size given is the one of our own buffer.
    let ok3 = unsafe {
        ReadProcessMemory(
            h,
            cmd_us.buffer as *const std::ffi::c_void,
            buf.as_mut_ptr() as *mut std::ffi::c_void,
            buf.len() * 2,
            None,
        )
    }
    .is_ok();
    // SAFETY: ours, and closed once.
    let _ = unsafe { CloseHandle(h) };
    if !ok3 {
        return None;
    }
    Some(String::from_utf16_lossy(&buf))
}

fn window_class_name(h: HWND) -> String {
    let mut buf = [0u16; 128];
    // SAFETY: stack buffer of 128 UTF-16 code units.
    let n = unsafe { GetClassNameW(h, &mut buf) }.max(0) as usize;
    String::from_utf16_lossy(&buf[..n.min(buf.len())])
}

/// The area of the screen a window takes, when it is a real one that can cover the desktop. Overlays, tools, the desktop
/// itself, and what is minimized or on another desktop give `None`.
pub fn cover_area(h: HWND) -> Option<RECT> {
    // SAFETY: plain questions about a window; the results are locals of the size that is given.
    unsafe {
        if !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() {
            return None;
        }
        let ex = GetWindowLongW(h, GWL_EXSTYLE) as u32;
        if ex & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0 | WS_EX_TRANSPARENT.0) != 0 {
            return None;
        }
        let mut hidden = 0u32;
        let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, (&raw mut hidden).cast(), 4);
        if hidden != 0 || matches!(window_class_name(h).as_str(), "Progman" | "WorkerW" | "AetherRSDesktop") {
            return None;
        }
        let mut r = RECT::default();
        if DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, (&raw mut r).cast(), std::mem::size_of::<RECT>() as u32).is_err() {
            GetWindowRect(h, &mut r).ok()?;
        }
        Some(r)
    }
}

/// Core Win32 check for whether `h` is a top-level user application window eligible for a taskbar
/// or window list (excluding tool/owned/cloaked/shell windows and windows owned by the current PID).
pub fn is_task_window(h: HWND) -> bool {
    // SAFETY: read-only window property queries.
    if !unsafe { IsWindowVisible(h) }.as_bool() {
        return false;
    }
    // SAFETY: no pointers; a window that is gone gives an error.
    if unsafe { IsIconic(h) }.as_bool() && is_admin_question(h) {
        return true;
    }
    // SAFETY: no pointers; a window that is gone gives an error.
    let ex = unsafe { GetWindowLongW(h, GWL_EXSTYLE) } as u32;
    if (ex & WS_EX_APPWINDOW.0) == 0 {
        if (ex & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0)) != 0 {
            return false;
        }
        // SAFETY: no pointers; a window that is gone gives an error.
        if matches!(unsafe { GetWindow(h, GW_OWNER) }, Ok(o) if !o.0.is_null()) {
            return false;
        }
    }
    let mut cloaked: u32 = 0;
    // SAFETY: the output is ours and lives for the call.
    let _ = unsafe {
        DwmGetWindowAttribute(
            h,
            DWMWA_CLOAKED,
            (&mut cloaked as *mut u32).cast(),
            std::mem::size_of::<u32>() as u32,
        )
    };
    if cloaked != 0 {
        const DWM_CLOAKED_APP: u32 = 1;
        let uwp_frame = window_class_name(h) == "ApplicationFrameWindow";
        if !(uwp_frame && cloaked == DWM_CLOAKED_APP) {
            return false;
        }
    }
    // SAFETY: no pointers; a window that is gone gives an error.
    if unsafe { GetWindowTextLengthW(h) } == 0 {
        return false;
    }
    let mut pid: u32 = 0;
    // SAFETY: the output is ours and lives for the call.
    unsafe { GetWindowThreadProcessId(h, Some(&mut pid as *mut u32)) };
    // SAFETY: only a question to Windows.
    if pid == unsafe { GetCurrentProcessId() } {
        return false;
    }
    !matches!(
        window_class_name(h).as_str(),
        "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" | "RainmeterMeterWindow"
    )
}

/// Add one line with the time to the shared quick-notes file (`notes.txt`). It begins with a BOM, so that every editor
/// reads it as UTF-8.
pub fn note_append(path: &Path, text: &str) -> Result<(), String> {
    // SAFETY: reads local system time into a value struct.
    let st = unsafe { GetLocalTime() };
    crate::ini::change_text(path, |old| {
        let gap = if old.is_empty() || old.ends_with('\n') { "" } else { "\r\n" };
        Some(format!(
            "\u{FEFF}{old}{gap}{:04}-{:02}-{:02} {:02}.{:02}  {text}\r\n",
            st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute
        ))
    })
    .map_err(|e| e.to_string())
}

/// Program and arguments of a command line as Windows keeps them. A program without quotes may have spaces in its path.
pub fn split_command(line: &str) -> (String, String) {
    let s = line.trim();
    if let Some((exe, rest)) = s.strip_prefix('"').and_then(|r| r.split_once('"')) {
        return (exe.to_string(), rest.trim().to_string());
    }
    let low = s.to_ascii_lowercase();
    let end = low.match_indices(".exe").map(|m| m.0 + 4).find(|&e| low[e..].is_empty() || low[e..].starts_with([' ', ',', '"']));
    let (exe, rest) = end.map_or_else(|| s.split_once(' ').unwrap_or((s, "")), |e| s.split_at(e));
    (exe.to_string(), rest.trim().to_string())
}

/// The error number of a start that the person stopped: the question for permission was declined.
pub const CANCELLED: u32 = 1223;

/// Open a program or document the way Windows does it, without its error messages: the number says what went wrong.
/// Empty `args` and `dir` mean none.
pub fn open(owner: HWND, file: &str, args: &str, dir: &str) -> Result<(), u32> {
    use crate::wide::{pcw, to_wide_z};
    use windows::core::PCWSTR;
    use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW};
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let (file, args_w, dir_w) = (to_wide_z(file), to_wide_z(args), to_wide_z(dir));
    let mut si = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        hwnd: owner,
        lpFile: pcw(&file),
        lpParameters: if args.is_empty() { PCWSTR::null() } else { pcw(&args_w) },
        lpDirectory: if dir.is_empty() { PCWSTR::null() } else { pcw(&dir_w) },
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // SAFETY: the text lives until the call returns.
    unsafe { ShellExecuteExW(&mut si) }.map_err(|e| win32_code(&e))
}

/// `run` without arguments.
pub const PLAIN: [&str; 0] = [];

/// Start one of our own programs. When it does not work boot.log has a line, and with an `owner` the user is told.
pub fn run(owner: Option<HWND>, exe: &Path, args: &[impl AsRef<std::ffi::OsStr>]) -> bool {
    crate::start::Command::new(exe).args(args).spawn().map_err(|e| not_started(owner, exe, &e)).is_ok()
}

fn not_started(owner: Option<HWND>, exe: &Path, e: &std::io::Error) {
    use windows::core::HSTRING;
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
    let name = exe.file_name().unwrap_or_default().to_string_lossy();
    crate::log::log(&format!("not started: {name}: {e}"));
    if let Some(h) = owner {
        let parent = (!h.is_invalid()).then_some(h);
        // SAFETY: the texts live through the call; a window that is gone only makes the message stand alone.
        unsafe { MessageBoxW(parent, &HSTRING::from(e.to_string()), &HSTRING::from(&*name), MB_OK | MB_ICONERROR) };
    }
}

/// An HRESULT made of a Win32 error is given as that error.
fn win32_code(e: &windows::core::Error) -> u32 {
    let code = e.code().0 as u32;
    if code >> 16 == 0x8007 { code & 0xFFFF } else { code }
}

/// The window of this program that is in front, or none. Windows shows its question for permission in front only when
/// it belongs to such a window.
fn own_front_window() -> HWND {
    let mut pid = 0;
    // SAFETY: plain window calls; the id is written to a local.
    unsafe {
        let h = GetForegroundWindow();
        GetWindowThreadProcessId(h, Some(&mut pid));
        if pid == std::process::id() { h } else { HWND::default() }
    }
}

/// Returns `true` if a running process has an executable filename matching `exe` (case-insensitive).
pub fn process_running(exe: &str) -> bool {
    // SAFETY: process snapshot is created, iterated, and closed within this function.
    let Ok(snap) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return false;
    };
    // SAFETY: plain numbers, for which zeros are valid.
    let mut pe: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    pe.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
    let mut found = false;
    // SAFETY: `pe` says how large it is, and the snapshot is open.
    let mut ok = unsafe { Process32FirstW(snap, &mut pe) }.is_ok();
    while ok {
        if crate::wide::from_wide(&pe.szExeFile).eq_ignore_ascii_case(exe) {
            found = true;
            break;
        }
        // SAFETY: `pe` says how large it is, and the snapshot is open.
        ok = unsafe { Process32NextW(snap, &mut pe) }.is_ok();
    }
    // SAFETY: ours, and closed once.
    let _ = unsafe { CloseHandle(snap) };
    found
}

/// Full Win32 image path of process `pid`, or `None` if inaccessible/exited.
pub fn program_path(pid: u32) -> Option<String> {
    // SAFETY: handle is closed below; `len` starts at buffer capacity.
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = vec![0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
        let _ = CloseHandle(h);
        (ok && len > 0).then(|| String::from_utf16_lossy(&buf[..len as usize]))
    }
}

/// Friendly display name of process `pid`: PE `FileDescription`, else file stem, else `"Process <pid>"`.
pub fn program_name(pid: u32) -> String {
    let Some(path) = program_path(pid) else {
        return format!("Process {pid}");
    };
    crate::pe_info::version_field(&path, "FileDescription")
        .map(|d| d.trim().to_string())
        .filter(|d| !d.is_empty())
        .or_else(|| {
            std::path::Path::new(&path)
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
        })
        .unwrap_or_else(|| format!("Process {pid}"))
}

/// Outcome of launching a single elevated child process via UAC (`ShellExecuteExW` with `"runas"`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ElevatedResult {
    /// The elevated child ran and exited with this Win32 exit code.
    Exited(u32),
    /// The user declined the Windows UAC prompt (`ERROR_CANCELLED`).
    Cancelled,
    /// Launching the elevated process failed with this Win32/HRESULT error code.
    LaunchFailed(u32),
}

/// Returns true when the current process already runs with an elevated administrator token.
pub fn is_elevated() -> bool {
    // SAFETY: gives a handle that needs no closing.
    token_elevated(unsafe { windows::Win32::System::Threading::GetCurrentProcess() }).unwrap_or(false)
}

/// May this process move the window? Windows ignores that without an error when the window belongs to a program that
/// runs as administrator and this one doesn't.
pub fn may_move(h: HWND) -> bool {
    static OURS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *OURS.get_or_init(is_elevated) {
        return true;
    }
    let mut pid = 0u32;
    // SAFETY: the output is ours; a window that is gone gives 0. The handle is closed below.
    unsafe {
        GetWindowThreadProcessId(h, Some(&mut pid));
        let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return false };
        // A token that may not be read belongs to a program with more rights.
        let more = token_elevated(p).unwrap_or(true);
        let _ = CloseHandle(p);
        !more
    }
}

/// `None` = this process may not know.
fn token_elevated(process: HANDLE) -> Option<bool> {
    use windows::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
    use windows::Win32::System::Threading::OpenProcessToken;
    let mut tok = HANDLE::default();
    // SAFETY: the process handle is valid; the token is closed before returning.
    unsafe {
        OpenProcessToken(process, TOKEN_QUERY, &mut tok).ok()?;
        let mut elev = TOKEN_ELEVATION::default();
        let mut out_len = 0u32;
        let ok = GetTokenInformation(
            tok,
            TokenElevation,
            Some((&raw mut elev).cast()),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut out_len,
        )
        .is_ok();
        let _ = CloseHandle(tok);
        ok.then_some(elev.TokenIsElevated != 0)
    }
}

/// What came of asking Windows to start something as administrator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdminStart {
    Started,
    /// The question was declined, or nobody answered it for two minutes.
    Cancelled,
    /// Windows' error number.
    Failed(u32),
}

/// What to start as administrator.
pub enum AdminTarget<'a> {
    /// A program or document with its arguments and folder; empty text means none.
    File { file: &'a str, args: &'a str, dir: &'a str },
    /// An item of the shell by its parsing name. Windows runs the item's own command, so that a shortcut keeps its
    /// arguments.
    Item(&'a str),
}

/// Ask Windows once to start `target` as administrator, without waiting for the program itself.
///
/// The call returns only when the question is answered: never call it on a thread that has windows to serve. `owner`
/// should be in the foreground, otherwise Windows shows the question as a flashing button on the taskbar. COM has to
/// be initialised as a single-threaded apartment for `Item`.
pub fn start_as_admin(owner: HWND, target: AdminTarget) -> AdminStart {
    use crate::wide::{pcw, to_wide_z};
    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::ERROR_CANCELLED;
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{
        SHParseDisplayName, ShellExecuteExW, SEE_MASK_FLAG_NO_UI, SEE_MASK_INVOKEIDLIST, SEE_MASK_NOASYNC,
        SHELLEXECUTEINFOW,
    };
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let outcome = |r: windows::core::Result<()>| match r {
        Ok(()) => AdminStart::Started,
        Err(e) if e.code() == ERROR_CANCELLED.to_hresult() => AdminStart::Cancelled,
        Err(e) => AdminStart::Failed(win32_code(&e)),
    };
    let mut si = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        hwnd: owner,
        lpVerb: w!("runas"),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    match target {
        AdminTarget::File { file, args, dir } => {
            let (file, args_w, dir_w) = (to_wide_z(file), to_wide_z(args), to_wide_z(dir));
            si.lpFile = pcw(&file);
            si.lpParameters = if args.is_empty() { PCWSTR::null() } else { pcw(&args_w) };
            si.lpDirectory = if dir.is_empty() { PCWSTR::null() } else { pcw(&dir_w) };
            // SAFETY: the text lives until the call returns.
            outcome(unsafe { ShellExecuteExW(&mut si) })
        }
        AdminTarget::Item(name) => {
            let name = to_wide_z(name);
            let mut pidl = std::ptr::null_mut();
            // SAFETY: `pidl` is given back below; `si` uses it only during the call.
            unsafe {
                if let Err(e) = SHParseDisplayName(pcw(&name), None, &mut pidl, 0, None) {
                    return outcome(Err(e));
                }
                si.fMask |= SEE_MASK_INVOKEIDLIST;
                si.lpIDList = pidl.cast();
                let r = outcome(ShellExecuteExW(&mut si));
                CoTaskMemFree(Some(pidl.cast()));
                r
            }
        }
    }
}

/// The button Windows leaves on the taskbar when the question for administrator rights can't come to the front. Its
/// process runs as the system, so the class name is all there is to go by.
pub fn is_admin_question(h: HWND) -> bool {
    window_class_name(h) == "$$$Secure UAP Dummy Window Class For Interim Dialog"
}

/// Launch `exe` once with Windows UAC (`runas`), preserving working directory and arguments, waiting for
/// completion, and capturing the real child exit code. Never retries on cancellation or failure.
pub fn run_elevated(
    owner: HWND,
    exe: &Path,
    args: &str,
    work_dir: &Path,
    show: i32,
) -> ElevatedResult {
    use crate::wide::{pcw, to_wide_z};
    use windows::Win32::Foundation::{GetLastError, ERROR_CANCELLED};
    use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject, INFINITE};
    use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
    use windows::Win32::UI::WindowsAndMessaging::IsWindow;
    let file = to_wide_z(&exe.to_string_lossy());
    let params = to_wide_z(args);
    let dir = to_wide_z(&work_dir.to_string_lossy());
    let verb = to_wide_z("runas");
    // SAFETY: no pointers; a window that is gone gives an error.
    let hwnd = if !owner.0.is_null() && unsafe { IsWindow(Some(owner)) }.as_bool() {
        owner
    } else {
        own_front_window()
    };
    let mut si = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        hwnd,
        lpVerb: pcw(&verb),
        lpFile: pcw(&file),
        lpParameters: pcw(&params),
        lpDirectory: if work_dir.as_os_str().is_empty() { windows::core::PCWSTR::null() } else { pcw(&dir) },
        nShow: show,
        ..Default::default()
    };
    // SAFETY: all wide buffers live across `ShellExecuteExW`; `si.hProcess` is waited on and closed once.
    unsafe {
        match ShellExecuteExW(&mut si) {
            Ok(()) if !si.hProcess.is_invalid() => {
                WaitForSingleObject(si.hProcess, INFINITE);
                let mut code = 1u32;
                let got = GetExitCodeProcess(si.hProcess, &mut code).is_ok();
                let _ = CloseHandle(si.hProcess);
                if got { ElevatedResult::Exited(code) } else { ElevatedResult::LaunchFailed(GetLastError().0) }
            }
            Ok(()) => ElevatedResult::LaunchFailed(0),
            Err(_) if GetLastError() == ERROR_CANCELLED => ElevatedResult::Cancelled,
            Err(e) => ElevatedResult::LaunchFailed(e.code().0 as u32),
        }
    }
}

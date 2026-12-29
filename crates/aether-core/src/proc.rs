//! Shared process, window-classification, and quick-note file helpers.
//!
//! Extracted from `shell` so standalone tools (`aether`, `aetherfiles`, etc.) can query process
//! command lines, identify taskbar-eligible windows, and append quick notes without pulling in
//! shell global state or UI modules.

use std::io::Write;
use std::path::Path;

use windows::core::PWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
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
    GetClassNameW, GetWindow, GetWindowLongW, GetWindowTextLengthW, GetWindowThreadProcessId,
    IsWindowVisible, GWL_EXSTYLE, GW_OWNER, WS_EX_APPWINDOW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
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
    let mut pbi: ProcessBasicInfo = unsafe { std::mem::zeroed() };
    let mut ret: u32 = 0;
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
        let _ = unsafe { CloseHandle(h) };
        return None;
    }
    // 64-bit PEB: ProcessParameters pointer at offset 0x20; RTL_USER_PROCESS_PARAMETERS.CommandLine at offset 0x70.
    let mut proc_params: usize = 0;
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
        let _ = unsafe { CloseHandle(h) };
        return None;
    }
    let mut cmd_us: UnicodeString = unsafe { std::mem::zeroed() };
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
        let _ = unsafe { CloseHandle(h) };
        return None;
    }
    let byte_len = (cmd_us.length as usize).min(4096);
    let mut buf = vec![0u16; byte_len / 2];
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

/// Core Win32 check for whether `h` is a top-level user application window eligible for a taskbar
/// or window list (excluding tool/owned/cloaked/shell windows and windows owned by the current PID).
pub fn is_task_window(h: HWND) -> bool {
    // SAFETY: read-only window property queries.
    if !unsafe { IsWindowVisible(h) }.as_bool() {
        return false;
    }
    let ex = unsafe { GetWindowLongW(h, GWL_EXSTYLE) } as u32;
    if (ex & WS_EX_APPWINDOW.0) == 0 {
        if (ex & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0)) != 0 {
            return false;
        }
        if matches!(unsafe { GetWindow(h, GW_OWNER) }, Ok(o) if !o.0.is_null()) {
            return false;
        }
    }
    let mut cloaked: u32 = 0;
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
    if unsafe { GetWindowTextLengthW(h) } == 0 {
        return false;
    }
    let mut pid: u32 = 0;
    unsafe { GetWindowThreadProcessId(h, Some(&mut pid as *mut u32)) };
    if pid == unsafe { GetCurrentProcessId() } {
        return false;
    }
    !matches!(
        window_class_name(h).as_str(),
        "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" | "RainmeterMeterWindow"
    )
}

/// Append one timestamped line to the shared quick-notes file (`notes.txt`), writing a UTF-8 BOM
/// when creating a new empty file so Notepad detects UTF-8 reliably.
pub fn note_append(path: &Path, text: &str) -> Result<(), String> {
    // SAFETY: reads local system time into a value struct.
    let st = unsafe { GetLocalTime() };
    let line = format!(
        "{:04}-{:02}-{:02} {:02}.{:02}  {}\r\n",
        st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, text
    );
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|e| e.to_string())?;
    if f.metadata().is_ok_and(|m| m.len() == 0) {
        let _ = f.write_all(&[0xEF, 0xBB, 0xBF]);
    }
    f.write_all(line.as_bytes()).map_err(|e| e.to_string())
}

/// Returns `true` if a running process has an executable filename matching `exe` (case-insensitive).
pub fn process_running(exe: &str) -> bool {
    // SAFETY: process snapshot is created, iterated, and closed within this function.
    let Ok(snap) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return false;
    };
    let mut pe: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    pe.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
    let mut found = false;
    let mut ok = unsafe { Process32FirstW(snap, &mut pe) }.is_ok();
    while ok {
        if crate::wide::from_wide(&pe.szExeFile).eq_ignore_ascii_case(exe) {
            found = true;
            break;
        }
        ok = unsafe { Process32NextW(snap, &mut pe) }.is_ok();
    }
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

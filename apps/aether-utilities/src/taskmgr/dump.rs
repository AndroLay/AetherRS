//! Everything a process has in memory, as a file for its developer.

use std::cell::Cell;
use std::fs::File;
use std::os::windows::io::AsRawHandle;
use std::path::PathBuf;

use aether_core::sync::Mailbox;
use windows::Win32::Foundation::{CloseHandle, HANDLE, HMODULE, HWND, LPARAM};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_DUP_HANDLE, PROCESS_QUERY_INFORMATION, PROCESS_VM_READ};
use windows::Win32::UI::WindowsAndMessaging::WM_APP;

use super::actions;

/// How it went: the text, and whether it is good news.
pub(super) const WM_DUMPED: u32 = WM_APP + 13;
static DUMPED: Mailbox<(String, bool)> = Mailbox::new();

/// What the window was told with [`WM_DUMPED`].
pub(super) fn said(h: HWND, lp: LPARAM) -> Option<(String, bool)> {
    DUMPED.take(h, lp)
}

/// `MiniDumpWithFullMemory`, and with it handles, unloaded modules, the map of the memory, and the times of threads.
const EVERYTHING: u32 = 0x2 | 0x4 | 0x20 | 0x800 | 0x1000;

type Write = unsafe extern "system" fn(HANDLE, u32, HANDLE, u32, *const (), *const (), *const ()) -> i32;

/// Writes the file beside the window, which can take a while, and shows it in File Explorer.
pub(super) fn start(h: HWND, pid: u32, name: &str) {
    let owner = h.0 as isize;
    let stem: String = name.trim_end_matches(".exe").chars().filter(|c| c.is_alphanumeric() || " -_.".contains(*c)).take(80).collect();
    let file = std::env::temp_dir().join(format!("{stem}_{pid}.dmp"));
    std::thread::spawn(move || {
        let said = match write(pid, &file) {
            Ok(()) => {
                let _ = actions::open_location(&file.to_string_lossy());
                ("The memory of the process is in a file. It can hold passwords and documents, so share it with care.".to_string(), true)
            }
            Err(e) => {
                // A part of it is of no use to anybody.
                let _ = std::fs::remove_file(&file);
                (e, false)
            }
        };
        let _ = DUMPED.post_raw(owner, WM_DUMPED, 0, said);
    });
}

fn write(pid: u32, file: &PathBuf) -> actions::Res {
    // Loaded only when somebody wants a file.
    let dll = Cell::new(HMODULE::default());
    let found = aether_core::lazy::w12_lazy_proc(&dll, "dbghelp.dll", "MiniDumpWriteDump").ok_or("Windows could not write the file")?;
    // SAFETY: the type is the one of `minidumpapiset.h`; three of its pointers may be missing.
    let dump = unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize, Write>(found) };
    // SAFETY: both the process and the file stay open until the call returns; the process is closed once.
    unsafe {
        let p = OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ | PROCESS_DUP_HANDLE, false, pid).map_err(actions::err_text)?;
        let r = if actions::is_critical(p) {
            // The memory of `lsass.exe` holds the passwords of everybody who is signed in.
            Err("This is a critical Windows process. Its memory can't be saved.".to_string())
        } else {
            File::create(file).map_err(|e| e.to_string()).and_then(|f| {
                let done = dump(p, pid, HANDLE(f.as_raw_handle()), EVERYTHING, std::ptr::null(), std::ptr::null(), std::ptr::null());
                if done != 0 { Ok(()) } else { Err("Windows could not write the file. Is there enough space on the disk?".to_string()) }
            })
        };
        let _ = CloseHandle(p);
        r
    }
}

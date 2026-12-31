//! What is written down when one of AetherRS' programs ends by a fault: one line in `logs\crash.log`. The file stays on
//! this PC; nothing sends it anywhere.
//!
//! ```text
//! 2026-12-31 10:11:12 aetherfiles 0.8.0 panic at src\files\tabs.rs:40:9 thread=main: index out of bounds
//! 2026-12-31 10:11:12 aethershell 0.8.0 exception 0xC0000005 rva=0x1A3F40 in d2d1.dll reading 0x18 own=0x5D210,0x5C3A8
//! ```
//!
//! `own` = the places in our own program that led there, the nearest first. `docs/RELEASING.md` says how the symbols turn
//! such a number into a line of code.
//!
//! After an exception the heap can be broken and the stack nearly full. That way uses neither: the names are made when
//! the program starts, and the line is put together in a small buffer.

use std::ffi::c_void;
use std::fmt::{self, Write as _};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, EXCEPTION_ACCESS_VIOLATION};
use windows::Win32::Storage::FileSystem::{
    CreateDirectoryW, CreateFileW, GetFileSizeEx, MoveFileExW, WriteFile, FILE_APPEND_DATA, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_DELETE,
    FILE_SHARE_READ, FILE_SHARE_WRITE, MOVEFILE_REPLACE_EXISTING, OPEN_ALWAYS,
};
use windows::Win32::System::Diagnostics::Debug::{
    RtlCaptureStackBackTrace, SetUnhandledExceptionFilter, EXCEPTION_CONTINUE_SEARCH, EXCEPTION_EXECUTE_HANDLER, EXCEPTION_POINTERS,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{VirtualQuery, MEMORY_BASIC_INFORMATION, MEM_IMAGE};
use windows::Win32::System::ProcessStatus::K32GetMappedFileNameW;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::GetCurrentProcess;

use crate::wide::to_wide_z;

/// The file starts anew when it is larger; the one before stays as `crash.old.log`.
const MOST_FILE: i64 = 256 * 1024;
/// A longer line is cut.
const MOST_LINE: usize = 1024;
/// So many places of our own program are named.
const MOST_OWN: usize = 8;

/// What a program does besides writing the line.
pub struct Also {
    /// Adds to the line of an exception how things stood. It must not wait for anything and must not allocate.
    pub note: fn(&mut dyn fmt::Write),
    /// Gives back what the user would miss.
    pub after: fn(),
}

/// The names, made while everything still works.
struct Names {
    app: &'static str,
    folder: Vec<u16>,
    file: Vec<u16>,
    old: Vec<u16>,
}

static NAMES: OnceLock<Names> = OnceLock::new();
static ALSO: OnceLock<Also> = OnceLock::new();

/// Beside the installed programs. The installer in the folder of downloads leaves nothing there: it writes where AetherRS
/// is usually installed.
fn folder() -> PathBuf {
    let here = crate::log::exe_dir();
    if here.join("aethershell.exe").is_file() {
        return here.join("logs");
    }
    let local = std::env::var_os("LOCALAPPDATA").map_or_else(std::env::temp_dir, PathBuf::from);
    local.join("AetherRS").join("logs")
}

pub fn crash_log_path() -> PathBuf {
    folder().join("crash.log")
}

/// Everything that is written down, the oldest first. Empty = nothing ever happened.
pub fn read() -> String {
    let part = |name| std::fs::read(folder().join(name)).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    part("crash.old.log") + &part("crash.log")
}

/// Forgets everything that is written down.
pub fn clear() -> std::io::Result<()> {
    for name in ["crash.old.log", "crash.log"] {
        match std::fs::remove_file(folder().join(name)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    }
    Ok(())
}

/// From now on, a panic and an exception nobody catches are written down under this name.
pub fn install_crash_hook(app: &'static str) {
    let folder = folder();
    let wide = |name: &str| to_wide_z(&folder.join(name).to_string_lossy());
    let names = Names { app, folder: to_wide_z(&folder.to_string_lossy()), file: wide("crash.log"), old: wide("crash.old.log") };
    if NAMES.set(names).is_err() {
        return;
    }
    // SAFETY: `exception` stays valid as long as the program runs.
    unsafe { SetUnhandledExceptionFilter(Some(exception)) };
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let mut l = Line::begin(app);
        let _ = write!(l, "panic at ");
        let _ = match info.location() {
            Some(at) => write!(l, "{at}"),
            None => write!(l, "an unknown place"),
        };
        let what = info.payload();
        let what = what.downcast_ref::<&str>().copied().or_else(|| what.downcast_ref::<String>().map(String::as_str));
        let _ = write!(l, " thread={}: {}", std::thread::current().name().unwrap_or("?"), what.unwrap_or("no message"));
        l.save();
        if let Some(also) = ALSO.get() {
            (also.after)();
        }
        before(info);
    }));
}

/// What else this program does after a crash. For the shell, which gives the Windows taskbar back.
pub fn also(also: Also) {
    let _ = ALSO.set(also);
}

/// Writes a line of one's own, for what a program notices about another one.
pub fn note(text: fmt::Arguments) {
    let mut l = Line::begin(NAMES.get().map_or("?", |n| n.app));
    let _ = l.write_fmt(text);
    l.save();
}

/// One line of the file, in a buffer on the stack.
struct Line {
    text: [u8; MOST_LINE],
    len: usize,
}

impl fmt::Write for Line {
    /// What doesn't fit is left out, and a new line doesn't start one.
    fn write_str(&mut self, s: &str) -> fmt::Result {
        for c in s.chars() {
            let c = if c.is_control() { ' ' } else { c };
            // Two bytes are for the end of the line.
            if self.len + c.len_utf8() > MOST_LINE - 2 {
                break;
            }
            self.len += c.encode_utf8(&mut self.text[self.len..]).len();
        }
        Ok(())
    }
}

impl Line {
    fn begin(app: &str) -> Line {
        let mut l = Line { text: [0; MOST_LINE], len: 0 };
        // SAFETY: only a question to Windows.
        let t = unsafe { GetLocalTime() };
        let _ = write!(l, "{:04}-{:02}-{:02} {:02}:{:02}:{:02} ", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond);
        let _ = write!(l, "{app} {} ", env!("CARGO_PKG_VERSION"));
        l
    }

    fn save(mut self) {
        let Some(names) = NAMES.get() else { return };
        self.text[self.len..self.len + 2].copy_from_slice(b"\r\n");
        let line = &self.text[..self.len + 2];
        let open = || {
            let share = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
            // SAFETY: the name ends with a zero and lives as long as the program.
            unsafe { CreateFileW(PCWSTR(names.file.as_ptr()), FILE_APPEND_DATA.0, share, None, OPEN_ALWAYS, FILE_ATTRIBUTE_NORMAL, None) }
        };
        // SAFETY: the names end with a zero and live as long as the program; every handle is closed once.
        unsafe {
            let _ = CreateDirectoryW(PCWSTR(names.folder.as_ptr()), None);
            let Ok(mut f) = open() else { return };
            let mut size = 0;
            if GetFileSizeEx(f, &mut size).is_ok() && size > MOST_FILE {
                let _ = CloseHandle(f);
                let _ = MoveFileExW(PCWSTR(names.file.as_ptr()), PCWSTR(names.old.as_ptr()), MOVEFILE_REPLACE_EXISTING);
                match open() {
                    Ok(new) => f = new,
                    Err(_) => return,
                }
            }
            let _ = WriteFile(f, Some(line), None, None);
            let _ = CloseHandle(f);
        }
    }
}

/// Where the program or library begins that has this address. `VirtualQuery` needs no lock of the loader, which the
/// thread that failed may hold.
fn image_of(at: *const c_void) -> Option<usize> {
    let mut m = MEMORY_BASIC_INFORMATION::default();
    // SAFETY: `m` has the given size; any address may be asked about.
    let got = unsafe { VirtualQuery(Some(at), &mut m, size_of::<MEMORY_BASIC_INFORMATION>()) };
    (got != 0 && m.Type == MEM_IMAGE).then_some(m.AllocationBase as usize)
}

/// Windows calls it for an exception nobody caught.
///
/// # Safety
/// `info` is what Windows gives to such a function.
unsafe extern "system" fn exception(info: *const EXCEPTION_POINTERS) -> i32 {
    // The shell ends at once, so that it is started again. For the others Windows does what it always does, so that the
    // crash is in its log too.
    let answer = if ALSO.get().is_some() { EXCEPTION_EXECUTE_HANDLER } else { EXCEPTION_CONTINUE_SEARCH };
    // A fault while the first one is written down doesn't begin again.
    static ONCE: AtomicBool = AtomicBool::new(false);
    if ONCE.swap(true, Ordering::SeqCst) {
        return answer;
    }
    let mut l = Line::begin(NAMES.get().map_or("?", |n| n.app));
    // SAFETY: Windows gives pointers to its own record, valid during this call.
    let record = unsafe { info.as_ref().and_then(|i| i.ExceptionRecord.as_ref()) };
    if let Some(r) = record {
        let at = r.ExceptionAddress;
        let _ = write!(l, "exception 0x{:08X} ", r.ExceptionCode.0);
        match image_of(at) {
            Some(base) => {
                let mut name = [0u16; 400];
                // SAFETY: the name is written into the buffer, up to its length.
                let n = unsafe { K32GetMappedFileNameW(GetCurrentProcess(), at, &mut name) } as usize;
                let name = &name[..n.min(name.len())];
                let file = name.rsplit(|&c| c == u16::from(b'\\')).next().unwrap_or_default();
                let _ = write!(l, "rva=0x{:X} in ", at as usize - base);
                char::decode_utf16(file.iter().copied()).for_each(|c| {
                    let _ = l.write_char(c.unwrap_or('?'));
                });
            }
            None => {
                let _ = write!(l, "at 0x{:X}, outside of any program", at as usize);
            }
        }
        if r.ExceptionCode == EXCEPTION_ACCESS_VIOLATION && r.NumberParameters >= 2 {
            let how = match r.ExceptionInformation[0] {
                0 => "reading",
                1 => "writing",
                _ => "running",
            };
            let _ = write!(l, " {how} 0x{:X}", r.ExceptionInformation[1]);
        }
    }
    own_places(&mut l);
    if let Some(also) = ALSO.get() {
        (also.note)(&mut l);
    }
    l.save();
    if let Some(also) = ALSO.get() {
        (also.after)();
    }
    answer
}

/// The places in our own program that led to the fault. This file's own come first and are left out.
fn own_places(l: &mut Line) {
    let mut frames = [std::ptr::null_mut::<c_void>(); 62];
    // SAFETY: the list is filled up to its length; the name is that of this program.
    let (n, me) = unsafe { (RtlCaptureStackBackTrace(2, &mut frames, None) as usize, GetModuleHandleW(None)) };
    let Ok(me) = me.map(|m| m.0 as usize) else { return };
    let mut found = 0;
    for &f in &frames[..n.min(frames.len())] {
        if found < MOST_OWN && image_of(f) == Some(me) {
            let _ = write!(l, "{}0x{:X}", if found == 0 { " own=" } else { "," }, f as usize - me);
            found += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_stays_one_line_and_ends_whole() {
        let mut l = Line::begin("aethertest");
        let start = l.len;
        let _ = write!(l, "first\r\nsecond {}", "ü".repeat(MOST_LINE));
        let text = std::str::from_utf8(&l.text[..l.len]).expect("whole characters");
        assert!(text[start..].starts_with("first  second ü") && !text.contains(['\r', '\n']));
        assert!(l.len <= MOST_LINE - 2 && l.len > MOST_LINE - 5);
        assert!(text.contains(" aethertest ") && text.starts_with("20"));
    }

    #[test]
    fn an_address_has_its_program() {
        let here = an_address_has_its_program as *const c_void;
        // SAFETY: only a question to Windows.
        let me = unsafe { GetModuleHandleW(None) }.expect("this program");
        assert_eq!(image_of(here), Some(me.0 as usize));
        let on_the_stack = 0u8;
        assert_eq!(image_of((&raw const on_the_stack).cast()), None);
        assert_eq!(image_of(std::ptr::null()), None);
    }
}

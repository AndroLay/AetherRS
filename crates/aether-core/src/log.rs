//! Catatan ke `boot.log` di folder exe.
//!
//! Pengganti `Log()` di aetherboot.c (baris 34) dan `DiagLog()` di w12diag.inc (baris 26).
//! Format sama dengan C++: "YYYY-MM-DD HH:MM:SS pesan\r\n" dalam UTF-8, mode append.
//! Kegagalan tulis diabaikan (sama seperti versi C++).

use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;

use windows::Win32::System::SystemInformation::GetLocalTime;

/// Folder exe yang sedang berjalan (setara `g_dir` di C++).
pub fn exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Path lengkap `boot.log` di folder exe.
pub fn boot_log_path() -> PathBuf {
    exe_dir().join("boot.log")
}

/// Stempel waktu lokal "YYYY-MM-DD HH:MM:SS".
pub fn timestamp() -> String {
    let st = unsafe { GetLocalTime() };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond
    )
}

/// Remove stale `*.exe.prev` binaries left behind after a live binary swap (silently ignores locked files).
pub fn cleanup_prev_binaries() -> usize {
    let dir = exe_dir();
    let Ok(rd) = std::fs::read_dir(&dir) else {
        return 0;
    };
    let mut removed = 0usize;
    for ent in rd.flatten() {
        let path = ent.path();
        let name = ent.file_name();
        let lower = name.to_string_lossy().to_ascii_lowercase();
        if lower.ends_with(".exe.prev") && path.is_file() && std::fs::remove_file(&path).is_ok() {
            removed += 1;
        }
    }
    removed
}

/// Tambahkan satu baris ke boot.log.
///
/// Pesan dipotong kasar pada 1000 karakter (C++ memakai buffer 1200 wchar).
pub fn log(msg: &str) {
    let text: String = msg.chars().take(1000).collect();
    let line = format!("{} {}\r\n", timestamp(), text);
    if let Ok(mut f) = OpenOptions::new()
        .create(true)
        .append(true)
        .open(boot_log_path())
    {
        let _ = f.write_all(line.as_bytes());
    }
}

/// A window message took long enough to be felt. Written at most once every five seconds, so a slow disk
/// cannot fill the log.
pub fn note_stall(took: std::time::Duration, msg: u32, wparam: usize) {
    use std::sync::atomic::{AtomicU64, Ordering};
    static LAST: AtomicU64 = AtomicU64::new(0);
    // Right clicks, title bars and presses run menus and drags inside the message: that is the user, not a stall.
    if took.as_millis() < 250 || matches!(msg, 0x7B | 0xA1 | 0xA4 | 0xA5 | 0x112 | 0x201 | 0x204 | 0x205) {
        return;
    }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    if now.saturating_sub(LAST.swap(now, Ordering::Relaxed)) >= 5 {
        log(&format!("stall: message 0x{msg:X} (wParam 0x{wparam:X}) took {} ms", took.as_millis()));
    }
}

/// Gives heap memory that is no longer used back to Windows, including the per-size caches of every heap in the
/// process. Costs a fraction of a millisecond and never pushes pages in use out of RAM.
pub fn trim_heaps() {
    use windows::Win32::System::Memory::{GetProcessHeap, HeapCompact, HeapSetInformation, HEAP_FLAGS, HEAP_INFORMATION_CLASS};
    #[repr(C)]
    struct OptimizeResources {
        version: u32,
        flags: u32,
    }
    const HEAP_OPTIMIZE_RESOURCES: HEAP_INFORMATION_CLASS = HEAP_INFORMATION_CLASS(3);
    let o = OptimizeResources { version: 1, flags: 0 };
    // SAFETY: the structure is the documented HEAP_OPTIMIZE_RESOURCES_INFORMATION; a null heap means all heaps.
    unsafe {
        let _ = HeapSetInformation(None, HEAP_OPTIMIZE_RESOURCES, Some(&o as *const OptimizeResources as *const _), std::mem::size_of::<OptimizeResources>());
        if let Ok(heap) = GetProcessHeap() {
            let _ = HeapCompact(heap, HEAP_FLAGS(0));
        }
    }
}

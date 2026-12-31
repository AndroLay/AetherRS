//! Writes to `boot.log` in the program folder.
//! One line per message: "YYYY-MM-DD HH:MM:SS message\r\n" in UTF-8, appended. A failed write is ignored.

use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;

use windows::Win32::System::SystemInformation::GetLocalTime;

/// The folder of the running program.
pub fn exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."))
}

/// The full path of `boot.log` in the program folder.
pub fn boot_log_path() -> PathBuf {
    exe_dir().join("boot.log")
}

/// Local time as "YYYY-MM-DD HH:MM:SS".
pub fn timestamp() -> String {
    // SAFETY: only a question to Windows.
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

/// Adds one line to boot.log.
/// Messages are cut at 1000 characters.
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

thread_local! {
    /// Steps of the message that is being handled which took long themselves.
    static SLOW: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

/// Does one step of a message. When it takes long, the line about the stall names it.
pub fn timed<R>(what: &str, step: impl FnOnce() -> R) -> R {
    let t = std::time::Instant::now();
    let r = step();
    let ms = t.elapsed().as_millis();
    if ms >= 40 {
        SLOW.with(|s| *s.borrow_mut() += &format!(", {what} {ms}"));
    }
    r
}

/// The slow steps so far, for a line of one's own. The line about the stall does not repeat them.
pub fn slow_steps() -> String {
    SLOW.with(|s| std::mem::take(&mut *s.borrow_mut()))
}

/// A window message took long enough to be felt. Written at most once every five seconds, so a slow disk
/// cannot fill the log.
pub fn note_stall(took: std::time::Duration, hwnd: windows::Win32::Foundation::HWND, msg: u32, wparam: usize) {
    let slow = SLOW.with(|s| std::mem::take(&mut *s.borrow_mut()));
    use std::sync::atomic::{AtomicU64, Ordering};
    static LAST: AtomicU64 = AtomicU64::new(0);
    // Right clicks, title bars and presses run menus and drags inside the message: that is the user, not a stall.
    if took.as_millis() < 250 || matches!(msg, 0x7B | 0xA1 | 0xA4 | 0xA5 | 0x112 | 0x201 | 0x204 | 0x205) {
        return;
    }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    if now.saturating_sub(LAST.swap(now, Ordering::Relaxed)) >= 5 {
        let mut name = [0u16; 64];
        // SAFETY: a buffer of our own; a window that is gone gives 0.
        let n = unsafe { windows::Win32::UI::WindowsAndMessaging::GetClassNameW(hwnd, &mut name) }.max(0) as usize;
        let class = if n == 0 { "?".to_string() } else { String::from_utf16_lossy(&name[..n]) };
        log(&format!("stall: message 0x{msg:X} (wParam 0x{wparam:X}) to {class} took {} ms{slow}", took.as_millis()));
    }
}

/// All heaps of this process: (bytes in use, bytes taken from Windows). The difference is what lies idle between
/// used pieces; it tells a leak from memory that is only spread out.
pub fn heap_use() -> (usize, usize) {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::Memory::{GetProcessHeaps, HeapSummary, HEAP_SUMMARY};
    let mut heaps = [HANDLE::default(); 64];
    // SAFETY: Windows fills as many places as there are; every heap is one of this process.
    unsafe {
        let n = (GetProcessHeaps(&mut heaps) as usize).min(heaps.len());
        heaps[..n].iter().fold((0, 0), |sum, h| {
            let mut s = HEAP_SUMMARY { cb: std::mem::size_of::<HEAP_SUMMARY>() as u32, ..Default::default() };
            if HeapSummary(*h, 0, &mut s).as_bool() { (sum.0 + s.cbAllocated, sum.1 + s.cbCommitted) } else { sum }
        })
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

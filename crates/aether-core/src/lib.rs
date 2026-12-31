//! `aether-core`: lightweight foundational primitives shared across AetherRS crates and apps.
//!
//! - `sync::SyncCell`: single-threaded UI-state wrapper with explicit safety contract.
//! - `wide`: zero-bloat UTF-8 <-> UTF-16 helpers for Win32 APIs.
//! - `crash`: local-only panic hook writing diagnostics to `%LOCALAPPDATA%\AetherRS\logs\crash.log`
//!   (zero telemetry, zero network).

#![deny(clippy::undocumented_unsafe_blocks)]
#![deny(unsafe_op_in_unsafe_fn)]

pub mod anim;
pub mod app_frame;
pub mod background;
pub mod base64;
pub mod canvas;
pub mod clipboard;
pub mod com;
pub mod copydata;
pub mod corners;
pub mod crypto;
pub mod diag;
pub mod dialogs;
pub mod envs;
pub mod glyphs;
pub mod few;
pub mod fmt;
pub mod hash;
pub mod ini;
pub mod instance;
pub mod lang;
pub mod lazy;
pub mod local_time;
pub mod log;
pub mod menu;
pub mod motion;
pub mod pe_info;
pub mod proc;
pub mod procs;
pub mod profile;
pub mod reg;
pub mod save;
pub mod scroll_math;
pub mod text_edit;
pub mod trace;
pub mod uia;
pub mod worker;

pub use scroll_math::{clamp_f32_safe, clamp_i32_safe, ScrollbarMetrics};

pub mod sync {
    use std::collections::VecDeque;
    use std::ffi::c_void;
    use std::marker::PhantomData;
    use std::ops::Deref;
    use std::sync::atomic::{AtomicBool, AtomicI32, AtomicIsize, AtomicU32, AtomicUsize, Ordering};
    use std::sync::Mutex;

    use windows::Win32::Foundation::{HANDLE, HINSTANCE, HWND, LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{IsWindow, PostMessageW, HHOOK};

    /// Thread-safe Win32 message payload queue that eliminates raw heap pointers in `LPARAM`
    /// (`Box::into_raw` / `Box::from_raw`). Senders push `T` and wake the UI thread with `LPARAM(0)`;
    /// receivers drain queued values safely even if external processes forge `WM_APP+N` messages.
    pub struct MsgQueue<T>(Mutex<VecDeque<T>>);

    impl<T> MsgQueue<T> {
        pub const fn new() -> Self {
            Self(Mutex::new(VecDeque::new()))
        }

        /// Enqueue `val` and wake `hwnd` with `PostMessageW(hwnd, msg, WPARAM(wp), LPARAM(0))`.
        /// If `PostMessageW` fails, pops `val` back out and returns `Err(val)`.
        pub fn post(&self, hwnd: HWND, msg: u32, wp: usize, val: T) -> Result<(), T> {
            if hwnd.0.is_null() {
                return Err(val);
            }
            {
                let mut q = match self.0.lock() {
                    Ok(g) => g,
                    Err(e) => e.into_inner(),
                };
                q.push_back(val);
            }
            // SAFETY: sends only a zero LPARAM wake-up notification; payload lives safely in `Mutex`.
            if unsafe { PostMessageW(Some(hwnd), msg, WPARAM(wp), LPARAM(0)) }.is_ok() {
                Ok(())
            } else {
                let mut q = match self.0.lock() {
                    Ok(g) => g,
                    Err(e) => e.into_inner(),
                };
                match q.pop_back() {
                    Some(v) => Err(v),
                    None => Ok(()),
                }
            }
        }

        /// Convenience wrapper when the target HWND is stored as an `isize`.
        pub fn post_raw(&self, hwnd_raw: isize, msg: u32, wp: usize, val: T) -> Result<(), T> {
            self.post(HWND(hwnd_raw as *mut c_void), msg, wp, val)
        }

        /// Pop the oldest queued item.
        pub fn pop(&self) -> Option<T> {
            let mut q = match self.0.lock() {
                Ok(g) => g,
                Err(e) => e.into_inner(),
            };
            q.pop_front()
        }

        /// Drain all queued items in FIFO order.
        pub fn drain(&self) -> Vec<T> {
            let mut q = match self.0.lock() {
                Ok(g) => g,
                Err(e) => e.into_inner(),
            };
            q.drain(..).collect()
        }
    }

    /// A value on its way to one window. The message carries only a number in `LPARAM`; the value waits here
    /// until that window takes it. A message made up by another program finds nothing, and with several windows
    /// in one process each gets its own values. `MsgQueue` has neither: it hands the oldest value to whoever asks.
    pub struct Mailbox<T> {
        next: AtomicUsize,
        waiting: Mutex<VecDeque<(usize, isize, T)>>,
    }

    impl<T> Mailbox<T> {
        #[allow(clippy::new_without_default)] // only ever a `static`
        pub const fn new() -> Self {
            Self { next: AtomicUsize::new(1), waiting: Mutex::new(VecDeque::new()) }
        }

        /// Send `val` with message `msg`. The value comes back when Windows does not take the message.
        pub fn post(&self, hwnd: HWND, msg: u32, wp: usize, val: T) -> Result<(), T> {
            let to = hwnd.0 as isize;
            if to == 0 {
                return Err(val);
            }
            self.forget_closed(to);
            let ticket = self.next.fetch_add(1, Ordering::Relaxed);
            self.lock().push_back((ticket, to, val));
            // SAFETY: the message carries two numbers.
            if unsafe { PostMessageW(Some(hwnd), msg, WPARAM(wp), LPARAM(ticket as isize)) }.is_ok() {
                return Ok(());
            }
            self.remove(ticket, to).map_or(Ok(()), Err)
        }

        /// `post` for threads that keep the window as a number.
        pub fn post_raw(&self, hwnd: isize, msg: u32, wp: usize, val: T) -> Result<(), T> {
            self.post(HWND(hwnd as *mut c_void), msg, wp, val)
        }

        /// The value of the message that `hwnd` is handling. None when the message did not come from `post`.
        pub fn take(&self, hwnd: HWND, lp: LPARAM) -> Option<T> {
            self.remove(lp.0 as usize, hwnd.0 as isize)
        }

        fn remove(&self, ticket: usize, to: isize) -> Option<T> {
            let mut w = self.lock();
            let at = w.iter().position(|e| e.0 == ticket && e.1 == to)?;
            w.remove(at).map(|e| e.2)
        }

        /// A window that closed before its messages came never takes them.
        fn forget_closed(&self, except: isize) {
            let mut gone = Vec::new();
            {
                let mut w = self.lock();
                let mut i = 0;
                while i < w.len() {
                    let h = w[i].1;
                    // SAFETY: only asks whether the window exists.
                    if h != except && !unsafe { IsWindow(Some(HWND(h as *mut c_void))) }.as_bool() {
                        gone.extend(w.remove(i));
                    } else {
                        i += 1;
                    }
                }
            }
            // Dropped after the lock: a value may send messages of its own while it goes.
            drop(gone);
        }

        fn lock(&self) -> std::sync::MutexGuard<'_, VecDeque<(usize, isize, T)>> {
            self.waiting.lock().unwrap_or_else(|e| e.into_inner())
        }
    }

    static UI_THREAD_ID: AtomicU32 = AtomicU32::new(0);

    /// The current thread is the one that `SyncCell`s belong to. Without this call nothing is checked, so unit tests
    /// may run side by side.
    pub fn bind_ui_thread() {
        // SAFETY: GetCurrentThreadId has no preconditions.
        let tid = unsafe { windows::Win32::System::Threading::GetCurrentThreadId() };
        UI_THREAD_ID.store(tid, Ordering::Release);
    }

    /// Looks at who uses a `SyncCell`. A function of its own, so that each of the many places only holds a call.
    #[inline(never)]
    fn check_thread() {
        let owner = UI_THREAD_ID.load(Ordering::Relaxed);
        // SAFETY: GetCurrentThreadId has no preconditions.
        if owner != 0 && owner != unsafe { windows::Win32::System::Threading::GetCurrentThreadId() } {
            wrong_thread();
        }
    }

    /// Debug builds stop here. A released program writes down where it was and goes on: most such reads do no harm, and
    /// ending the shell would.
    #[cold]
    #[inline(never)]
    fn wrong_thread() {
        use windows::Win32::System::{Diagnostics::Debug::RtlCaptureStackBackTrace, LibraryLoader::GetModuleHandleW};
        // Each place is told once, so one that comes with every touch doesn't hide the others.
        static TOLD: std::sync::Mutex<Vec<usize>> = std::sync::Mutex::new(Vec::new());
        let mut frames = [std::ptr::null_mut(); 6];
        // SAFETY: the frames go into a buffer of our own; the module is this program and stays loaded.
        let (n, base) = unsafe {
            let n = RtlCaptureStackBackTrace(1, &mut frames, None);
            (n as usize, GetModuleHandleW(None).map_or(0, |m| m.0 as usize))
        };
        let new = {
            let mut told = TOLD.lock().unwrap_or_else(|e| e.into_inner());
            let place = frames[0] as usize;
            let new = told.len() < 40 && !told.contains(&place);
            if new {
                told.push(place);
            }
            new
        };
        if new {
            let at: Vec<String> = frames[..n].iter().map(|f| format!("0x{:X}", (*f as usize).wrapping_sub(base))).collect();
            let thread = std::thread::current();
            crate::log::log(&format!("state of the UI thread used by {}: rva={}", thread.name().unwrap_or("?"), at.join(" ")));
        }
        debug_assert!(false, "SyncCell used outside the UI thread");
    }

    /// Thread-confined wrapper allowing `Cell`/`RefCell` UI state in `static` variables.
    ///
    /// # Safety Contract
    /// All access MUST happen on the owning UI/main thread.
    pub struct SyncCell<T>(T);

    // SAFETY: Caller upholds single-threaded (UI thread) access for all globals wrapped in SyncCell.
    unsafe impl<T> Sync for SyncCell<T> {}

    impl<T> SyncCell<T> {
        pub const fn new(v: T) -> Self {
            Self(v)
        }
    }

    impl<T> Deref for SyncCell<T> {
        type Target = T;
        #[inline]
        fn deref(&self) -> &T {
            // Two threads in the same text or list can break memory; in a number or a switch they only see an old value.
            // Checking those too would cost the shell 20 KB, so only debug builds do.
            if const { cfg!(debug_assertions) || std::mem::needs_drop::<T>() } {
                check_thread();
            }
            &self.0
        }
    }

    /// Cross-thread boolean flag with `.get()`/`.set()` API.
    pub struct AtomicFlag(AtomicBool);

    impl AtomicFlag {
        pub const fn new(value: bool) -> Self {
            Self(AtomicBool::new(value))
        }
        #[inline]
        pub fn get(&self) -> bool {
            self.0.load(Ordering::Acquire)
        }
        #[inline]
        pub fn set(&self, value: bool) {
            self.0.store(value, Ordering::Release);
        }
    }

    /// Cross-thread `i32` cell with `.get()`/`.set()` API.
    pub struct AtomicI32Cell(AtomicI32);

    impl AtomicI32Cell {
        pub const fn new(value: i32) -> Self {
            Self(AtomicI32::new(value))
        }
        #[inline]
        pub fn get(&self) -> i32 {
            self.0.load(Ordering::Acquire)
        }
        #[inline]
        pub fn set(&self, value: i32) {
            self.0.store(value, Ordering::Release);
        }
    }

    #[cfg(all(test, debug_assertions))]
    mod sync_tests {
        use super::*;
        use std::cell::Cell;

        struct ResetUiTid;
        impl Drop for ResetUiTid {
            fn drop(&mut self) {
                UI_THREAD_ID.store(0, Ordering::Release);
            }
        }

        #[test]
        fn sync_cell_panics_on_cross_thread_access_in_debug() {
            static CELL: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(42));
            let _guard = ResetUiTid;
            bind_ui_thread();
            // Same thread access succeeds.
            assert_eq!(CELL.get(), 42);
            // Cross-thread access MUST panic under debug_assertions.
            let handle = std::thread::spawn(|| {
                let _ = CELL.get();
            });
            assert!(handle.join().is_err(), "expected SyncCell cross-thread access to panic in debug mode");
        }
    }

    /// Cross-thread `u32` cell with `.get()`/`.set()` API.
    pub struct AtomicU32Cell(AtomicU32);

    impl AtomicU32Cell {
        pub const fn new(value: u32) -> Self {
            Self(AtomicU32::new(value))
        }
        #[inline]
        pub fn get(&self) -> u32 {
            self.0.load(Ordering::Acquire)
        }
        #[inline]
        pub fn set(&self, value: u32) {
            self.0.store(value, Ordering::Release);
        }
    }

    /// Pointer-backed Win32 handle stored atomically as `isize`.
    pub trait PtrHandle: Copy {
        fn to_isize(self) -> isize;
        fn from_isize(v: isize) -> Self;
    }

    impl PtrHandle for HWND {
        #[inline]
        fn to_isize(self) -> isize {
            self.0 as isize
        }
        #[inline]
        fn from_isize(v: isize) -> Self {
            HWND(v as *mut c_void)
        }
    }

    impl PtrHandle for HINSTANCE {
        #[inline]
        fn to_isize(self) -> isize {
            self.0 as isize
        }
        #[inline]
        fn from_isize(v: isize) -> Self {
            HINSTANCE(v as *mut c_void)
        }
    }

    impl PtrHandle for HHOOK {
        #[inline]
        fn to_isize(self) -> isize {
            self.0 as isize
        }
        #[inline]
        fn from_isize(v: isize) -> Self {
            HHOOK(v as *mut c_void)
        }
    }

    impl PtrHandle for HANDLE {
        #[inline]
        fn to_isize(self) -> isize {
            self.0 as isize
        }
        #[inline]
        fn from_isize(v: isize) -> Self {
            HANDLE(v as *mut c_void)
        }
    }

    /// Cross-thread Win32 handle cell with `.get()`/`.set()` API.
    pub struct AtomicHandle<T: PtrHandle>(AtomicIsize, PhantomData<fn() -> T>);

    impl<T: PtrHandle> AtomicHandle<T> {
        pub const fn null() -> Self {
            Self(AtomicIsize::new(0), PhantomData)
        }
        #[inline]
        pub fn get(&self) -> T {
            T::from_isize(self.0.load(Ordering::Acquire))
        }
        #[inline]
        pub fn set(&self, value: T) {
            self.0.store(value.to_isize(), Ordering::Release);
        }
    }
}

pub mod wide {
    use windows::core::PCWSTR;

    /// UTF-16 without NUL terminator.
    pub fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    /// UTF-16 with trailing NUL terminator (for Win32 `PCWSTR`).
    pub fn to_wide_z(s: &str) -> Vec<u16> {
        let mut v: Vec<u16> = s.encode_utf16().collect();
        v.push(0);
        v
    }

    /// Zeroed wide buffer of length `n`.
    pub fn buf(n: usize) -> Vec<u16> {
        vec![0u16; n]
    }

    /// Truncate at the first NUL and decode to UTF-8 `String`.
    pub fn from_wide(w: &[u16]) -> String {
        let end = w.iter().position(|&c| c == 0).unwrap_or(w.len());
        String::from_utf16_lossy(&w[..end])
    }

    /// Read a NUL-terminated UTF-16 string from a raw pointer.
    ///
    /// # Safety
    /// `p` must be null or point to a valid, readable, NUL-terminated UTF-16 buffer.
    pub unsafe fn from_pcwstr(p: *const u16) -> String {
        if p.is_null() {
            return String::new();
        }
        let mut len = 0usize;
        // SAFETY: caller guarantees readable NUL-terminated UTF-16 memory.
        while unsafe { *p.add(len) } != 0 {
            len += 1;
        }
        // SAFETY: slice covers `len` readable u16 elements.
        let slice = unsafe { std::slice::from_raw_parts(p, len) };
        String::from_utf16_lossy(slice)
    }

    /// Borrow a NUL-terminated UTF-16 buffer as `PCWSTR`.
    pub fn pcw(buf: &[u16]) -> PCWSTR {
        PCWSTR(buf.as_ptr())
    }
}

pub mod crash {
    use std::fs::{create_dir_all, OpenOptions};
    use std::io::Write;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    /// Return `%LOCALAPPDATA%\AetherRS\logs\crash.log` (strictly local, zero telemetry).
    pub fn crash_log_path() -> PathBuf {
        let base = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        base.join("AetherRS").join("logs").join("crash.log")
    }

    /// Install a lightweight panic hook that appends structured crash details to `crash.log`.
    pub fn install_crash_hook(app_name: &'static str) {
        let prev = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let path = crash_log_path();
            if let Some(dir) = path.parent() {
                let _ = create_dir_all(dir);
            }
            let ts = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let thread = std::thread::current();
            let tname = thread.name().unwrap_or("unnamed");
            let loc = info
                .location()
                .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
                .unwrap_or_else(|| "unknown".into());
            let msg = if let Some(s) = info.payload().downcast_ref::<&str>() {
                (*s).to_string()
            } else if let Some(s) = info.payload().downcast_ref::<String>() {
                s.clone()
            } else {
                "non-string panic payload".into()
            };
            if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&path) {
                let _ = writeln!(
                    f,
                    "[{ts}] app={app_name} version={} pid={} thread={tname} loc={loc} msg={msg}",
                    env!("CARGO_PKG_VERSION"),
                    std::process::id()
                );
            }
            prev(info);
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::wide::*;

    #[test]
    fn wide_roundtrip_and_nul_truncation() {
        let z = to_wide_z("AetherRS 0.2");
        assert_eq!(*z.last().unwrap(), 0);
        assert_eq!(from_wide(&z), "AetherRS 0.2");
        let with_extra = [b'O' as u16, b'K' as u16, 0, b'X' as u16];
        assert_eq!(from_wide(&with_extra), "OK");
    }
}

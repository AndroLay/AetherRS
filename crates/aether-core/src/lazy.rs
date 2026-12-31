//! DLLs loaded on first use instead of static imports. `w12_lazy!` and `w12_lazy_void!` take the function type and
//! the wrapper's name from the caller.

use std::cell::Cell;
use std::sync::Mutex;

use windows::core::PCSTR;
use windows::Win32::Foundation::{FARPROC, HMODULE};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};

use crate::wide::{pcw, to_wide_z};

/// Serializes one-time DLL load writes so concurrent callers on multiple threads never data-race.
static LOAD_LOCK: Mutex<()> = Mutex::new(());

/// Load `dll` once and cache its handle in `slot`. Thread-safe via `LOAD_LOCK`.
pub fn w12_lazy_load(slot: &Cell<HMODULE>, dll: &str) -> Option<HMODULE> {
    let _guard = LOAD_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let m = slot.get();
    if !m.0.is_null() {
        return Some(m);
    }
    let w = to_wide_z(dll);
    // SAFETY: the name ends with a zero.
    let m = unsafe { LoadLibraryExW(pcw(&w), None, LOAD_LIBRARY_SEARCH_SYSTEM32) }.ok()?;
    slot.set(m);
    Some(m)
}

/// Resolve ANSI export `name` from `dll` (loading `dll` into `slot` on demand).
pub fn w12_lazy_proc(slot: &Cell<HMODULE>, dll: &str, name: &str) -> FARPROC {
    let m = w12_lazy_load(slot, dll)?;
    let mut n = name.as_bytes().to_vec();
    n.push(0);
    // SAFETY: the name ends with a zero.
    unsafe { GetProcAddress(m, PCSTR(n.as_ptr())) }
}

/// Thread-safe lazy DLL export wrapper backed by `AtomicPtr<c_void>` (zero data race across threads).
#[macro_export]
macro_rules! w12_lazy {
    ($slot:path, $dll:expr, $name:literal, $vis:vis fn $wrap:ident($($a:ident : $t:ty),*) -> $ret:ty, $fail:expr) => {
        $vis unsafe fn $wrap($($a: $t),*) -> $ret {
            use ::std::sync::atomic::{AtomicPtr, Ordering};
            type P = unsafe extern "system" fn($($t),*) -> $ret;
            static PROC: AtomicPtr<::std::ffi::c_void> = AtomicPtr::new(::std::ptr::null_mut());
            let mut ptr = PROC.load(Ordering::Acquire);
            if ptr.is_null() {
                if let Some(f) = $crate::lazy::w12_lazy_proc(&$slot, $dll, $name) {
                    ptr = f as *mut ::std::ffi::c_void;
                    PROC.store(ptr, Ordering::Release);
                }
            }
            if !ptr.is_null() {
                unsafe {
                    let f: P = ::std::mem::transmute(ptr);
                    f($($a),*)
                }
            } else {
                $fail
            }
        }
    };
}

/// Like `w12_lazy!`, for functions without a result. When loading fails nothing happens.
#[macro_export]
macro_rules! w12_lazy_void {
    ($slot:path, $dll:expr, $name:literal, $vis:vis fn $wrap:ident($($a:ident : $t:ty),*)) => {
        $crate::w12_lazy!($slot, $dll, $name, $vis fn $wrap($($a: $t),*) -> (), ());
    };
}

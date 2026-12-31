//! RAII single-instance named mutex guard for AetherRS desktop processes.

use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE};
use windows::Win32::System::Threading::CreateMutexW;

use crate::wide::{pcw, to_wide_z};

/// Holds a named Win32 mutex for the lifetime of the process and closes it cleanly on `Drop`.
pub struct SingleInstance(HANDLE);

impl SingleInstance {
    /// Attempt to acquire the named mutex. Returns `None` if another instance already holds it
    /// (or if `CreateMutexW` fails).
    pub fn acquire(name: &str) -> Option<Self> {
        let w = to_wide_z(name);
        // SAFETY: `w` is a valid NUL-terminated UTF-16 string.
        let h = unsafe { CreateMutexW(None, false, pcw(&w)) }.ok()?;
        // SAFETY: only a number of this thread.
        if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
            // SAFETY: ours, and closed once.
            let _ = unsafe { CloseHandle(h) };
            return None;
        }
        Some(Self(h))
    }
}

impl Drop for SingleInstance {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: handle was created by `CreateMutexW` and is owned exclusively by `Self`.
            let _ = unsafe { CloseHandle(self.0) };
        }
    }
}

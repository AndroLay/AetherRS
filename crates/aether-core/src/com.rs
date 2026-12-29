//! RAII COM initialization guard (`ComGuard`).
//!
//! Calls `CoUninitialize()` on drop **strictly** when `CoInitializeEx(...).is_ok()`,
//! preventing COM reference-count corruption on `RPC_E_CHANGED_MODE` across all 60+ COM call sites.
//! Zero heap allocation (1 byte on stack).

use windows::Win32::System::Com::{
    CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_MULTITHREADED,
};

/// Stack-only RAII guard for Win32 COM initialization.
pub struct ComGuard(bool);

impl ComGuard {
    /// Initialize COM in Single-Threaded Apartment (STA) mode for UI/Shell/Dialog calls.
    #[inline]
    pub fn sta() -> Self {
        // SAFETY: paired with `CoUninitialize` in `Drop` strictly when `is_ok()`.
        Self(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok() })
    }

    /// Initialize COM in Multi-Threaded Apartment (MTA) mode for background worker threads.
    #[inline]
    pub fn mta() -> Self {
        // SAFETY: paired with `CoUninitialize` in `Drop` strictly when `is_ok()`.
        Self(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() })
    }

    /// True if this guard actually incremented the thread's COM init count.
    #[inline]
    pub fn initialized(&self) -> bool {
        self.0
    }
}

impl Drop for ComGuard {
    #[inline]
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: balanced with the successful `CoInitializeEx` in `sta()`/`mta()`.
            unsafe { CoUninitialize() };
        }
    }
}

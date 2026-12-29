//! RAII Win32 `HMENU` popup menu wrapper (`CreatePopupMenu` + `DestroyMenu` on `Drop`).

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, SetForegroundWindow, TrackPopupMenu, HMENU,
    MF_CHECKED, MF_GRAYED, MF_SEPARATOR, MF_STRING, TPM_LEFTALIGN, TPM_NONOTIFY, TPM_RETURNCMD,
    TPM_RIGHTBUTTON, TPM_TOPALIGN,
};

use crate::wide::{pcw, to_wide_z};

/// Owned Win32 popup menu that automatically calls `DestroyMenu` on drop.
pub struct PopupMenu(HMENU);

impl PopupMenu {
    pub fn new() -> Option<Self> {
        // SAFETY: allocates a new empty Win32 popup menu owned by `Self`.
        let h = unsafe { CreatePopupMenu() }.ok()?;
        (!h.is_invalid()).then_some(Self(h))
    }

    pub fn raw(&self) -> HMENU {
        self.0
    }

    pub fn add_item(&self, id: u32, label: &str) {
        let w = to_wide_z(label);
        // SAFETY: `self.0` is a valid menu handle and `w` is NUL-terminated UTF-16.
        let _ = unsafe { AppendMenuW(self.0, MF_STRING, id as usize, pcw(&w)) };
    }

    pub fn add_checked(&self, id: u32, label: &str, checked: bool) {
        let w = to_wide_z(label);
        let flags = if checked { MF_STRING | MF_CHECKED } else { MF_STRING };
        let _ = unsafe { AppendMenuW(self.0, flags, id as usize, pcw(&w)) };
    }

    pub fn add_disabled(&self, id: u32, label: &str) {
        let w = to_wide_z(label);
        let _ = unsafe { AppendMenuW(self.0, MF_STRING | MF_GRAYED, id as usize, pcw(&w)) };
    }

    pub fn add_separator(&self) {
        let _ = unsafe { AppendMenuW(self.0, MF_SEPARATOR, 0, windows::core::PCWSTR::null()) };
    }

    /// Show the popup menu at screen coordinates `(x, y)` and return the selected item ID (`0` if cancelled).
    pub fn track(&self, owner: HWND, x: i32, y: i32) -> u32 {
        // SAFETY: standard Win32 popup menu tracking protocol.
        unsafe {
            let _ = SetForegroundWindow(owner);
            let cmd = TrackPopupMenu(
                self.0,
                TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
                x,
                y,
                Some(0),
                owner,
                None,
            );
            cmd.0 as u32
        }
    }
}

impl Drop for PopupMenu {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: `self.0` was created by `CreatePopupMenu` and owned exclusively by `Self`.
            let _ = unsafe { DestroyMenu(self.0) };
        }
    }
}

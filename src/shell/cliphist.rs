//! Clipboard history (Win+V): watches the clipboard and keeps the last texts in memory. The history lives only while
//! the shell runs and is never written to disk.
use super::prelude::*;
use windows::Win32::Foundation::{HGLOBAL, HWND};
use windows::Win32::System::DataExchange::{
    AddClipboardFormatListener, CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    RegisterClipboardFormatW, RemoveClipboardFormatListener,
};
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::CF_UNICODETEXT;

/// The same as WM_CLIPBOARDUPDATE in windows::Win32::UI::WindowsAndMessaging.
pub const WM_CLIPBOARDUPDATE: u32 = 0x031D;
/// Most entries in the history.
pub const CH_MAX: usize = 25;
/// Longest entry (UTF-16 characters), to keep memory small.
const CH_MAX_CHARS: usize = 4096;

static CH_HIST: SyncCell<RefCell<Vec<String>>> = SyncCell::new(RefCell::new(Vec::new()));
/// Pinned entries (kept in RAM only, pinned at top and never evicted by `CH_MAX`).
static CH_PINNED: SyncCell<RefCell<Vec<String>>> = SyncCell::new(RefCell::new(Vec::new()));

/// Starts watching the clipboard with the shell's message window.
pub fn ch_start(hwnd: HWND) {
    // SAFETY: hwnd is the shell's message window; ch_stop removes the listener.
    let _ = unsafe { AddClipboardFormatListener(hwnd) };
}

/// Stops watching and empties the history.
pub fn ch_stop(hwnd: HWND) {
    // SAFETY: pairs with AddClipboardFormatListener in ch_start.
    let _ = unsafe { RemoveClipboardFormatListener(hwnd) };
    CH_HIST.borrow_mut().clear();
    CH_PINNED.borrow_mut().clear();
}

/// Toggle pin state for a clipboard entry (pinned entries stay at top of history).
pub fn ch_toggle_pin(text: &str) -> bool {
    let mut pins = CH_PINNED.borrow_mut();
    if let Some(pos) = pins.iter().position(|s| s == text) {
        pins.remove(pos);
        false
    } else {
        if pins.len() >= 10 {
            pins.pop();
        }
        pins.insert(0, text.to_string());
        true
    }
}

/// Whether `text` is currently pinned in clipboard history.
pub fn ch_is_pinned(text: &str) -> bool {
    CH_PINNED.borrow().iter().any(|s| s == text)
}

/// A copy of the history (pinned first, then newest unpinned) for display.
pub fn ch_items() -> Vec<String> {
    let pins = CH_PINNED.borrow();
    let hist = CH_HIST.borrow();
    let mut out = Vec::with_capacity(pins.len() + hist.len());
    for p in pins.iter() {
        out.push(p.clone());
    }
    for h in hist.iter() {
        if !pins.iter().any(|p| p == h) {
            out.push(h.clone());
        }
    }
    out
}

/// On WM_CLIPBOARDUPDATE: puts the new text at the front of the history.
pub fn ch_on_update() {
    let Some(text) = ch_read_text() else {
        return;
    };
    if text.trim().is_empty() {
        return;
    }
    let mut h = CH_HIST.borrow_mut();
    h.retain(|s| *s != text);
    h.insert(0, text);
    h.truncate(CH_MAX);
}

/// Deletes one entry by its text (not its index, because the history can move while the panel is open).
pub fn ch_remove(text: &str) {
    CH_PINNED.borrow_mut().retain(|s| s != text);
    CH_HIST.borrow_mut().retain(|s| s != text);
}

/// Deletes the whole clipboard history from memory (keeps pinned entries unless `all` is cleared).
pub fn ch_clear() {
    CH_HIST.borrow_mut().clear();
    CH_PINNED.borrow_mut().clear();
}

/// `Win+Shift+V` (C2): strip rich formatting (HTML/RTF) from the current clipboard by re-writing
/// pure `CF_UNICODETEXT`, then paste via Ctrl+V. Never records password-manager excluded text.
pub fn ch_paste_plain_text_now() {
    let Some(text) = ch_read_text() else {
        return;
    };
    if super::cliphist_ui::clp_set_plain_clipboard(&text) {
        super::cliphist_ui::clp_send_ctrl_v();
    }
}

/// Check Windows standard clipboard privacy formats set by password managers (Bitwarden, 1Password, KeePass, etc.).
/// Returns `true` when the current clipboard content must NOT be stored in history.
unsafe fn is_clipboard_excluded() -> bool {
    use std::sync::OnceLock;
    static FMT_EXCLUDE: OnceLock<u32> = OnceLock::new();
    static FMT_CAN_INCLUDE: OnceLock<u32> = OnceLock::new();

    let fmt_ex = *FMT_EXCLUDE.get_or_init(|| {
        RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing"))
    });
    if fmt_ex != 0 && IsClipboardFormatAvailable(fmt_ex).is_ok() {
        return true;
    }
    let fmt_inc = *FMT_CAN_INCLUDE.get_or_init(|| {
        RegisterClipboardFormatW(w!("CanIncludeInClipboardHistory"))
    });
    if fmt_inc != 0 && IsClipboardFormatAvailable(fmt_inc).is_ok() {
        if let Ok(hd) = GetClipboardData(fmt_inc) {
            let g = HGLOBAL(hd.0);
            let p = GlobalLock(g) as *const u32;
            if !p.is_null() {
                let allowed = if GlobalSize(g) >= 4 { *p != 0 } else { true };
                let _ = GlobalUnlock(g);
                if !allowed {
                    return true;
                }
            }
        }
    }
    false
}

/// Reads CF_UNICODETEXT. None without text, when it is marked as sensitive or a password, or while another process
/// uses the clipboard.
fn ch_read_text() -> Option<String> {
    // SAFETY: the clipboard is opened without an owner and always closed; the memory is locked and unlocked before
    // CloseClipboard, and the length is limited by GlobalSize.
    unsafe {
        if IsClipboardFormatAvailable(CF_UNICODETEXT.0 as u32).is_err() {
            return None;
        }
        if OpenClipboard(None).is_err() {
            return None;
        }
        let mut out = None;
        if !is_clipboard_excluded() {
            if let Ok(hd) = GetClipboardData(CF_UNICODETEXT.0 as u32) {
                let g = HGLOBAL(hd.0);
                let p = GlobalLock(g) as *const u16;
                if !p.is_null() {
                    let cap = (GlobalSize(g) / 2).min(CH_MAX_CHARS);
                    let len = (0..cap).take_while(|&i| *p.add(i) != 0).count();
                    out = Some(String::from_utf16_lossy(std::slice::from_raw_parts(p, len)));
                    let _ = GlobalUnlock(g);
                }
            }
        }
        let _ = CloseClipboard();
        out
    }
}

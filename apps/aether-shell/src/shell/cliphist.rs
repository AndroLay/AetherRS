//! Clipboard history (Win+V): watches the clipboard and keeps recent text, links, code snippets, and bounded
//! image clips in RAM only (never written to disk, honors password-manager exclusion flags).
use super::prelude::*;
use std::sync::atomic::{AtomicU64, Ordering};
use windows::Win32::Foundation::{HGLOBAL, HWND};
use windows::Win32::System::DataExchange::{
    AddClipboardFormatListener, CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    RegisterClipboardFormatW, RemoveClipboardFormatListener,
};
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::{CF_DIB, CF_UNICODETEXT};

/// The same as WM_CLIPBOARDUPDATE in windows::Win32::UI::WindowsAndMessaging.
pub const WM_CLIPBOARDUPDATE: u32 = 0x031D;
/// Maximum unpinned entries kept in memory.
pub const CH_MAX: usize = 30;
/// Maximum pinned entries kept in memory.
const CH_MAX_PIN: usize = 12;
/// Longest text entry (UTF-16 characters), to keep memory bounded.
const CH_MAX_CHARS: usize = 4096;
/// Maximum raw CF_DIB bytes kept for a single clipboard image (2 MB).
const CH_MAX_IMG_BYTES: usize = 2 * 1024 * 1024;
/// Maximum number of image clips kept in RAM simultaneously.
const CH_MAX_IMGS: usize = 5;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ClipKind {
    Text,
    Link,
    Code,
    Image,
}

#[derive(Clone)]
pub struct ClipEntry {
    pub id: u64,
    pub text: String,
    pub kind: ClipKind,
    pub img_dib: Option<Vec<u8>>,
    pub img_w: i32,
    pub img_h: i32,
    pub added_ms: u64,
    pub pinned: bool,
}

impl ClipEntry {
    pub fn kind_label(&self) -> &'static str {
        match self.kind {
            ClipKind::Text => "Text",
            ClipKind::Link => "Link",
            ClipKind::Code => "Code",
            ClipKind::Image => "Image",
        }
    }
}

static NEXT_ID: AtomicU64 = AtomicU64::new(1);
static CH_ENTRIES: SyncCell<RefCell<Vec<ClipEntry>>> = SyncCell::new(RefCell::new(Vec::new()));

fn now_ms() -> u64 {
    unsafe { windows::Win32::System::SystemInformation::GetTickCount64() }
}

fn classify_text(s: &str) -> ClipKind {
    let t = s.trim();
    if !t.contains('\n') && (t.starts_with("http://") || t.starts_with("https://") || t.starts_with("www.")) {
        return ClipKind::Link;
    }
    if t.contains('\n')
        && (t.contains('{') || t.contains("fn ") || t.contains("def ") || t.contains("const ") || t.contains("import ") || t.contains("SELECT "))
    {
        return ClipKind::Code;
    }
    ClipKind::Text
}

/// Starts watching the clipboard with the shell's message window.
pub fn ch_start(hwnd: HWND) {
    // SAFETY: hwnd is the shell's message window; ch_stop removes the listener.
    let _ = unsafe { AddClipboardFormatListener(hwnd) };
}

/// Stops watching and empties the history.
pub fn ch_stop(hwnd: HWND) {
    // SAFETY: pairs with AddClipboardFormatListener in ch_start.
    let _ = unsafe { RemoveClipboardFormatListener(hwnd) };
    CH_ENTRIES.borrow_mut().clear();
}

/// Toggle pin state by entry id (pinned entries stay at top and survive Clear Unpinned).
pub fn ch_toggle_pin_id(id: u64) -> bool {
    let mut list = CH_ENTRIES.borrow_mut();
    let pinned_count = list.iter().filter(|e| e.pinned).count();
    if let Some(e) = list.iter_mut().find(|e| e.id == id) {
        if e.pinned {
            e.pinned = false;
            return false;
        } else if pinned_count < CH_MAX_PIN {
            e.pinned = true;
            return true;
        }
    }
    false
}

/// Backward-compatible text-based pin toggle.
pub fn ch_toggle_pin(text: &str) -> bool {
    let id = CH_ENTRIES.borrow().iter().find(|e| e.text == text).map(|e| e.id);
    id.is_some_and(ch_toggle_pin_id)
}

pub fn ch_is_pinned(text: &str) -> bool {
    CH_ENTRIES.borrow().iter().any(|e| e.pinned && e.text == text)
}

/// Full structured entries (pinned first, then newest unpinned).
pub fn ch_entries() -> Vec<ClipEntry> {
    let list = CH_ENTRIES.borrow();
    let mut out = Vec::with_capacity(list.len());
    for e in list.iter().filter(|e| e.pinned) {
        out.push(e.clone());
    }
    for e in list.iter().filter(|e| !e.pinned) {
        out.push(e.clone());
    }
    out
}

/// Backward-compatible plain text list.
pub fn ch_items() -> Vec<String> {
    ch_entries().into_iter().filter(|e| e.kind != ClipKind::Image).map(|e| e.text).collect()
}

/// On WM_CLIPBOARDUPDATE: puts the new text or bounded image at the front of the history.
pub fn ch_on_update() {
    if let Some(text) = ch_read_text() {
        if !text.trim().is_empty() {
            let mut list = CH_ENTRIES.borrow_mut();
            let was_pinned = list.iter().any(|e| e.pinned && e.text == text);
            list.retain(|e| e.text != text);
            list.insert(
                0,
                ClipEntry {
                    id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
                    kind: classify_text(&text),
                    text,
                    img_dib: None,
                    img_w: 0,
                    img_h: 0,
                    added_ms: now_ms(),
                    pinned: was_pinned,
                },
            );
            enforce_limits(&mut list);
            return;
        }
    }
    if let Some((dib, w, h)) = ch_read_dib() {
        let mut list = CH_ENTRIES.borrow_mut();
        // Avoid duplicating the exact same bitmap twice in a row.
        if list.first().is_some_and(|e| e.img_dib.as_deref() == Some(dib.as_slice())) {
            return;
        }
        list.insert(
            0,
            ClipEntry {
                id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
                text: format!("Image ({w} × {h})"),
                kind: ClipKind::Image,
                img_dib: Some(dib),
                img_w: w,
                img_h: h,
                added_ms: now_ms(),
                pinned: false,
            },
        );
        enforce_limits(&mut list);
    }
}

fn enforce_limits(list: &mut Vec<ClipEntry>) {
    let mut unpinned_seen = 0usize;
    let mut imgs_seen = 0usize;
    list.retain(|e| {
        if e.kind == ClipKind::Image {
            imgs_seen += 1;
            if imgs_seen > CH_MAX_IMGS {
                return false;
            }
        }
        if !e.pinned {
            unpinned_seen += 1;
            if unpinned_seen > CH_MAX {
                return false;
            }
        }
        true
    });
}

pub fn ch_remove_id(id: u64) {
    CH_ENTRIES.borrow_mut().retain(|e| e.id != id);
}

pub fn ch_remove(text: &str) {
    CH_ENTRIES.borrow_mut().retain(|e| e.text != text);
}

/// Clear all unpinned items while preserving pinned clips (Windows 11 behavior).
pub fn ch_clear_unpinned() {
    CH_ENTRIES.borrow_mut().retain(|e| e.pinned);
}

/// Clear everything including pinned clips.
pub fn ch_clear() {
    CH_ENTRIES.borrow_mut().clear();
}

/// `Win+Shift+V` (C2): strip rich formatting (HTML/RTF) from the current clipboard by re-writing
/// pure `CF_UNICODETEXT`, then paste via Ctrl+V.
pub fn ch_paste_plain_text_now() {
    let Some(text) = ch_read_text() else {
        return;
    };
    if super::cliphist_ui::clp_set_plain_clipboard(&text) {
        super::cliphist_ui::clp_send_ctrl_v();
    }
}

/// Check Windows standard clipboard privacy formats set by password managers.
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

fn ch_read_text() -> Option<String> {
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

fn ch_read_dib() -> Option<(Vec<u8>, i32, i32)> {
    unsafe {
        if IsClipboardFormatAvailable(CF_DIB.0 as u32).is_err() {
            return None;
        }
        if OpenClipboard(None).is_err() {
            return None;
        }
        let mut out = None;
        if !is_clipboard_excluded() {
            if let Ok(hd) = GetClipboardData(CF_DIB.0 as u32) {
                let g = HGLOBAL(hd.0);
                let sz = GlobalSize(g);
                if sz >= 40 && sz <= CH_MAX_IMG_BYTES {
                    let p = GlobalLock(g) as *const u8;
                    if !p.is_null() {
                        let bytes = std::slice::from_raw_parts(p, sz).to_vec();
                        let _ = GlobalUnlock(g);
                        let w = i32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]).abs();
                        let h = i32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]).abs();
                        if w > 0 && h > 0 {
                            out = Some((bytes, w, h));
                        }
                    }
                }
            }
        }
        let _ = CloseClipboard();
        out
    }
}

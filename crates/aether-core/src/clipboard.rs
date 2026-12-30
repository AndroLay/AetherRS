//! Puts text or a picture on the clipboard: the one place that does it.

use std::marker::PhantomData;
use std::time::Duration;

use windows::Win32::Foundation::{GlobalFree, HANDLE, HWND};
use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};

pub const CF_DIB: u32 = 8;
pub const CF_UNICODETEXT: u32 = 13;

/// The clipboard, closed again when this goes. Only one program can have it open.
pub struct Open(PhantomData<*const ()>);

impl Open {
    /// Tries again for a moment, because another program often has it open just after something was copied.
    pub fn new(owner: Option<HWND>, tries: u32) -> Option<Open> {
        for k in 0..tries {
            if k > 0 {
                std::thread::sleep(Duration::from_millis(10));
            }
            // SAFETY: closed by `drop`, on the same thread: a raw pointer can't go to another one.
            if unsafe { OpenClipboard(owner) }.is_ok() {
                return Some(Open(PhantomData));
            }
        }
        None
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: opened by `new`.
        let _ = unsafe { CloseClipboard() };
    }
}

/// Copies text. False when the clipboard could not be used; then it still holds what it held.
pub fn set_text(owner: HWND, text: &str) -> bool {
    let units: Vec<u16> = text.encode_utf16().chain([0]).collect();
    // SAFETY: the same memory, seen as bytes.
    let bytes = unsafe { std::slice::from_raw_parts(units.as_ptr().cast::<u8>(), units.len() * 2) };
    set(owner, CF_UNICODETEXT, bytes)
}

/// Copies data of one format. The memory is ready before the clipboard is emptied.
pub fn set(owner: HWND, format: u32, bytes: &[u8]) -> bool {
    // SAFETY: the block is as long as `bytes` and locked while it is filled.
    let (block, filled) = unsafe {
        let Ok(block) = GlobalAlloc(GMEM_MOVEABLE, bytes.len()) else { return false };
        let to = GlobalLock(block).cast::<u8>();
        if !to.is_null() {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), to, bytes.len());
            let _ = GlobalUnlock(block);
        }
        (block, !to.is_null())
    };
    let open = if filled { Open::new((!owner.0.is_null()).then_some(owner), 3) } else { None };
    // SAFETY: the clipboard is open. Windows owns the block once SetClipboardData has worked, until then we free it.
    unsafe {
        let ok = open.is_some() && {
            let _ = EmptyClipboard();
            SetClipboardData(format, Some(HANDLE(block.0))).is_ok()
        };
        if !ok {
            let _ = GlobalFree(Some(block));
        }
        ok
    }
}

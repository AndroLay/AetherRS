//! Reads the clipboard on a thread of its own. The program that copied may make the data only now, when it is asked for,
//! and take its time or not answer at all. The taskbar must not wait for that.

use windows::Win32::Foundation::HGLOBAL;
use windows::Win32::System::DataExchange::{GetClipboardData, IsClipboardFormatAvailable, RegisterClipboardFormatW};
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use aether_core::clipboard::{CF_DIB, CF_UNICODETEXT, Open};
use aether_core::sync::MsgQueue;
use aether_shell_rt::ids::WM_W12_CLIP;
use aether_shell_rt::prelude::*;
use aether_shell_rt::win::MSG;
use super::state::{Found, MOST_PICTURE_BYTES, MOST_UNITS, Picture};

/// What a thread found, with the number it was asked with.
type Answer = (u32, Option<Found>);

static FOUND: MsgQueue<Answer> = MsgQueue::new();

pub(super) fn answers() -> Vec<Answer> {
    FOUND.drain()
}

/// Starts reading. `answers` has the answer when `WM_W12_CLIP` comes. False when there is no thread for it.
pub(super) fn start(round: u32) -> bool {
    let to = MSG.get().0 as isize;
    let work = move || {
        let mut found = (round, read());
        // Windows refuses a message only while the queue of the shell is full.
        for _ in 0..20 {
            match FOUND.post_raw(to, WM_W12_CLIP, 0, found) {
                Ok(()) => return,
                Err(back) => found = back,
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    };
    std::thread::Builder::new().name("clipboard".into()).stack_size(256 * 1024).spawn(work).is_ok()
}

fn read() -> Option<Found> {
    // Asked before opening, so that copied files and the like don't keep the clipboard from others.
    if !has(CF_UNICODETEXT) && !has(CF_DIB) {
        return None;
    }
    let _open = Open::new(None, 10)?;
    if private() {
        return None;
    }
    if let Some(t) = text(MOST_UNITS).filter(|t| !t.trim().is_empty()) {
        return Some(Found::Text(t));
    }
    let dib = data(CF_DIB, |b| (b.len() <= MOST_PICTURE_BYTES).then(|| b.to_vec()))??;
    Picture::check(dib).map(Found::Picture)
}

/// All of the text on the clipboard, also when it is too long for the history. None when its program wants it private:
/// copied again without that wish, it would end up in the history.
pub(super) fn whole_text() -> Option<String> {
    let _open = Open::new(None, 10)?;
    if private() { None } else { text(usize::MAX) }
}

fn has(format: u32) -> bool {
    // SAFETY: a plain question.
    unsafe { IsClipboardFormatAvailable(format) }.is_ok()
}

/// The bytes of a format, while the clipboard is open.
fn data<R>(format: u32, f: impl FnOnce(&[u8]) -> R) -> Option<R> {
    if !has(format) {
        return None;
    }
    // SAFETY: the block belongs to the clipboard, which stays open; it is locked while it is read.
    unsafe {
        let block = HGLOBAL(GetClipboardData(format).ok()?.0);
        let at = GlobalLock(block).cast::<u8>();
        if at.is_null() {
            return None;
        }
        let r = f(std::slice::from_raw_parts(at, GlobalSize(block)));
        let _ = GlobalUnlock(block);
        Some(r)
    }
}

fn text(most: usize) -> Option<String> {
    data(CF_UNICODETEXT, |b| {
        let units: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&u| u != 0).collect();
        (units.len() <= most).then(|| String::from_utf16_lossy(&units))
    })?
}

/// Password managers mark what must not be kept.
fn private() -> bool {
    // SAFETY: registers a name, or finds it.
    let named = |name| unsafe { RegisterClipboardFormatW(name) };
    has(named(w!("ExcludeClipboardContentFromMonitorProcessing")))
        || data(named(w!("CanIncludeInClipboardHistory")), |b| b.starts_with(&[0; 4])) == Some(true)
}

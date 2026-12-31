//! Reads the clipboard on a thread of its own. The program that copied may make the data only now, when it is asked for,
//! and take its time or not answer at all. The taskbar must not wait for that.

use windows::Win32::System::DataExchange::{IsClipboardFormatAvailable, RegisterClipboardFormatW};
use aether_core::clipboard::{CF_DIB, CF_UNICODETEXT, Open};
use aether_core::sync::MsgQueue;
use aether_shell_rt::ids::WM_W12_CLIP;
use aether_shell_rt::prelude::*;
use aether_shell_rt::win::MSG;
use super::pack::pack;
use super::state::{Found, MOST_PACKED, MOST_PICTURE_BYTES, MOST_RAW_BYTES, MOST_UNITS, Picture};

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
    aether_core::background::aside("clipboard", work)
}

fn read() -> Option<Found> {
    // Asked before opening, so that copied files and the like don't keep the clipboard from others.
    if !has(CF_UNICODETEXT) && !has(CF_DIB) {
        return None;
    }
    let open = Open::new(None, 10)?;
    if private(&open) {
        return None;
    }
    if let Some(t) = text(&open, MOST_UNITS).filter(|t| !t.trim().is_empty()) {
        return Some(Found::Text(t));
    }
    if !has(CF_DIB) {
        return None;
    }
    let dib = open.read(CF_DIB, |b| (b.len() <= MOST_RAW_BYTES).then(|| b.to_vec()))??;
    // Packing takes a moment, and other programs want the clipboard.
    drop(open);
    let large = dib.len() > MOST_PICTURE_BYTES;
    let pic = Picture::check(dib)?;
    Some(Found::Picture(if large { pack(pic, MOST_PACKED)? } else { pic }))
}

/// All of the text on the clipboard, also when it is too long for the history. None when its program wants it private:
/// copied again without that wish, it would end up in the history.
pub(super) fn whole_text() -> Option<String> {
    let open = Open::new(None, 10)?;
    if private(&open) { None } else { text(&open, usize::MAX) }
}

fn has(format: u32) -> bool {
    // SAFETY: a plain question.
    unsafe { IsClipboardFormatAvailable(format) }.is_ok()
}

/// None when it is longer than that.
fn text(open: &Open, most: usize) -> Option<String> {
    if !has(CF_UNICODETEXT) {
        return None;
    }
    open.text(most.saturating_add(1)).filter(|t| t.len() <= most || t.encode_utf16().count() <= most)
}

/// Password managers mark what must not be kept.
fn private(open: &Open) -> bool {
    // SAFETY: registers a name, or finds it.
    let named = |name| unsafe { RegisterClipboardFormatW(name) };
    has(named(w!("ExcludeClipboardContentFromMonitorProcessing")))
        || open.read(named(w!("CanIncludeInClipboardHistory")), |b| b.starts_with(&[0; 4])) == Some(true)
}

//! Carries out what `update.rs` asked for. The state is never in use while Windows is called.

use std::time::Duration;
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LWIN, VK_MENU, VK_RWIN};
use aether_core::clipboard;
use aether_shell_core::media::img;
use aether_shell_rt::ids::W12_KBSIG;
use aether_shell_rt::prelude::*;
use aether_shell_rt::win::MSG;
use super::{panel, reader, with};
use super::state::{Clip, Found};
use super::update::Effect;

/// What a window needs to take the focus.
const FOCUS_TIME: Duration = Duration::from_millis(120);

pub(super) fn now() -> u64 {
    // SAFETY: a plain question.
    unsafe { GetTickCount64() }
}

pub(super) fn run(todo: Vec<Effect>) {
    for e in todo {
        match e {
            Effect::Read(round) => {
                if !reader::start(round) {
                    log("clipboard history: no thread to read with");
                    arrived(round, None);
                }
            }
            Effect::Draw => panel::draw_again(),
            Effect::ShowPanel => panel::show(),
            Effect::Paste { clip, into } => paste(&clip, into),
            Effect::ClosePanel(window) => panel::destroy(window),
        }
    }
}

pub(super) fn arrived(round: u32, found: Option<Found>) {
    let todo = with(|c| c.arrived(round, found, now()));
    run(todo);
}

fn paste(clip: &Clip, into: isize) {
    if let Some(png) = clip.picture.as_ref().and_then(|p| p.packed.clone()) {
        return paste_packed(png, into);
    }
    let ok = match &clip.picture {
        Some(p) => clipboard::set(MSG.get(), clipboard::CF_DIB, &p.dib),
        None => clipboard::set_text(MSG.get(), &clip.text),
    };
    if ok {
        paste_soon(HWND(into as *mut _));
    } else {
        log("clipboard history: another program has the clipboard open, so nothing was pasted");
    }
}

/// Unpacks a large picture and pastes it. The window gets the focus at once, while the shell may still give it.
fn paste_packed(png: std::sync::Arc<[u8]>, into: isize) {
    let owner = MSG.get().0 as isize;
    focus(HWND(into as *mut _));
    on_thread(move || {
        let begun = std::time::Instant::now();
        let ok = match img::decode_bytes_bgra(&png) {
            Ok(picture) => img::copy_bgra_to_clipboard(HWND(owner as *mut _), &picture),
            Err(_) => false,
        };
        if ok {
            std::thread::sleep(FOCUS_TIME.saturating_sub(begun.elapsed()));
            ctrl_v();
        } else {
            log("clipboard history: the picture could not be put on the clipboard");
        }
    });
}

/// Copies text and pastes it into the window `into`. Call it while the shell has the focus, otherwise Windows doesn't
/// let it give the focus away.
pub fn paste_text(text: &str, into: HWND) -> bool {
    let ok = clipboard::set_text(MSG.get(), text);
    if ok {
        paste_soon(into);
    }
    ok
}

/// Gives the focus to `into`, and Ctrl+V once it had time to take it.
fn paste_soon(into: HWND) {
    focus(into);
    on_thread(|| {
        std::thread::sleep(FOCUS_TIME);
        ctrl_v();
    });
}

fn focus(into: HWND) {
    if !into.0.is_null() {
        // SAFETY: only a handle; Windows refuses one that is gone.
        let _ = unsafe { SetForegroundWindow(into) };
    }
}

/// Win+Shift+V: takes the formatting off what was copied, and pastes it.
pub fn paste_plain() {
    let owner = MSG.get().0 as isize;
    on_thread(move || {
        if let Some(text) = reader::whole_text() {
            if clipboard::set_text(HWND(owner as *mut _), &text) {
                ctrl_v();
            }
        }
    });
}

fn on_thread(work: impl FnOnce() + Send + 'static) {
    if !aether_core::background::aside("paste", work) {
        log("clipboard: no thread to paste with");
    }
}

/// Sends Ctrl+V when the keys of the shortcut are up; together with Shift or Win it would mean something else.
fn ctrl_v() {
    let held = || {
        // SAFETY: a plain question.
        [VK_SHIFT, VK_LWIN, VK_RWIN, VK_MENU].iter().any(|k| unsafe { GetAsyncKeyState(k.0 as i32) } < 0)
    };
    for _ in 0..150 {
        if !held() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    if held() {
        return;
    }
    let key = |vk, flags| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, dwFlags: flags, dwExtraInfo: W12_KBSIG, ..Default::default() } },
    };
    let (v, down) = (VIRTUAL_KEY(b'V' as u16), KEYBD_EVENT_FLAGS(0));
    let keys = [key(VK_CONTROL, down), key(v, down), key(v, KEYEVENTF_KEYUP), key(VK_CONTROL, KEYEVENTF_KEYUP)];
    // SAFETY: four complete inputs.
    unsafe { SendInput(&keys, std::mem::size_of::<INPUT>() as i32) };
}

//! Text fields. They are Windows' own edit boxes on top of the picture, so writing Chinese or Japanese, screen readers,
//! the clipboard, and undo work as everywhere. The frame around a field is drawn by the app.
//!
//! An app says in `AetherApp::fields` which fields there are now. The window makes, moves and removes the boxes.

use std::cell::{Cell, RefCell};

use aether_core::wide::{pcw, to_wide_z};
use windows::core::w;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateFontW, CreateSolidBrush, DeleteObject, SetBkColor, SetTextColor, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS,
    DEFAULT_CHARSET, HBRUSH, HDC, HFONT, OUT_TT_PRECIS,
};
use windows::Win32::UI::Controls::{SetWindowTheme, EM_SETCUEBANNER, EM_SETLIMITTEXT, EM_SETSEL};
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::layout::Rect;
use crate::render::Color;

const VK_TAB: usize = 0x09;
const VK_RETURN: usize = 0x0D;
const VK_ESCAPE: usize = 0x1B;

/// A field as the app wants it now.
#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    /// Not 0, and the same as long as it is the same field.
    pub id: u16,
    /// Where the text stands. A field of one line is put in the middle of it.
    pub at: Rect,
    /// What is in it when it is made, and after `Effect::FillField`.
    pub text: String,
    /// Shown while it is empty, and its name for screen readers.
    pub hint: String,
    pub lines: bool,
    /// Size of the letters in DIP.
    pub size: f32,
    pub ink: Color,
    /// The color behind the text. It covers what is drawn there.
    pub ground: Color,
}

struct Box_ {
    h: HWND,
    of: Field,
    scale: f32,
    font: HFONT,
    brush: HBRUSH,
}

thread_local! {
    static BOXES: RefCell<Vec<Box_>> = const { RefCell::new(Vec::new()) };
    /// The window itself works on its fields. What they say meanwhile is not news.
    static WORKING: Cell<bool> = const { Cell::new(false) };
}

fn colorref(c: Color) -> COLORREF {
    let part = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
    COLORREF(part(c.r) | part(c.g) << 8 | part(c.b) << 16)
}

fn handle(id: u16) -> Option<HWND> {
    BOXES.with(|b| b.borrow().iter().find(|b| b.of.id == id).map(|b| b.h))
}

/// What is written in a field now.
pub fn text(id: u16) -> String {
    let Some(h) = handle(id) else { return String::new() };
    // SAFETY: the buffer has room for the text and its zero.
    unsafe {
        let mut b = vec![0u16; GetWindowTextLengthW(h).max(0) as usize + 1];
        let n = GetWindowTextW(h, &mut b).max(0) as usize;
        String::from_utf16_lossy(&b[..n]).replace("\r\n", "\n")
    }
}

fn working<R>(f: impl FnOnce() -> R) -> R {
    let was = WORKING.replace(true);
    let r = f();
    WORKING.set(was);
    r
}

fn put_text(h: HWND, text: &str) {
    let t = to_wide_z(&text.replace("\r\n", "\n").replace('\n', "\r\n"));
    // SAFETY: our own box; the text ends with a zero.
    unsafe {
        let _ = SetWindowTextW(h, pcw(&t));
        SendMessageW(h, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
    }
}

/// The text that the app has for this field, all of it chosen.
pub(crate) fn fill(id: u16, all: &[Field]) {
    if let (Some(h), Some(f)) = (handle(id), all.iter().find(|f| f.id == id)) {
        working(|| put_text(h, &f.text));
    }
}

/// The keyboard goes to this field, or to the window itself.
pub(crate) fn focus(window: HWND, id: Option<u16>) {
    let to = id.and_then(handle).unwrap_or(window);
    if to != window {
        // Somebody writes now, so the frame of the Tab key goes.
        aether_core::walk::leave(window);
    }
    // SAFETY: our own window or box.
    working(|| unsafe {
        let _ = SetFocus(Some(to));
        if to != window {
            SendMessageW(to, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
        }
    });
}

/// Makes, moves and removes the boxes until they are as the app wants them.
pub(crate) fn arrange(window: HWND, scale: f32, dark: bool, want: &[Field]) {
    working(|| {
        // Taken out first: a box that goes sends messages.
        let (keep, gone): (Vec<_>, Vec<_>) = BOXES.take().into_iter().partition(|b| want.iter().any(|f| f.id == b.of.id && f.lines == b.of.lines));
        BOXES.set(keep);
        gone.into_iter().for_each(end);
        for f in want {
            let old = BOXES.with(|b| b.borrow().iter().find(|b| b.of.id == f.id).map(|b| (b.h, b.scale, b.of.clone())));
            match old {
                None => {
                    if let Some(new) = make(window, scale, dark, f) {
                        let h = new.h;
                        BOXES.with(|b| b.borrow_mut().push(new));
                        place(h, scale, f);
                    }
                }
                Some((h, was, of)) => {
                    let look = was != scale || (of.size, of.ink, of.ground) != (f.size, f.ink, f.ground);
                    if look {
                        dress(h, scale, dark, f);
                    }
                    if look || of.at != f.at {
                        place(h, scale, f);
                    }
                    BOXES.with(|b| b.borrow_mut().iter_mut().filter(|b| b.h == h).for_each(|b| b.of = f.clone()));
                }
            }
        }
    });
}

fn make(window: HWND, scale: f32, dark: bool, f: &Field) -> Option<Box_> {
    let more = if f.lines { (ES_MULTILINE | ES_WANTRETURN | ES_AUTOVSCROLL) as u32 | WS_VSCROLL.0 } else { ES_AUTOHSCROLL as u32 };
    let hint = to_wide_z(&f.hint);
    // Its real size from the start: in a narrower box Windows scrolls the text to its end, and leaves it there.
    let (wide, high) = ((f.at.w * scale).round() as i32, (f.at.h * scale).round() as i32);
    // SAFETY: a box of Windows in our own window; `keys` is taken off when it goes.
    let h = unsafe {
        let h = CreateWindowExW(WINDOW_EX_STYLE(0), w!("EDIT"), w!(""), WS_CHILD | WS_TABSTOP | WINDOW_STYLE(more), 0, 0, wide, high, Some(window), Some(HMENU(f.id as usize as *mut _)), None, None).ok()?;
        SendMessageW(h, EM_SETLIMITTEXT, Some(WPARAM(if f.lines { 20_000 } else { 500 })), None);
        SendMessageW(h, EM_SETCUEBANNER, Some(WPARAM(1)), Some(LPARAM(hint.as_ptr() as isize)));
        let _ = SetWindowSubclass(h, Some(keys), 1, usize::from(f.lines));
        h
    };
    aether_core::uia::name_box(h, &f.hint);
    put_text(h, &f.text);
    let (font, brush) = tools(scale, f);
    let made = Box_ { h, of: f.clone(), scale, font, brush };
    wear(h, dark, font);
    // SAFETY: our own box.
    let _ = unsafe { ShowWindow(h, SW_SHOWNA) };
    Some(made)
}

fn tools(scale: f32, f: &Field) -> (HFONT, HBRUSH) {
    // SAFETY: a constant name; both are given back in `end` or `dress`.
    unsafe {
        let high = -((f.size * scale).round() as i32);
        let font = CreateFontW(high, 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET, OUT_TT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, 0, w!("Segoe UI Variable Text"));
        (font, CreateSolidBrush(colorref(f.ground)))
    }
}

fn wear(h: HWND, dark: bool, font: HFONT) {
    let theme = if dark { w!("DarkMode_Explorer") } else { w!("Explorer") };
    // SAFETY: our own box and font.
    unsafe {
        SendMessageW(h, WM_SETFONT, Some(WPARAM(font.0 as usize)), Some(LPARAM(1)));
        let _ = SetWindowTheme(h, theme, None);
    }
}

/// Another size or other colors.
fn dress(h: HWND, scale: f32, dark: bool, f: &Field) {
    let (font, brush) = tools(scale, f);
    let old = BOXES.with(|b| {
        b.borrow_mut().iter_mut().find(|b| b.h == h).map(|b| {
            b.scale = scale;
            (std::mem::replace(&mut b.font, font), std::mem::replace(&mut b.brush, brush))
        })
    });
    wear(h, dark, font);
    if let Some((font, brush)) = old {
        // SAFETY: nothing uses the old ones any more.
        unsafe {
            let _ = (DeleteObject(font.into()), DeleteObject(brush.into()));
        }
    }
}

fn place(h: HWND, scale: f32, f: &Field) {
    let high = if f.lines { f.at.h } else { (f.size * 1.4).min(f.at.h) };
    let px = |v: f32| (v * scale).round() as i32;
    // SAFETY: our own box.
    let _ = unsafe { SetWindowPos(h, None, px(f.at.x), px(f.at.center_y() - high * 0.5), px(f.at.w), px(high), SWP_NOZORDER | SWP_NOACTIVATE) };
}

fn end(b: Box_) {
    // SAFETY: our own box, font and brush; the box goes first.
    unsafe {
        let _ = DestroyWindow(b.h);
        let _ = (DeleteObject(b.font.into()), DeleteObject(b.brush.into()));
    }
}

/// The window goes, and its boxes with it: only the fonts and brushes are left.
pub(crate) fn end_all() {
    BOXES.take().into_iter().for_each(|b| {
        // SAFETY: the boxes are destroyed with their window.
        unsafe {
            let _ = (DeleteObject(b.font.into()), DeleteObject(b.brush.into()));
        }
    });
}

/// What a message of a box means for the window.
pub(crate) enum Heard {
    No,
    /// The window itself is moving its boxes: Windows answers.
    Busy,
    Answer(LRESULT),
    Changed(u16),
    /// The keyboard is in this field now.
    Entered(u16),
}

/// Called before the window looks at its own data: a box can speak while that is in use.
pub(crate) fn hear(msg: u32, wp: WPARAM, lp: LPARAM) -> Heard {
    match msg {
        WM_CTLCOLOREDIT => {
            let found = BOXES.with(|b| b.borrow().iter().find(|b| b.h.0 as isize == lp.0).map(|b| (b.of.ink, b.of.ground, b.brush)));
            let Some((ink, ground, brush)) = found else { return Heard::No };
            // SAFETY: the picture that Windows sent along.
            unsafe {
                SetTextColor(HDC(wp.0 as *mut _), colorref(ink));
                SetBkColor(HDC(wp.0 as *mut _), colorref(ground));
            }
            Heard::Answer(LRESULT(brush.0 as isize))
        }
        _ if WORKING.get() => Heard::Busy,
        WM_COMMAND if lp.0 != 0 => match ((wp.0 >> 16) as u32, (wp.0 & 0xFFFF) as u16) {
            (EN_CHANGE, id) => Heard::Changed(id),
            (EN_SETFOCUS, id) => {
                // SAFETY: only asks for the window that the box is in.
                if let Ok(window) = unsafe { GetParent(HWND(lp.0 as *mut _)) } {
                    aether_core::walk::leave(window);
                }
                Heard::Entered(id)
            }
            _ => Heard::Answer(LRESULT(0)),
        },
        _ => Heard::No,
    }
}

/// Tab, Enter and Escape belong to the window, and so does Ctrl with a letter that the box does not know.
unsafe extern "system" fn keys(h: HWND, m: u32, wp: WPARAM, lp: LPARAM, _: usize, lines: usize) -> LRESULT {
    // SAFETY: only a question to Windows.
    let ctrl = || unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetKeyState(0x11) } < 0;
    match m {
        WM_KEYDOWN | WM_CHAR => {
            let up = match wp.0 {
                VK_TAB | VK_ESCAPE => true,
                VK_RETURN | 0x0A => lines == 0 || ctrl(),
                k => m == WM_KEYDOWN && ctrl() && u8::try_from(k).is_ok_and(|k| k.is_ascii_uppercase() && !b"ACVXZ".contains(&k)),
            };
            if up {
                if m == WM_KEYDOWN {
                    // SAFETY: the window of this box. Sent later, so that the box is done with the key.
                    let _ = unsafe { PostMessageW(GetParent(h).ok(), WM_KEYDOWN, wp, lp) };
                }
                return LRESULT(0);
            }
        }
        WM_NCDESTROY => {
            // SAFETY: put on in `make`.
            let _ = unsafe { RemoveWindowSubclass(h, Some(keys), 1) };
        }
        _ => {}
    }
    // SAFETY: the rest is as Windows does it.
    unsafe { DefSubclassProc(h, m, wp, lp) }
}

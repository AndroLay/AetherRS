//! The window of the history: where it opens, and what the pointer and the keyboard send to `update.rs`.

use windows::Win32::Graphics::Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DwmSetWindowAttribute};
use aether_shell_rt::prelude::*;
use aether_shell_rt::win::{HI, reg_class, screen_at};
use super::{view, with};
use super::effects::run;
use super::state::WIDTH;
use super::update::Key;

const CLASS: PCWSTR = w!("AetherRSClipPanel");
/// Distance to the edge of the screen (96 DPI).
const EDGE: f32 = 14.0;

pub fn register_class() {
    reg_class(CLASS, Some(proc), WNDCLASS_STYLES(0), true);
}

/// Win+V: opens the window, or closes it.
pub fn toggle() {
    // SAFETY: a plain question.
    let before = unsafe { GetForegroundWindow() }.0 as isize;
    let (work, scale) = work_area();
    let room = ((work.bottom - work.top) as f32 / scale - 2.0 * EDGE) as i32;
    let todo = with(|c| {
        c.panel.scale = scale;
        c.toggle(before, room)
    });
    run(todo);
}

/// The part of the pointer's screen that the taskbar leaves free, and the scale of that screen.
fn work_area() -> (RECT, f32) {
    let mut at = POINT::default();
    // SAFETY: fills the local point.
    let _ = unsafe { GetCursorPos(&mut at) };
    let (screen, scale) = screen_at(at);
    (screen.rcWork, scale)
}

pub(super) fn show() {
    let (work, _) = work_area();
    let (height, scale) = with(|c| (c.panel.height, c.panel.scale));
    let px = |v: f32| (v * scale).round() as i32;
    let (w, h) = (px(WIDTH as f32), px(height as f32));
    let x = (work.right - w - px(EDGE)).max(work.left);
    let y = (work.bottom - h - px(EDGE)).max(work.top);
    let style = WS_EX_TOPMOST | WS_EX_TOOLWINDOW;
    // SAFETY: the class is registered when the shell starts.
    let made = unsafe { CreateWindowExW(style, CLASS, w!(""), WS_POPUP, x, y, w, h, None, None, Some(HI.get()), None) };
    let window = match made {
        Ok(h) => h,
        Err(e) => {
            log(&format!("clipboard history: no window ({e})"));
            with(|c| c.close());
            return;
        }
    };
    with(|c| c.panel.window = window.0 as isize);
    let corners = aether_core::corners::dwm();
    // SAFETY: our own window; the value lives for the call.
    unsafe {
        let _ = DwmSetWindowAttribute(
            window,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&corners as *const u32).cast(),
            std::mem::size_of::<u32>() as u32,
        );
        aether_core::motion::popup_show(window, true, 12);
        let _ = SetForegroundWindow(window);
    }
}

pub(super) fn destroy(window: isize) {
    if window != 0 {
        // SAFETY: made by `show`, and the state has let go of it.
        let _ = unsafe { DestroyWindow(HWND(window as *mut _)) };
    }
}

pub(super) fn draw_again() {
    let window = with(|c| c.panel.window);
    if window != 0 {
        // SAFETY: our own window; it is drawn later, not during this call.
        let _ = unsafe { InvalidateRect(Some(HWND(window as *mut _)), None, false) };
    }
}

/// A position in a mouse message, for 96 DPI.
fn point(lp: LPARAM) -> (i32, i32) {
    let scale = with(|c| c.panel.scale);
    let one = |v: isize| ((v & 0xFFFF) as u16 as i16 as f32 / scale) as i32;
    (one(lp.0), one(lp.0 >> 16))
}

unsafe extern "system" fn proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let todo = match m {
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            view::paint(h);
            return LRESULT(0);
        }
        WM_MOUSEWHEEL => {
            let turn = (wp.0 >> 16) as u16 as i16 as f32 / 120.0;
            with(|c| c.wheel(turn))
        }
        WM_MOUSEMOVE => {
            let (_, y) = point(lp);
            with(|c| c.hover(y))
        }
        WM_LBUTTONUP => {
            let (x, y) = point(lp);
            with(|c| c.click(x, y))
        }
        WM_KEYDOWN => match key(VIRTUAL_KEY(wp.0 as u16)) {
            Some(k) => with(|c| c.key(k)),
            None => Vec::new(),
        },
        WM_CHAR => match char::from_u32(wp.0 as u32) {
            Some(ch) => with(|c| c.typed(ch)),
            None => Vec::new(),
        },
        WM_ACTIVATE if wp.0 & 0xFFFF == WA_INACTIVE as usize => with(|c| c.close()),
        _ => return DefWindowProcW(h, m, wp, lp),
    };
    run(todo);
    LRESULT(0)
}

fn key(vk: VIRTUAL_KEY) -> Option<Key> {
    Some(match vk {
        VK_ESCAPE => Key::Escape,
        VK_RETURN => Key::Enter,
        VK_UP => Key::Up,
        VK_DOWN => Key::Down,
        VK_BACK => Key::Backspace,
        VK_DELETE => Key::Delete,
        _ => return None,
    })
}

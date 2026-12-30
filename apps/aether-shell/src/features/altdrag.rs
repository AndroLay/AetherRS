//! Move a window from anywhere on it: hold a key and drag. Off until it is chosen, because some programs for drawing use
//! Alt and the mouse themselves. The mouse is only listened to while the key is held, so moving it costs nothing
//! otherwise. Everything here runs on the thread of the keyboard hook.

use std::sync::atomic::{AtomicI32, Ordering::Relaxed};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITORINFO, MONITOR_DEFAULTTONEAREST, MonitorFromWindow};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_CONTROL, VK_LMENU, VK_LWIN, VK_RWIN, VK_SHIFT};
use aether_shell_rt::prefs::ini_int;
use aether_shell_rt::prelude::*;
use aether_shell_rt::win::HI;

/// `[windows] altdrag`: 0 off, 1 Alt, 2 the Windows key.
static WITH: AtomicI32 = AtomicI32::new(0);
static HOOK: SyncCell<Cell<isize>> = SyncCell::new(Cell::new(0));
static DRAG: SyncCell<Cell<Option<Drag>>> = SyncCell::new(Cell::new(None));

#[derive(Clone, Copy)]
struct Drag {
    h: isize,
    from: POINT,
    at: RECT,
    max: bool,
}

pub fn reload() {
    WITH.store(ini_int("windows", "altdrag", 0).clamp(0, 2), Relaxed);
}

fn held(vk: u16) -> bool {
    // SAFETY: a plain question.
    (unsafe { GetAsyncKeyState(i32::from(vk)) }) < 0
}

fn key_held() -> bool {
    match WITH.load(Relaxed) {
        1 => held(VK_LMENU.0),
        2 => held(VK_LWIN.0) || held(VK_RWIN.0),
        _ => false,
    }
}

/// Every key of the keyboard hook comes by here.
pub fn key(vk: u32, down: bool) {
    let with = WITH.load(Relaxed);
    if with == 0 {
        return;
    }
    // The right Alt key writes letters on many keyboards.
    let ours = if with == 1 { vk == u32::from(VK_LMENU.0) } else { vk == u32::from(VK_LWIN.0) || vk == u32::from(VK_RWIN.0) };
    if !ours {
        return;
    }
    if down && HOOK.get() == 0 && !aether_shell_rt::session::GAME_FS.load(Relaxed) {
        // SAFETY: our own callback; taken away again when the key goes up.
        if let Ok(h) = unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(mouse), Some(HI.get()), 0) } {
            HOOK.set(h.0 as isize);
        }
    } else if !down && DRAG.get().is_none() {
        stop();
    }
}

fn stop() {
    let h = HOOK.replace(0);
    if h != 0 {
        // SAFETY: set by `key`, given back once.
        let _ = unsafe { UnhookWindowsHookEx(HHOOK(h as _)) };
    }
}

/// A window that may be moved, under the mouse.
fn window_at(pt: POINT) -> Option<Drag> {
    // SAFETY: plain questions about windows.
    unsafe {
        let h = GetAncestor(WindowFromPoint(pt), GA_ROOT);
        let mut pid = 0;
        GetWindowThreadProcessId(h, Some(&mut pid));
        let style = GetWindowLongW(h, GWL_STYLE) as u32;
        if h.0.is_null() || pid == windows::Win32::System::Threading::GetCurrentProcessId() || !IsWindowVisible(h).as_bool() || style & (WS_CAPTION.0 | WS_THICKFRAME.0) == 0 {
            return None;
        }
        let mut c = [0u16; 64];
        let n = GetClassNameW(h, &mut c).max(0) as usize;
        if matches!(String::from_utf16_lossy(&c[..n]).as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" | "Windows.UI.Core.CoreWindow") {
            return None;
        }
        let mut at = RECT::default();
        GetWindowRect(h, &mut at).ok()?;
        let max = IsZoomed(h).as_bool();
        let mut m = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let known = GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut m).as_bool();
        // A film or a game over the whole screen stays there.
        if known && !max && at.left <= m.rcMonitor.left && at.top <= m.rcMonitor.top && at.right >= m.rcMonitor.right && at.bottom >= m.rcMonitor.bottom {
            return None;
        }
        Some(Drag { h: h.0 as isize, from: pt, at, max })
    }
}

fn drag_to(mut d: Drag, pt: POINT) {
    let h = HWND(d.h as _);
    // SAFETY: a window that is gone only makes the calls fail; nothing waits for the other program.
    unsafe {
        if d.max {
            if (pt.x - d.from.x).abs() + (pt.y - d.from.y).abs() < 8 {
                return;
            }
            // A maximized window becomes small first and stays under the mouse.
            let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
            if GetWindowPlacement(h, &mut p).is_err() {
                return;
            }
            let (w, hi) = (p.rcNormalPosition.right - p.rcNormalPosition.left, p.rcNormalPosition.bottom - p.rcNormalPosition.top);
            let part = |v: i32, a: i32, b: i32| f64::from(v - a) / f64::from((b - a).max(1));
            let l = pt.x - (f64::from(w) * part(d.from.x, d.at.left, d.at.right)) as i32;
            let t = pt.y - (f64::from(hi) * part(d.from.y, d.at.top, d.at.bottom)) as i32;
            let _ = ShowWindowAsync(h, SW_RESTORE);
            d = Drag { from: pt, at: RECT { left: l, top: t, right: l + w, bottom: t + hi }, max: false, ..d };
            DRAG.set(Some(d));
        }
        let (x, y) = (d.at.left + pt.x - d.from.x, d.at.top + pt.y - d.from.y);
        let _ = SetWindowPos(h, None, x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS);
    }
}

unsafe extern "system" fn mouse(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let next = || CallNextHookEx(None, code, wp, lp);
    if code != HC_ACTION as i32 || lp.0 == 0 {
        return next();
    }
    let pt = (*(lp.0 as *const MSLLHOOKSTRUCT)).pt;
    match (wp.0 as u32, DRAG.get()) {
        (WM_MOUSEMOVE, Some(d)) => drag_to(d, pt),
        (WM_LBUTTONUP, Some(_)) => {
            DRAG.set(None);
            if !key_held() {
                stop();
            }
            return LRESULT(1);
        }
        // Its release never came, as with Win+L.
        (_, None) if !key_held() => stop(),
        (WM_LBUTTONDOWN, None) if !held(VK_CONTROL.0) && !held(VK_SHIFT.0) && !aether_shell_rt::session::GAME_FS.load(Relaxed) => {
            if let Some(d) = window_at(pt) {
                DRAG.set(Some(d));
                // Alt alone would open the menu of the window, Win alone Start.
                crate::shell::keyboard_hook::drag_began();
                let _ = SetForegroundWindow(HWND(d.h as _));
                return LRESULT(1);
            }
        }
        _ => {}
    }
    next()
}

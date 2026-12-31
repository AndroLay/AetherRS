//! Small helpers for windows: sizes at this scale, timers, drawing again, window classes, sending keys.

use std::ffi::c_void;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::core::PCSTR;
use crate::ids::{T_TRIM, W12_KBSIG, WM_W12_RENDER};
use crate::prelude::*;

/// A size at 96 DPI, scaled to the screen's DPI and rounded.
pub fn s(v: f32) -> i32 {
    (v * DPI.get() as f32 / 96.0).round() as i32
}

/// The same as a float, not rounded.
pub fn sf(v: f32) -> f32 {
    v * DPI.get() as f32 / 96.0
}

/// The screen at a place, or the main one, and how much larger it shows things than at 96 DPI. For windows that open where
/// the pointer is: `s` and `sf` are for the screen of the taskbar.
pub fn screen_at(at: POINT) -> (MONITORINFO, f32) {
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MonitorFromPoint};
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    let (mut dx, mut dy) = (96, 96);
    // SAFETY: plain questions; what they fill lives here.
    unsafe {
        let mon = MonitorFromPoint(at, MONITOR_DEFAULTTOPRIMARY);
        let _ = GetMonitorInfoW(mon, &mut mi);
        let _ = GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
    }
    (mi, dx.max(96) as f32 / 96.0)
}

/// `SetTimer(g_msg, id, ms, nullptr)`.
pub fn set_timer(id: i32, ms: u32) {
    unsafe { SetTimer(Some(MSG.get()), id as usize, ms, None) };
}

/// The same for work that is not urgent: Windows may let it wait up to `late` ms, together with other timers, so that
/// the processor sleeps longer in one piece.
pub fn set_timer_loose(id: i32, ms: u32, late: u32) {
    // SAFETY: a timer of our own message window.
    unsafe { windows::Win32::UI::WindowsAndMessaging::SetCoalescableTimer(Some(MSG.get()), id as usize, ms, None, late) };
}

/// `KillTimer(g_msg, id)`.
pub fn kill_timer(id: i32) {
    let _ = unsafe { KillTimer(Some(MSG.get()), id as usize) };
}

/// Gives back unused memory once, 3 seconds after a panel or the notch closed.
pub fn trim_soon() {
    set_timer(T_TRIM, 3000);
}

/// One of our own layered windows (prop "w12l").
pub fn is_layered_ours(h: HWND) -> bool {
    if h.0.is_null() {
        return false;
    }
    let v = unsafe { GetPropW(h, w!("w12l")) };
    !v.0.is_null()
}

/// Used instead of `InvalidateRect` in the whole shell.
pub fn w12_invalidate(h: HWND, rect: Option<&RECT>, erase: bool) -> bool {
    if is_layered_ours(h) {
        let v = unsafe { GetPropW(h, w!("w12p")) };
        if v.0.is_null() {
            let _ = unsafe { SetPropW(h, w!("w12p"), Some(HANDLE(1 as *mut c_void))) };
            let _ = unsafe { PostMessageW(Some(h), WM_W12_RENDER, WPARAM(0), LPARAM(0)) };
        }
        return true;
    }
    unsafe { InvalidateRect(Some(h), rect.map(|r| r as *const RECT), erase) }.as_bool()
}

pub(crate) fn say_how_to_redraw() {
    aether_core::uia::redraws(|h| {
        w12_invalidate(h, None, false);
    });
}

/// `uia::present` for a window that is drawn with `w12_invalidate`. The places are pixels of the window.
pub fn tell(h: HWND, items: impl FnOnce() -> Vec<aether_core::uia::Item>) {
    say_how_to_redraw();
    aether_core::uia::present(h, false, 0.0, 1.0, items);
}

/// Used instead of `UpdateWindow` in the whole shell.
pub fn w12_update(h: HWND) -> bool {
    if is_layered_ours(h) {
        let v = unsafe { GetPropW(h, w!("w12p")) };
        if !v.0.is_null() {
            let _ = unsafe { SendMessageW(h, WM_W12_RENDER, None, None) };
        }
        return true;
    }
    unsafe { UpdateWindow(h) }.as_bool()
}

/// Registers a window class silently.
pub fn reg_class(name: PCWSTR, proc_: WNDPROC, style: WNDCLASS_STYLES, cursor: bool) {
    let mut wc: WNDCLASSEXW = unsafe { std::mem::zeroed() };
    wc.cbSize = std::mem::size_of::<WNDCLASSEXW>() as u32;
    wc.style = style;
    wc.lpfnWndProc = proc_;
    wc.hInstance = HI.get();
    wc.lpszClassName = name;
    if cursor {
        if let Ok(c) = unsafe { LoadCursorW(None, IDC_ARROW) } {
            wc.hCursor = c;
        }
    }
    let _ = unsafe { RegisterClassExW(&wc) };
}

/// Synchronize Windows 11 immersive popup menu theme (dark vs light) via uxtheme ordinals 135/136.
pub fn sync_popup_menu_theme(dark: bool) {
    type SetPreferredAppModeFn = unsafe extern "system" fn(i32) -> i32;
    type FlushMenuThemesFn = unsafe extern "system" fn();
    // SAFETY: functions 135 (SetPreferredAppMode; before 1903 it took a BOOL, which is passed alike) and 136
    // (FlushMenuThemes) of uxtheme.
    unsafe {
        let Ok(hmod) = LoadLibraryW(w!("uxtheme.dll")) else {
            return;
        };
        if let Some(p_set) = GetProcAddress(hmod, PCSTR(135usize as *const u8)) {
            let f: SetPreferredAppModeFn = std::mem::transmute(p_set);
            let _ = f(if dark { 2 } else { 3 });
        }
        if let Some(p_flush) = GetProcAddress(hmod, PCSTR(136usize as *const u8)) {
            let f: FlushMenuThemesFn = std::mem::transmute(p_flush);
            f();
        }
    }
}

/// Holds `k1` and presses `k2` (and optionally `k3`), tagged with `W12_KBSIG`.
pub fn send_keys(k1: u16, k2: u16, k3: u16) {
    let mut inputs: Vec<INPUT> = Vec::with_capacity(6);
    let mut key = |vk: u16, up: bool| {
        let ext = vk == VK_LWIN.0 || (vk >= VK_VOLUME_MUTE.0 && vk <= VK_MEDIA_PLAY_PAUSE.0);
        let mut flags: u32 = 0;
        if up {
            flags |= KEYEVENTF_KEYUP.0;
        }
        if ext {
            flags |= KEYEVENTF_EXTENDEDKEY.0;
        }
        inputs.push(INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(vk),
                    wScan: 0,
                    dwFlags: KEYBD_EVENT_FLAGS(flags),
                    time: 0,
                    dwExtraInfo: W12_KBSIG,
                },
            },
        });
    };
    key(k1, false);
    if k2 != 0 && k3 != 0 {
        key(k2, false);
        key(k3, false);
        key(k3, true);
        key(k2, true);
    } else if k2 != 0 {
        key(k2, false);
        key(k2, true);
    }
    key(k1, true);
    unsafe {
        let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

// ---- Windows, screen, settings ----
// What worker threads or hooks also read is in atomic wrappers.
pub static HI: crate::sync::AtomicHandle<HINSTANCE> = crate::sync::AtomicHandle::null();
pub static MSG: crate::sync::AtomicHandle<HWND> = crate::sync::AtomicHandle::null();
pub static TIP: SyncCell<Cell<HWND>> = SyncCell::new(Cell::new(HWND(std::ptr::null_mut())));
pub static DPI: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(96));

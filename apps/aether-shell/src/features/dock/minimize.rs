//! A minimized window shrinks into its icon.

use windows::Win32::Graphics::Dwm::{
    DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY, DWM_TNP_RECTDESTINATION, DWM_TNP_SOURCECLIENTAREAONLY, DWM_TNP_VISIBLE,
    DwmRegisterThumbnail, DwmUnregisterThumbnail, DwmUpdateThumbnailProperties,
};
use windows::Win32::System::SystemInformation::GetTickCount64;
use aether_shell_rt::bar::ANIM_WND;
use aether_shell_rt::icons::icon_size;
use aether_shell_rt::ids::T_MINANIM;
use aether_shell_rt::prelude::*;
use aether_shell_rt::session::FULLSCREEN;
use aether_shell_rt::win::MSG;
use crate::features::dock::state::{ANIM_FROM, ANIM_START, ANIM_TO};

/// Command line of process `pid` (re-exported from `aether_core::proc`).
pub use aether_core::proc::process_cmdline;

/// The DWM thumbnail of the animation, as isize (windows 0.61.3 has no HTHUMBNAIL).
static ANIM_THUMB: SyncCell<Cell<isize>> = SyncCell::new(Cell::new(0));

/// The animation's window is transparent and never active.
pub unsafe extern "system" fn anim_wnd_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if m == WM_NCHITTEST {
        return LRESULT(HTTRANSPARENT as isize);
    }
    if m == WM_MOUSEACTIVATE {
        return LRESULT(MA_NOACTIVATE as isize);
    }
    unsafe { DefWindowProcW(h, m, wp, lp) }
}

static MIN_ANIM_BOOST: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
fn min_boost_set(on: bool) {
    let was = MIN_ANIM_BOOST.get();
    if on && !was {
        MIN_ANIM_BOOST.set(true);
        aether_core::anim::boost_begin();
    } else if !on && was {
        MIN_ANIM_BOOST.set(false);
        aether_core::anim::boost_end();
    }
}

/// Ends the minimize animation.
pub fn min_anim_stop() {
    aether_core::anim::beat_end(MSG.get(), T_MINANIM as usize);
    min_boost_set(false);
    let thumb = ANIM_THUMB.get();
    if thumb != 0 {
        let _ = unsafe { DwmUnregisterThumbnail(thumb) };
        ANIM_THUMB.set(0);
    }
    let aw = ANIM_WND.get();
    if !aw.0.is_null() {
        let _ = unsafe { ShowWindow(aw, SW_HIDE) };
    }
}

/// One step of the animation: the thumbnail shrinks from the window to the dock icon.
pub fn min_anim_step() {
    if ANIM_THUMB.get() == 0 {
        min_anim_stop();
        return;
    }
    // The difference wraps around, as tick counts do.
    let elapsed = unsafe { GetTickCount64() }.saturating_sub(ANIM_START.get()) as f32;
    let t = elapsed / 300.0;
    if t >= 1.0 {
        min_anim_stop();
        return;
    }
    // Slow at first, then faster and faster.
    let e = t * t * (1.6 - 0.6 * t);
    let from = ANIM_FROM.get();
    let to = ANIM_TO.get();
    let mix = |a: i32, b: i32| a + ((b - a) as f32 * e) as i32;
    let rect = RECT {
        left: mix(from.left, to.left),
        top: mix(from.top, to.top),
        right: mix(from.right, to.right),
        bottom: mix(from.bottom, to.bottom),
    };
    let props = DWM_THUMBNAIL_PROPERTIES {
        dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_OPACITY | DWM_TNP_VISIBLE | DWM_TNP_SOURCECLIENTAREAONLY,
        rcDestination: rect,
        opacity: (255.0 * if t < 0.75 { 1.0 } else { (1.0 - t) / 0.25 }) as u8,
        fVisible: BOOL(1),
        fSourceClientAreaOnly: BOOL(0),
        ..unsafe { std::mem::zeroed() }
    };
    let _ = unsafe { DwmUpdateThumbnailProperties(ANIM_THUMB.get(), &props) };
}

/// The last `GetTickCount64` of `min_anim_start`.
static MIN_ANIM_LAST_TICK: SyncCell<Cell<u64>> = SyncCell::new(Cell::new(0));

/// Starts the animation of a minimized window towards its dock icon.
pub fn min_anim_start(w: HWND) {
    if !aether_core::anim::is_enabled() {
        return;
    }
    let aw = ANIM_WND.get();
    if aw.0.is_null() || FULLSCREEN.get() {
        return;
    }
    // Win+D / Win+M minimize many windows at once; their animations would cover each other. Skipped during a series
    // of minimizes (400 ms) or while Win + D/M is held.
    let now = unsafe { GetTickCount64() };
    let burst = now.saturating_sub(MIN_ANIM_LAST_TICK.get()) < 400;
    MIN_ANIM_LAST_TICK.set(now);
    // GetAsyncKeyState: the high bit (down) is a negative i16.
    let key_down = |vk: i32| unsafe { GetAsyncKeyState(vk) } < 0;
    let win_held = key_down(VK_LWIN.0 as i32) || key_down(VK_RWIN.0 as i32);
    let dm_held = key_down(b'D' as i32) || key_down(b'M' as i32);
    if burst || (win_held && dm_held) {
        return;
    }
    let mut icon = RECT::default();
    if !super::clicks::dock_icon_rect(w, &mut icon) {
        return;
    }
    let mut wpl: WINDOWPLACEMENT = unsafe { std::mem::zeroed() };
    wpl.length = std::mem::size_of::<WINDOWPLACEMENT>() as u32;
    if unsafe { GetWindowPlacement(w, &mut wpl) }.is_err() {
        return;
    }
    let mut from = wpl.rcNormalPosition;
    if (wpl.flags.0 & WPF_RESTORETOMAXIMIZED.0) != 0 {
        let mut mi: MONITORINFO = unsafe { std::mem::zeroed() };
        mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        let mon = unsafe { MonitorFromWindow(w, MONITOR_DEFAULTTOPRIMARY) };
        if unsafe { GetMonitorInfoW(mon, &mut mi) }.as_bool() {
            from = mi.rcWork;
        }
    }
    let fw = from.right - from.left;
    let fh = from.bottom - from.top;
    if fw <= 0 || fh <= 0 {
        return;
    }
    min_anim_stop();
    let thumb = match unsafe { DwmRegisterThumbnail(aw, w) } {
        Ok(t) => t,
        Err(_) => return, // the thumbnail stays zero (reset by min_anim_stop)
    };
    ANIM_THUMB.set(thumb);
    let vx = unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) };
    let vy = unsafe { GetSystemMetrics(SM_YVIRTUALSCREEN) };
    let sw = unsafe { GetSystemMetrics(SM_CXVIRTUALSCREEN) }.max(1);
    let sh = unsafe { GetSystemMetrics(SM_CYVIRTUALSCREEN) }.max(1);
    let tw = icon_size() as f32 * 1.4; // the end: as large as the icon, with the window's proportions
    let thh = tw * fh as f32 / fw as f32;
    let cx = (icon.left + icon.right) as f32 / 2.0 - vx as f32;
    let cy = (icon.top + icon.bottom) as f32 / 2.0 - vy as f32;
    ANIM_FROM.set(RECT {
        left: from.left - vx,
        top: from.top - vy,
        right: from.right - vx,
        bottom: from.bottom - vy,
    });
    ANIM_TO.set(RECT {
        left: (cx - tw / 2.0) as i32,
        right: (cx + tw / 2.0) as i32,
        top: (cy - thh / 2.0) as i32,
        bottom: (cy + thh / 2.0) as i32,
    });
    ANIM_START.set(unsafe { GetTickCount64() });
    let _ = unsafe {
        SetWindowPos(aw, Some(HWND_TOPMOST), vx, vy, sw, sh, SWP_NOACTIVATE | SWP_SHOWWINDOW)
    };
    super::pills::raise_pills(); // the dock stays above the thumbnail: raise the pills again
    min_anim_step();
    min_boost_set(true);
    aether_core::anim::beat(MSG.get(), T_MINANIM as usize);
}

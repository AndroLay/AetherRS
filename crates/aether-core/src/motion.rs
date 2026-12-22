//! Short window animations shared by the shell and the apps. They follow the animation preset (Off = no
//! animation at all), run on the window's own thread with one timer, and stop by themselves.
//!
//! - `popup_show`: our own popup fades in while rising a few pixels.
//! - `glide_to`: another app's window is snapped or tiled. It gets its final size at once and only its
//!   position moves, so the app lays out its content a single time and heavy apps don't stutter.

use crate::anim;
use std::cell::RefCell;
use std::time::Instant;
use windows::Win32::Foundation::{COLORREF, HWND, RECT};
use windows::Win32::Graphics::Gdi::UpdateWindow;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::*;

const POPUP_TIMER: usize = 0xAE01;
const POPUP_MS: f32 = 140.0;
const GLIDE_MS: f32 = 170.0;

struct Popup {
    h: isize,
    x: i32,
    y: i32,
    dy: i32,
    t0: Instant,
}

struct Glide {
    h: isize,
    from: (i32, i32),
    to: (i32, i32),
    t0: Instant,
}

thread_local! {
    static POPUPS: RefCell<Vec<Popup>> = const { RefCell::new(Vec::new()) };
    static GLIDES: RefCell<Vec<Glide>> = const { RefCell::new(Vec::new()) };
    static GLIDE_TIMER: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn hw(h: isize) -> HWND {
    HWND(h as *mut core::ffi::c_void)
}

fn lerp(a: i32, b: i32, k: f32) -> i32 {
    a + ((b - a) as f32 * k).round() as i32
}

/// Progress 0..=1 of an animation started at `t0`.
fn progress(t0: Instant, ms: f32) -> f32 {
    (t0.elapsed().as_secs_f32() * 1000.0 / anim::scale_ms(ms).max(1.0)).clamp(0.0, 1.0)
}

/// Show one of our popups: it fades in and travels `rise_dip` (positive = upwards, 0 = fade only).
/// For opaque windows without a DWM backdrop; the window keeps `WS_EX_LAYERED` afterwards.
pub fn popup_show(h: HWND, activate: bool, rise_dip: i32) {
    let cmd = if activate { SW_SHOW } else { SW_SHOWNOACTIVATE };
    // SAFETY: h is a window of the calling thread.
    unsafe {
        let mut rc = RECT::default();
        if !anim::is_enabled() || GetWindowRect(h, &mut rc).is_err() {
            let _ = ShowWindow(h, cmd);
            return;
        }
        let ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
        SetWindowLongPtrW(h, GWL_EXSTYLE, ex | WS_EX_LAYERED.0 as isize);
        if SetLayeredWindowAttributes(h, COLORREF(0), 0, LWA_ALPHA).is_err() {
            SetWindowLongPtrW(h, GWL_EXSTYLE, ex);
            let _ = ShowWindow(h, cmd);
            return;
        }
        let dy = rise_dip * GetDpiForWindow(h).max(96) as i32 / 96;
        if dy != 0 {
            let _ = SetWindowPos(h, None, rc.left, rc.top + dy, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        }
        let _ = ShowWindow(h, cmd);
        let _ = UpdateWindow(h);
        POPUPS.with(|p| {
            let mut p = p.borrow_mut();
            p.retain(|x| x.h != h.0 as isize);
            p.push(Popup { h: h.0 as isize, x: rc.left, y: rc.top, dy, t0: Instant::now() });
        });
        SetTimer(Some(h), POPUP_TIMER, anim::frame_ms(), Some(popup_tick));
    }
}

unsafe extern "system" fn popup_tick(h: HWND, _m: u32, id: usize, _t: u32) {
    // SAFETY: timer callback on the thread that owns the timer; window calls on live or dead handles only fail.
    unsafe {
        let Some((x, y, dy, k)) = POPUPS.with(|p| p.borrow().iter().find(|x| x.h == h.0 as isize).map(|x| (x.x, x.y, x.dy, progress(x.t0, POPUP_MS)))) else {
            let _ = KillTimer(Some(h), id);
            return;
        };
        let e = anim::ease_out_cubic(k);
        let _ = SetLayeredWindowAttributes(h, COLORREF(0), (255.0 * e).round() as u8, LWA_ALPHA);
        if dy != 0 {
            let _ = SetWindowPos(h, None, x, y + lerp(dy, 0, e), 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        }
        if k >= 1.0 {
            let _ = KillTimer(Some(h), id);
            // Also drop entries of popups that were closed while still fading in.
            POPUPS.with(|p| p.borrow_mut().retain(|x| x.h != h.0 as isize && IsWindow(Some(hw(x.h))).as_bool()));
        }
    }
}

/// Move `w` to the rectangle (x, y, cx, cy) with a short glide. `after`/`flags` as in `SetWindowPos`.
#[allow(clippy::too_many_arguments)]
pub fn glide_to(w: HWND, after: Option<HWND>, x: i32, y: i32, cx: i32, cy: i32, flags: SET_WINDOW_POS_FLAGS) {
    cancel_glide(w);
    // SAFETY: window placement calls on a top-level window; failures leave it where it is.
    unsafe {
        let mut rc = RECT::default();
        let visible = IsWindowVisible(w).as_bool() && GetWindowRect(w, &mut rc).is_ok();
        // Start where the new size is centered on the old window.
        let from = ((rc.left + rc.right - cx) / 2, (rc.top + rc.bottom - cy) / 2);
        if !anim::is_enabled() || !visible || (from.0 - x).abs() + (from.1 - y).abs() < 8 {
            let _ = SetWindowPos(w, after, x, y, cx, cy, flags);
            return;
        }
        let _ = SetWindowPos(w, after, from.0, from.1, cx, cy, flags);
        GLIDES.with(|g| g.borrow_mut().push(Glide { h: w.0 as isize, from, to: (x, y), t0: Instant::now() }));
        if GLIDE_TIMER.with(|t| t.get()) == 0 {
            anim::boost_begin();
            GLIDE_TIMER.with(|t| t.set(SetTimer(None, 0, anim::frame_ms(), Some(glide_tick))));
        }
    }
}

unsafe extern "system" fn glide_tick(_h: HWND, _m: u32, id: usize, _t: u32) {
    // SAFETY: timer callback on the thread that owns the timer; window calls on live or dead handles only fail.
    unsafe {
        let done = GLIDES.with(|g| {
            let mut g = g.borrow_mut();
            g.retain(|a| {
                let k = progress(a.t0, GLIDE_MS);
                let e = anim::ease_out_cubic(k);
                let f = SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS;
                let _ = SetWindowPos(hw(a.h), None, lerp(a.from.0, a.to.0, e), lerp(a.from.1, a.to.1, e), 0, 0, f);
                k < 1.0
            });
            g.is_empty()
        });
        if done {
            let _ = KillTimer(None, id);
            GLIDE_TIMER.with(|t| t.set(0));
            anim::boost_end();
        }
    }
}

/// Put a gliding window at its destination right away (a new command for it arrives).
pub fn finish_glide(w: HWND) {
    if let Some(to) = take_glide(w) {
        // SAFETY: top-level window; failures are harmless.
        unsafe {
            let _ = SetWindowPos(w, None, to.0, to.1, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }
}

/// Stop gliding and leave the window where it is (the user grabbed it).
pub fn cancel_glide(w: HWND) {
    let _ = take_glide(w);
}

fn take_glide(w: HWND) -> Option<(i32, i32)> {
    GLIDES.with(|g| {
        let mut g = g.borrow_mut();
        let i = g.iter().position(|a| a.h == w.0 as isize)?;
        Some(g.remove(i).to)
    })
}

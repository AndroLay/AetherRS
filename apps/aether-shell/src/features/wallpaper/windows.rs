//! The windows that hold the picture of a wallpaper program, and what is known of them.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{BLACK_BRUSH, GetStockObject, HBRUSH};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GWL_STYLE, GW_CHILD, GW_HWNDNEXT, GetWindow, GetWindowLongPtrW,
    GetWindowThreadProcessId, HWND_BOTTOM, IsWindow, IsWindowVisible, MA_NOACTIVATE, RegisterClassExW, WINDOW_EX_STYLE,
    WINDOW_STYLE, WM_MOUSEACTIVATE, WNDCLASSEXW, WS_CLIPCHILDREN, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
    WS_VISIBLE,
};
use aether_shell_rt::prelude::*;
use aether_shell_rt::win::HI;
use super::programs::{WALLPAPER_EXES, side_live};
use super::stack::reordering;

/// The desktop sits above a live wallpaper: its wallpaper renders see-through (desktop::window::desk_wall_read).
static ACTIVE: AtomicBool = AtomicBool::new(false);

pub(super) fn set_active(on: bool) {
    ACTIVE.store(on, Ordering::SeqCst);
}

/// A live wallpaper shows behind the desktop: hosted by AetherRS, or by Windows Explorer in side-by-side mode.
pub fn wallapps_active() -> bool {
    ACTIVE.load(Ordering::Relaxed) || side_live()
}

/// Window handles as `isize` (HWND is not Send). UI thread only. The lock is never held across calls that
/// send messages to the desktop window (its WM_WINDOWPOSCHANGING reads this state).
pub(super) struct State {
    pub(super) classes: bool,
    pub(super) logged: bool,
    /// Hidden top-level "WorkerW" holding the "SHELLDLL_DefView" child (classic lookup).
    pub(super) holder: isize,
    /// Hidden "WorkerW" child of the shell desktop (24H2 lookup).
    pub(super) child: isize,
    /// Top-level "WorkerW" containers for app windows (hidden while empty).
    pub(super) tops: Vec<isize>,
    /// Interim desktop window while a live wallpaper shows, and the shell window it stands in for.
    pub(super) live: isize,
    pub(super) shell: isize,
}

static ST: Mutex<State> =
    Mutex::new(State { classes: false, logged: false, holder: 0, child: 0, tops: Vec::new(), live: 0, shell: 0 });

pub(super) fn st() -> std::sync::MutexGuard<'static, State> {
    ST.lock().unwrap_or_else(|e| e.into_inner())
}

pub(super) fn hw(v: isize) -> HWND {
    HWND(v as *mut std::ffi::c_void)
}

pub(super) fn alive(v: isize) -> bool {
    // SAFETY: IsWindow accepts any value.
    v != 0 && unsafe { IsWindow(Some(hw(v))) }.as_bool()
}

pub(super) fn visible(v: isize) -> bool {
    // SAFETY: plain window query.
    v != 0 && unsafe { IsWindowVisible(hw(v)) }.as_bool()
}

pub(super) fn first_child(h: HWND) -> Option<HWND> {
    // SAFETY: plain window query.
    unsafe { GetWindow(h, GW_CHILD) }.ok().filter(|c| !c.0.is_null())
}

pub(super) fn next_sibling(h: HWND) -> Option<HWND> {
    // SAFETY: plain window query.
    unsafe { GetWindow(h, GW_HWNDNEXT) }.ok().filter(|c| !c.0.is_null())
}

pub(super) fn window_pid(h: HWND) -> u32 {
    let mut pid = 0u32;
    // SAFETY: plain window query.
    unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
    pid
}

/// Returns `true` when `container` holds at least one REAL, visible, non-zero-sized live wallpaper child window.
/// Prevents hidden / 0x0 leftover Wallpaper Engine windows from holding `ACTIVE = true` over a black `WorkerW`!
pub(super) fn has_live_child(container: HWND) -> bool {
    let mut c = first_child(container);
    while let Some(ch) = c {
        c = next_sibling(ch);
        // The window's own flag: `IsWindowVisible` also asks the container, which stays hidden until somebody is in it.
        // SAFETY: plain window queries.
        if unsafe { IsWindow(Some(ch)) }.as_bool()
            && unsafe { GetWindowLongPtrW(ch, GWL_STYLE) } as u32 & WS_VISIBLE.0 != 0
            && !unsafe { IsIconic(ch) }.as_bool()
        {
            let mut rc = RECT::default();
            if unsafe { GetWindowRect(ch, &mut rc) }.is_ok()
                && (rc.right - rc.left) >= 64
                && (rc.bottom - rc.top) >= 64
            {
                return true;
            }
        }
    }
    false
}

/// Returns `true` if `h` belongs to a known live wallpaper process (Wallpaper Engine, Lively, etc.).
pub fn is_wallpaper_app_window(h: HWND) -> bool {
    let pid = window_pid(h);
    pid != 0 && crate::shell::other_windows::program_of(h, pid).is_some_and(|n| WALLPAPER_EXES.contains(&n.as_str()))
}

unsafe extern "system" fn layer_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if m == WM_MOUSEACTIVATE {
        return LRESULT(MA_NOACTIVATE as isize);
    }
    if m == WM_WINDOWPOSCHANGING && !reordering() {
        let raw = h.0 as isize;
        let (live, holder, is_top, is_holder) = {
            let s = st();
            (s.live, s.holder, s.tops.contains(&raw), raw == s.holder)
        };
        if is_top || is_holder {
            let p = lp.0 as *mut WINDOWPOS;
            // Never let Wallpaper Engine / Lively raise its WorkerW container above `live` or above desktop widgets!
            let anchor = if is_holder {
                HWND_BOTTOM
            } else if live != 0 && alive(live) {
                hw(live)
            } else if holder != 0 && alive(holder) {
                hw(holder)
            } else {
                HWND_BOTTOM
            };
            // SAFETY: a WINDOWPOS that lives during WM_WINDOWPOSCHANGING and may be changed.
            unsafe {
                (*p).hwndInsertAfter = anchor;
                (*p).flags = SET_WINDOW_POS_FLAGS((*p).flags.0 & !SWP_NOZORDER.0);
            }
            return LRESULT(0);
        }
    }
    // SAFETY: default handling for our own window.
    unsafe { DefWindowProcW(h, m, wp, lp) }
}

/// The one place that registers "WorkerW": a second registration of the name fails without a word, and its windows
/// would get this procedure anyway (desktop.rs `desk_move_to_live_worker` puts its own on the window). CS_DBLCLKS and
/// the arrow are for that desktop.
pub fn register_classes() {
    for (name, brush) in [(w!("WorkerW"), true), (w!("SHELLDLL_DefView"), false)] {
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_DBLCLKS,
            // SAFETY: a system cursor, never freed.
            hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default(),
            lpfnWndProc: Some(layer_proc),
            hInstance: HI.get(),
            lpszClassName: name,
            // SAFETY: stock object, never freed.
            hbrBackground: if brush { HBRUSH(unsafe { GetStockObject(BLACK_BRUSH) }.0) } else { HBRUSH::default() },
            ..Default::default()
        };
        // SAFETY: wc is complete; registering an existing class only fails.
        unsafe { RegisterClassExW(&wc) };
    }
}

pub(super) fn virt() -> (i32, i32, i32, i32) {
    // SAFETY: metrics queries.
    unsafe {
        (
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_CYVIRTUALSCREEN),
        )
    }
}

pub(super) fn create(
    class: windows::core::PCWSTR,
    ex: WINDOW_EX_STYLE,
    style: WINDOW_STYLE,
    r: (i32, i32, i32, i32),
    parent: Option<HWND>,
) -> isize {
    // SAFETY: registered class; the parent (when given) is our own window.
    unsafe { CreateWindowExW(ex, class, w!(""), style, r.0, r.1, r.2, r.3, parent, None, Some(HI.get()), None) }
        .map_or(0, |h| h.0 as isize)
}

pub(super) fn new_container(r: (i32, i32, i32, i32)) -> isize {
    create(w!("WorkerW"), WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, WS_POPUP | WS_CLIPCHILDREN, r, None)
}

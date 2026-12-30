//! `[windows] dim` (0 = off, else percent): a dark layer right behind the window in front.

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{BLACK_BRUSH, GetStockObject, HBRUSH};
use windows::core::{PCWSTR, w};
use aether_shell_rt::prefs::ini_int;
use aether_shell_rt::prelude::*;
use aether_shell_rt::session::FULLSCREEN;
use aether_shell_rt::win::HI;
use aether_shell_rt::window_identity::is_task_window;

static DIM: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
static DIM_WND: SyncCell<Cell<HWND>> = SyncCell::new(Cell::new(HWND(std::ptr::null_mut())));

pub(super) fn dim_hide() {
    let h = DIM_WND.get();
    if !h.0.is_null() {
        // SAFETY: our own window.
        let _ = unsafe { ShowWindow(h, SW_HIDE) };
    }
}

unsafe extern "system" fn dim_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    DefWindowProcW(h, m, wp, lp)
}

/// Another window is in front: put the dark layer right behind it.
pub fn on_foreground(fg: HWND) {
    if DIM.get() == 0 {
        return;
    }
    // SAFETY: plain window calls; every handle may be gone, then they fail.
    unsafe {
        let root = GetAncestor(fg, GA_ROOTOWNER);
        let root = if root.0.is_null() { fg } else { root };
        let topmost = GetWindowLongW(root, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0;
        if FULLSCREEN.get() || topmost || !is_task_window(root) {
            return dim_hide(); // the desktop, a menu, Start: nothing to put forward
        }
        let mut h = DIM_WND.get();
        if h.0.is_null() {
            let wc = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(dim_proc),
                hInstance: HI.get(),
                lpszClassName: w!("AetherRSDim"),
                hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0),
                ..Default::default()
            };
            RegisterClassExW(&wc);
            let ex = WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TRANSPARENT;
            h = CreateWindowExW(ex, w!("AetherRSDim"), PCWSTR::null(), WS_POPUP, 0, 0, 1, 1, None, None, Some(HI.get()), None).unwrap_or_default();
            if h.0.is_null() {
                return;
            }
            DIM_WND.set(h);
        }
        let _ = SetLayeredWindowAttributes(h, COLORREF(0), (DIM.get().clamp(5, 80) * 255 / 100) as u8, LWA_ALPHA);
        let r = crate::shell::monitors::virtual_desktop_rect();
        let _ = SetWindowPos(h, Some(root), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_NOOWNERZORDER);
    }
}

pub(super) fn reload() {
    let dim = ini_int("windows", "dim", 0).clamp(0, 80);
    if DIM.replace(dim) != dim && dim == 0 {
        stop(); // when off it takes no memory
    }
}

pub(super) fn stop() {
    let h = DIM_WND.replace(HWND(std::ptr::null_mut()));
    if !h.0.is_null() {
        // SAFETY: our own window.
        let _ = unsafe { DestroyWindow(h) };
    }
}

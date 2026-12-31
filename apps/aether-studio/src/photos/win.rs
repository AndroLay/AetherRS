//! The window of Photos: starting it, and what Windows says to it. What a message leads to is decided in `mouse.rs`,
//! `keys.rs` and `commands.rs`.
//!
//! The view lives in a thread-local `RefCell`. Anything that can run a modal loop (dialogs, menus, shell
//! calls that broadcast messages) runs *outside* the borrow, so re-entrant messages still find the view.

use std::cell::RefCell;
use std::time::Instant;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{BeginPaint, ClientToScreen, EndPaint, PAINTSTRUCT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::UI::HiDpi::{GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::{DragAcceptFiles, DragFinish, DragQueryFileW, HDROP};
use windows::Win32::UI::WindowsAndMessaging::*;
use super::{keys, menus, mouse};
use super::commands::*;
use crate::app_frame::{self, apply_frame, menu_theme, want_dark};
use super::img::{WM_DECODED, WM_GALLERY_SCANNED};
use super::{gfx, View, T_ANIM, T_BAR, T_FADE, T_LOAD, T_SLIDE, T_TIP, T_TOAST};

const CLASS: PCWSTR = w!("AetherRSPhotos");
const REG_RECT: &str = "PhotosWindow";
const WM_MOUSELEAVE: u32 = 0x02A3;

thread_local! {
    static VIEW: RefCell<Option<View>> = const { RefCell::new(None) };
    static SAVED: RefCell<Option<app_frame::Saved>> = const { RefCell::new(None) };
}

pub(super) fn with<R>(f: impl FnOnce(&mut View) -> R) -> Option<R> {
    VIEW.with(|v| v.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(f)))
}

pub(super) fn retheme(h: HWND) {
    let dark = want_dark();
    apply_frame(h, dark, true);
    menu_theme(dark);
    with(|v| {
        v.dark = dark;
        v.redraw();
    });
}

fn save_window(h: HWND) {
    let normal = SAVED.with(|s| s.borrow().map(|x| x.wp));
    app_frame::save_window(h, REG_RECT, normal);
}

fn restore_window(h: HWND) -> bool {
    app_frame::restore_window(h, REG_RECT)
}

/// Enter or leave full screen (covers the monitor, no frame).
pub(super) fn set_full(h: HWND, on: bool) {
    let is_full = with(|v| v.full).unwrap_or(false);
    if on == is_full {
        return;
    }
    if on {
        with(|v| v.full = true);
        let saved = app_frame::enter_full(h);
        SAVED.with(|s| *s.borrow_mut() = Some(saved));
        with(|v| v.poke_bar());
    } else {
        with(|v| {
            v.full = false;
            v.bar_until = None;
            v.kill(T_BAR);
        });
        if let Some(saved) = SAVED.with(|s| s.borrow_mut().take()) {
            app_frame::leave_full(h, saved);
        }
    }
    with(|v| {
        v.layout_zoom();
        v.redraw();
    });
}

pub(super) fn mouse_xy(lp: LPARAM) -> (i32, i32) {
    ((lp.0 & 0xFFFF) as i16 as i32, ((lp.0 >> 16) & 0xFFFF) as i16 as i32)
}

pub(super) fn held(k: VIRTUAL_KEY) -> bool {
    // SAFETY: reads this thread's keyboard state.
    unsafe { GetKeyState(k.0 as i32) < 0 }
}

/// A timer of this window has run out.
fn timer(h: HWND, id: usize) {
    match id {
        T_SLIDE => {
            with(|v| v.step(true));
        }
        T_FADE => {
            with(|v| v.fade_tick());
        }
        T_ANIM => {
            with(|v| v.anim_tick());
        }
        T_BAR => {
            with(|v| {
                let over_bar = v.mouse.1 >= 0 && (v.mouse.1 as f32) < gfx::BAR * v.scale && !v.slideshow;
                if over_bar {
                    v.bar_until = Some(Instant::now() + std::time::Duration::from_millis(1500));
                } else if !v.bar_visible() {
                    v.bar_until = None;
                    v.kill(T_BAR);
                    v.redraw();
                }
            });
        }
        T_TOAST | T_TIP | T_LOAD => {
            // SAFETY: stops a timer of this window.
            let _ = unsafe { KillTimer(Some(h), id) };
            with(|v| v.redraw());
        }
        _ => {}
    }
}

unsafe extern "system" fn wnd_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // SAFETY (whole function): messages for a window owned by this thread.
    unsafe {
        match m {
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(h, &mut ps);
                with(|v| gfx::paint(v, dc));
                let _ = EndPaint(h, &ps);
                return LRESULT(0);
            }
            WM_ERASEBKGND => return LRESULT(1),
            WM_SIZE => {
                if wp.0 as u32 == SIZE_MINIMIZED {
                    with(|v| {
                        v.bmp = None;
                        v.edit_bmp = None;
                        v.cur = None;
                        v.cache.clear();
                        v.cache.shrink_to_fit();
                        v.edit_filter_bmps.clear();
                        v.edit_filter_bmps.shrink_to_fit();
                        v.thumb_bmps.clear();
                        v.thumb_bmps.shrink_to_fit();
                        v.thumb_lru.clear();
                        v.thumb_lru.shrink_to_fit();
                        v.gallery_thumbs_requested.clear();
                        v.gfx.lost();
                        v.hide_timers();
                    });
                    crate::log::trim_heaps();
                    windows::Win32::System::Com::CoFreeUnusedLibraries();
                    return LRESULT(0);
                }
                let (w, ht) = ((lp.0 & 0xFFFF) as u32, ((lp.0 >> 16) & 0xFFFF) as u32);
                with(|v| {
                    v.gfx.resize(w, ht);
                    if !v.gallery_mode && v.cur.is_none() && !v.list.is_empty() {
                        let idx = v.idx;
                        v.go(idx);
                    }
                    v.layout_zoom();
                    v.show_timers();
                    v.redraw();
                });
            }
            WM_DPICHANGED => {
                let dpi = (wp.0 & 0xFFFF) as f32;
                with(|v| v.scale = dpi.max(96.0) / 96.0);
                let r = &*(lp.0 as *const RECT);
                let _ = SetWindowPos(h, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
                return LRESULT(0);
            }
            WM_GETMINMAXINFO => {
                let mi = &mut *(lp.0 as *mut MINMAXINFO);
                let s = GetDpiForWindow(h).max(96) as i32;
                mi.ptMinTrackSize = POINT { x: 500 * s / 96, y: 360 * s / 96 };
                return LRESULT(0);
            }
            x if x == WM_DECODED => {
                if let Some(d) = super::img::DECODED.take(h, lp) {
                    with(|v| v.decoded(d));
                }
                return LRESULT(0);
            }
            x if x == WM_GALLERY_SCANNED => {
                if let Some(items) = super::img::SCANNED.take(h, lp) {
                    with(|v| v.set_gallery_items(items));
                }
                return LRESULT(0);
            }
            WM_MOUSEMOVE => {
                let (x, y) = mouse_xy(lp);
                mouse::moved(h, x, y);
            }
            WM_MOUSELEAVE => {
                with(|v| {
                    v.mouse = (-1, -1);
                    v.hot = None;
                    v.tip = None;
                    v.redraw();
                });
            }
            WM_LBUTTONDOWN => {
                let (x, y) = mouse_xy(lp);
                mouse::pressed(h, x, y);
            }
            WM_LBUTTONUP => {
                let (x, y) = mouse_xy(lp);
                mouse::released(h, x, y);
            }
            WM_LBUTTONDBLCLK => {
                let (x, y) = mouse_xy(lp);
                mouse::doubled(x, y);
            }
            WM_RBUTTONUP => {
                let (x, y) = mouse_xy(lp);
                mouse::right(h, x, y);
                return LRESULT(0);
            }
            WM_CONTEXTMENU => {
                // Shift+F10 / menu key: open at the picture center.
                if lp.0 == -1 {
                    if let Some(a) = with(|v| v.area()) {
                        let mut pt = POINT { x: ((a.left + a.right) / 2.0) as i32, y: ((a.top + a.bottom) / 2.0) as i32 };
                        let _ = ClientToScreen(h, &mut pt);
                        menus::menu(h, pt, false);
                    }
                }
                return LRESULT(0);
            }
            WM_MOUSEWHEEL => {
                let delta = ((wp.0 >> 16) & 0xFFFF) as i16 as f32;
                let (x, y) = mouse_xy(lp);
                mouse::wheel(h, delta, POINT { x, y });
                return LRESULT(0);
            }
            WM_XBUTTONUP => {
                let back = ((wp.0 >> 16) & 0xFFFF) as u16 == 1;
                command(h, if back { C_PREV } else { C_NEXT }, None);
                return LRESULT(1);
            }
            WM_SETCURSOR => {
                if (lp.0 & 0xFFFF) as u32 == HTCLIENT {
                    if let Some(c) = mouse::cursor() {
                        SetCursor(c.and_then(|id| LoadCursorW(None, id).ok()));
                        return LRESULT(1);
                    }
                }
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                if keys::down(h, VIRTUAL_KEY(wp.0 as u16), m == WM_SYSKEYDOWN) {
                    return LRESULT(0);
                }
            }
            WM_KEYUP => {
                if VIRTUAL_KEY(wp.0 as u16) == VK_OEM_5 {
                    with(|v| {
                        if v.edit_compare_orig {
                            v.edit_compare_orig = false;
                            v.redraw();
                        }
                    });
                    return LRESULT(0);
                }
            }
            WM_SYSCHAR if wp.0 == 13 => return LRESULT(0),
            WM_TIMER => {
                timer(h, wp.0);
                return LRESULT(0);
            }
            WM_DROPFILES => {
                let drop = HDROP(wp.0 as *mut _);
                let mut buf = [0u16; 1024];
                let n = DragQueryFileW(drop, 0, Some(&mut buf)) as usize;
                DragFinish(drop);
                if n > 0 {
                    let p = String::from_utf16_lossy(&buf[..n.min(buf.len())]);
                    with(|v| v.open(&p));
                }
                return LRESULT(0);
            }
            WM_SYSCOLORCHANGE => retheme(h),
            WM_SETTINGCHANGE => {
                let s = if lp.0 != 0 { PCWSTR(lp.0 as *const u16).to_string().unwrap_or_default() } else { String::new() };
                if s == "ImmersiveColorSet" {
                    retheme(h);
                }
            }
            WM_CLOSE => {
                save_window(h);
                let _ = DestroyWindow(h);
                return LRESULT(0);
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                return LRESULT(0);
            }
            _ => {
                if m == settings_msg() {
                    retheme(h);
                    return LRESULT(0);
                }
            }
        }
        DefWindowProcW(h, m, wp, lp)
    }
}

fn settings_msg() -> u32 {
    thread_local! { static ID: u32 = app_frame::settings_msg(); }
    ID.with(|x| *x)
}

pub fn run() -> i32 {
    let arg = std::env::args().skip(1).find(|a| !a.starts_with('-') && !a.starts_with('/') || std::path::Path::new(a).exists());
    // SAFETY: standard Win32 process and window initialization on the UI thread.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = OleInitialize(None);
        let Ok(hinst) = GetModuleHandleW(None) else { return 1 };
        let (big, small) = crate::app_frame::load_app_icons();
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinst.into(),
            hIcon: big,
            hIconSm: small,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: CLASS,
            ..Default::default()
        };
        RegisterClassExW(&wc);
        let Some(gfx) = gfx::Gfx::new() else { return 1 };
        let Ok(h) = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            CLASS,
            w!("Photos"),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            None,
            None,
            Some(hinst.into()),
            None,
        ) else {
            return 1;
        };
        let scale = GetDpiForWindow(h).max(96) as f32 / 96.0;
        let dark = want_dark();
        apply_frame(h, dark, true);
        menu_theme(dark);
        VIEW.with(|v| *v.borrow_mut() = Some(View::new(h, scale, dark, gfx)));
        DragAcceptFiles(h, true);
        aether_shell_core::guide::on(h, "photos");
        if !restore_window(h) {
            let (ww, wh) = ((1100.0 * scale) as i32, (740.0 * scale) as i32);
            let mut work = RECT::default();
            let _ = SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut work as *mut RECT as _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
            let x = work.left + ((work.right - work.left) - ww).max(0) / 2;
            let y = work.top + ((work.bottom - work.top) - wh).max(0) / 2;
            let _ = SetWindowPos(h, None, x, y, ww, wh, SWP_NOZORDER);
            app_frame::show_first(h);
        }
        if let Some(p) = arg {
            with(|v| v.open(&p));
        } else {
            with(|v| v.enter_gallery());
        }
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        VIEW.with(|v| v.borrow_mut().take());
        let _ = DestroyIcon(big);
        let _ = DestroyIcon(small);
        0
    }
}

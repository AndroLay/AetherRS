//! Window procedure: our own frame (no system title bar), hit testing, and passing messages to `App`.

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, ScreenToClient, PAINTSTRUCT};
use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VIRTUAL_KEY, VK_CONTROL, VK_F6, VK_TAB,
};
use windows::Win32::UI::WindowsAndMessaging::*;

use aether_core::walk;
use crate::notepad::app::{App, Drag, Next, CARET_MS, TIMER_AUTOSAVE, TIMER_CARET, TIMER_PREVIEW, TIMER_TAB_ANIM};
use crate::notepad::flow::{self, with};
use crate::notepad::gfx::{hit_at, px, Hit};
use crate::notepad::win::{self, xy};

const WM_DPICHANGED_: u32 = 0x02E0;
const WM_MOUSELEAVE_: u32 = 0x02A3;
const HT_CLIENT: LRESULT = LRESULT(1);
const HT_CAPTION: LRESULT = LRESULT(2);

fn lo(v: usize) -> u32 {
    (v & 0xFFFF) as u32
}

unsafe fn cursor_client(hwnd: HWND) -> (i32, i32) {
    let mut pt = POINT { x: 0, y: 0 };
    let _ = GetCursorPos(&mut pt);
    let _ = ScreenToClient(hwnd, &mut pt);
    (pt.x, pt.y)
}

pub unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_NCCREATE => {
            let cs = lp.0 as *const CREATESTRUCTW;
            let app = (*cs).lpCreateParams as *mut App;
            if !app.is_null() {
                (*app).hwnd = hwnd;
                (*app).dpi = GetDpiForWindow(hwnd).max(96);
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, app as isize);
                super::register_window(hwnd);
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_NCDESTROY => {
            let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut App;
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            if !p.is_null() {
                drop(Box::from_raw(p));
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_NCCALCSIZE if wp.0 != 0 => {
            // The whole window is client area. When maximized, the frame outside the screen is cut off.
            if IsZoomed(hwnd).as_bool() {
                let p = lp.0 as *mut NCCALCSIZE_PARAMS;
                let dpi = GetDpiForWindow(hwnd);
                let f = GetSystemMetricsForDpi(SM_CXFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi);
                let r = &mut (*p).rgrc[0];
                r.left += f;
                r.top += f;
                r.right -= f;
                r.bottom -= f;
            }
            LRESULT(0)
        }
        WM_NCHITTEST => {
            let (sx, sy) = xy(lp.0);
            let mut pt = POINT { x: sx, y: sy };
            let _ = ScreenToClient(hwnd, &mut pt);
            let (x, y) = (pt.x, pt.y);
            let Some((hit, title, dpi)) = with(hwnd, |a| (hit_at(&a.hits, x, y), a.geo.title, a.dpi)) else {
                return DefWindowProcW(hwnd, msg, wp, lp);
            };
            if !IsZoomed(hwnd).as_bool() {
                let (w, h) = win::client_size(hwnd);
                let b = px(dpi, 6);
                let (l, r, t, bo) = (x < b, x >= w - b, y < b, y >= h - b);
                let ht = match (l, r, t, bo) {
                    (true, _, true, _) => HTTOPLEFT,
                    (_, true, true, _) => HTTOPRIGHT,
                    (true, _, _, true) => HTBOTTOMLEFT,
                    (_, true, _, true) => HTBOTTOMRIGHT,
                    (true, ..) => HTLEFT,
                    (_, true, ..) => HTRIGHT,
                    (_, _, true, _) => HTTOP,
                    (.., true) => HTBOTTOM,
                    _ => 0,
                };
                if ht != 0 {
                    return LRESULT(ht as isize);
                }
            }
            if hit == Some(Hit::Max) {
                return LRESULT(HTMAXBUTTON as isize);
            }
            if title.has(x, y) && matches!(hit, None | Some(Hit::Caption)) {
                HT_CAPTION
            } else {
                HT_CLIENT
            }
        }
        WM_NCMOUSEMOVE => {
            let want = (wp.0 as u32 == HTMAXBUTTON).then_some(Hit::Max);
            with(hwnd, |a| {
                if a.hover != want {
                    a.hover = want;
                    a.inval_rect(a.geo.title);
                }
            });
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_NCMOUSELEAVE => {
            with(hwnd, |a| {
                if a.hover == Some(Hit::Max) {
                    a.hover = None;
                    a.inval_rect(a.geo.title);
                }
            });
            LRESULT(0)
        }
        WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK if wp.0 as u32 == HTMAXBUTTON => LRESULT(0),
        WM_NCLBUTTONUP if wp.0 as u32 == HTMAXBUTTON => {
            let sc = if IsZoomed(hwnd).as_bool() { 0xF120usize } else { 0xF030usize };
            let _ = SendMessageW(hwnd, WM_SYSCOMMAND, Some(WPARAM(sc)), Some(LPARAM(0)));
            LRESULT(0)
        }
        WM_SETCURSOR if lo(lp.0 as usize) == HT_CLIENT.0 as u32 => {
            let (x, y) = cursor_client(hwnd);
            let id = with(hwnd, |a| {
                if a.drag == Drag::Divider {
                    return IDC_SIZEWE;
                }
                if matches!(a.drag, Drag::VScroll | Drag::PScroll) {
                    return IDC_ARROW;
                }
                match hit_at(&a.hits, x, y) {
                    Some(Hit::Divider) => IDC_SIZEWE,
                    Some(Hit::Editor | Hit::Find(6) | Hit::Find(7)) => IDC_IBEAM,
                    Some(Hit::Ctl(crate::notepad::settings::CTL_PAD)) => IDC_HAND,
                    _ => IDC_ARROW,
                }
            })
            .unwrap_or(IDC_ARROW);
            SetCursor(LoadCursorW(None, id).ok());
            LRESULT(1)
        }
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let dc = BeginPaint(hwnd, &mut ps);
            with(hwnd, |a| a.paint(dc));
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_SIZE => {
            if wp.0 == SIZE_MINIMIZED as usize {
                let _ = KillTimer(Some(hwnd), TIMER_CARET);
            } else if GetForegroundWindow() == hwnd {
                SetTimer(Some(hwnd), TIMER_CARET, CARET_MS, None);
            }
            with(hwnd, |a| {
                a.relayout();
                a.inval();
            });
            LRESULT(0)
        }
        WM_GETMINMAXINFO => {
            let mm = lp.0 as *mut MINMAXINFO;
            let dpi = GetDpiForWindow(hwnd).max(96);
            (*mm).ptMinTrackSize = POINT { x: px(dpi, 480), y: px(dpi, 320) };
            LRESULT(0)
        }
        WM_ACTIVATE => {
            if lo(wp.0) == 0 {
                // Stop caret blink timer while unfocused/backgrounded so idle CPU stays at 0.0%.
                let _ = KillTimer(Some(hwnd), TIMER_CARET);
                with(hwnd, |a| {
                    a.caret_on = false;
                    a.autosave();
                    a.close_overlay();
                    if a.editing() {
                        a.inval_rect(a.geo.editor);
                    }
                });
            } else {
                if !IsIconic(hwnd).as_bool() {
                    SetTimer(Some(hwnd), TIMER_CARET, CARET_MS, None);
                }
                with(hwnd, |a| {
                    a.caret_on = true;
                    a.reload();
                    a.look_at_files();
                    if a.editing() {
                        a.inval_rect(a.geo.editor);
                    }
                });
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_MOUSEMOVE => {
            let (x, y) = xy(lp.0);
            let res = with(hwnd, |a| {
                let next = a.motion(x, y);
                let track = !std::mem::replace(&mut a.tracking, true);
                (next, track)
            });
            if let Some((next, track)) = res {
                if track {
                    let mut t = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    let _ = TrackMouseEvent(&mut t);
                }
                if !matches!(next, Next::None) {
                    flow::run(hwnd, next);
                }
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE_ => {
            with(hwnd, |a| a.leave());
            LRESULT(0)
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            let (x, y) = xy(lp.0);
            let n = with(hwnd, |a| a.click_down(x, y, msg == WM_LBUTTONDBLCLK)).unwrap_or(Next::None);
            flow::run(hwnd, n);
            LRESULT(0)
        }
        WM_MBUTTONDOWN => {
            let (x, y) = xy(lp.0);
            let n = with(hwnd, |a| a.middle_click(x, y)).unwrap_or(Next::None);
            flow::run(hwnd, n);
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (x, y) = xy(lp.0);
            let n = with(hwnd, |a| a.click_up(x, y)).unwrap_or(Next::None);
            flow::run(hwnd, n);
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            with(hwnd, |a| {
                let was = std::mem::replace(&mut a.drag, Drag::None);
                a.tab_drag = None;
                if matches!(was, Drag::VScroll | Drag::PScroll | Drag::Tab) {
                    a.inval();
                }
            });
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let (sx, sy) = xy(lp.0);
            let mut pt = POINT { x: sx, y: sy };
            let _ = ScreenToClient(hwnd, &mut pt);
            let delta = ((wp.0 >> 16) & 0xFFFF) as u16 as i16 as i32;
            let ctrl = wp.0 & 0x0008 != 0; // MK_CONTROL
            let shift = wp.0 & 0x0004 != 0; // MK_SHIFT
            with(hwnd, |a| a.wheel(pt.x, pt.y, delta, ctrl, shift));
            LRESULT(0)
        }
        WM_MOUSEHWHEEL => {
            let (sx, sy) = xy(lp.0);
            let mut pt = POINT { x: sx, y: sy };
            let _ = ScreenToClient(hwnd, &mut pt);
            let delta = ((wp.0 >> 16) & 0xFFFF) as u16 as i16 as i32;
            with(hwnd, |a| a.hwheel(pt.x, pt.y, delta));
            LRESULT(0)
        }
        WM_KEYDOWN if VIRTUAL_KEY(wp.0 as u16) == VK_F6 => {
            walk::start(hwnd);
            LRESULT(0)
        }
        WM_KEYDOWN => {
            if VIRTUAL_KEY(wp.0 as u16) == VK_TAB && GetKeyState(i32::from(VK_CONTROL.0)) >= 0 {
                if walk::walking(hwnd) || with(hwnd, |a| a.wants_tab()) != Some(true) {
                    return LRESULT(0); // the frame goes on
                }
                walk::took();
            }
            let n = with(hwnd, |a| a.key(wp.0 as u32)).unwrap_or(Next::None);
            flow::run(hwnd, n);
            LRESULT(0)
        }
        WM_CHAR => {
            let n = with(hwnd, |a| a.chr(wp.0 as u16)).unwrap_or(Next::None);
            flow::run(hwnd, n);
            LRESULT(0)
        }
        WM_TIMER => {
            match wp.0 {
                TIMER_CARET => {
                    with(hwnd, |a| {
                        a.caret_on = !a.caret_on;
                        if a.find.open && a.pill_focus {
                            a.inval();
                        } else if a.editing() {
                            a.inval_rect(a.geo.editor);
                        }
                    });
                }
                TIMER_AUTOSAVE => {
                    let _ = KillTimer(Some(hwnd), TIMER_AUTOSAVE);
                    with(hwnd, |a| a.autosave());
                    flow::sync(hwnd);
                }
                TIMER_PREVIEW => {
                    // The preview layout that was put off (large document) runs now.
                    let _ = KillTimer(Some(hwnd), TIMER_PREVIEW);
                    with(hwnd, |a| a.inval());
                }
                TIMER_TAB_ANIM => {
                    with(hwnd, |a| a.tick_tab_anim());
                }
                _ => {}
            }
            LRESULT(0)
        }
        super::MSG_AGENT => {
            aether_shell_core::links::agent_link::run(hwnd, lp, |q| {
                with(hwnd, |a| a.agent(q)).unwrap_or_else(|| Err("Notepad is busy".to_string()))
            });
            flow::sync(hwnd);
            LRESULT(0)
        }
        // Windows is shutting down: notes and unsaved changes go to the data folder.
        WM_QUERYENDSESSION => {
            with(hwnd, |a| a.persist_all());
            LRESULT(1)
        }
        WM_COPYDATA => {
            if aether_shell_core::links::agent_link::take(hwnd, wp, lp, super::MSG_AGENT) {
                return LRESULT(1);
            }
            if let Some(p) = aether_core::copydata::text(lp, 1).filter(|p| !p.is_empty()) {
                flow::run(hwnd, Next::Open(p.into()));
            }
            if IsIconic(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            }
            let _ = SetForegroundWindow(hwnd);
            LRESULT(1)
        }
        WM_DROPFILES => {
            // Files dropped on the window: each one opens in a tab.
            for p in win::drop_paths(wp.0) {
                flow::run(hwnd, Next::Open(p));
            }
            LRESULT(0)
        }
        WM_DPICHANGED_ => {
            with(hwnd, |a| a.set_dpi(lo(wp.0)));
            let r = &*(lp.0 as *const RECT);
            let _ = SetWindowPos(
                hwnd,
                None,
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            LRESULT(0)
        }
        WM_CLOSE => {
            flow::on_close(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            let _ = KillTimer(Some(hwnd), TIMER_CARET);
            let _ = KillTimer(Some(hwnd), TIMER_AUTOSAVE);
            let _ = KillTimer(Some(hwnd), TIMER_PREVIEW);
            let _ = KillTimer(Some(hwnd), TIMER_TAB_ANIM);
            if super::unregister_window(hwnd) == 0 {
                PostQuitMessage(0);
            }
            LRESULT(0)
        }
        _ => {
            if msg == super::settings_message() || msg == WM_SYSCOLORCHANGE {
                crate::lang::start();
                with(hwnd, |a| a.restyle_auto());
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
    }
}

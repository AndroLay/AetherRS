//! Window procedure: our own frame (no system title bar), hit testing, and passing messages to `App`.
#![allow(dead_code)]

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{BeginPaint, EndPaint, ScreenToClient, PAINTSTRUCT};
use windows_sys::Win32::System::DataExchange::COPYDATASTRUCT;
use windows_sys::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use crate::notepad::app::{App, Drag, Next, CARET_MS, TIMER_AUTOSAVE, TIMER_CARET, TIMER_PREVIEW};
use crate::notepad::flow::{self, with};
use crate::notepad::gfx::{hit_at, px, Hit};
use crate::notepad::win::{self, xy};

const WM_DPICHANGED_: u32 = 0x02E0;
const WM_MOUSELEAVE_: u32 = 0x02A3;
const HT_CLIENT: LRESULT = 1;
const HT_CAPTION: LRESULT = 2;

fn lo(v: usize) -> u32 {
    (v & 0xFFFF) as u32
}

unsafe fn cursor_client(hwnd: HWND) -> (i32, i32) {
    let mut pt = POINT { x: 0, y: 0 };
    GetCursorPos(&mut pt);
    ScreenToClient(hwnd, &mut pt);
    (pt.x, pt.y)
}

pub unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_NCCREATE => {
            let cs = lp as *const CREATESTRUCTW;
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
        WM_NCCALCSIZE if wp != 0 => {
            // The whole window is client area. When maximized, the frame outside the screen is cut off.
            if IsZoomed(hwnd) != 0 {
                let p = lp as *mut NCCALCSIZE_PARAMS;
                let dpi = GetDpiForWindow(hwnd);
                let f = GetSystemMetricsForDpi(SM_CXFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi);
                let r = &mut (*p).rgrc[0];
                r.left += f;
                r.top += f;
                r.right -= f;
                r.bottom -= f;
            }
            0
        }
        WM_NCHITTEST => {
            let (sx, sy) = xy(lp);
            let mut pt = POINT { x: sx, y: sy };
            ScreenToClient(hwnd, &mut pt);
            let (x, y) = (pt.x, pt.y);
            let Some((hit, title, dpi)) = with(hwnd, |a| (hit_at(&a.hits, x, y), a.geo.title, a.dpi)) else {
                return DefWindowProcW(hwnd, msg, wp, lp);
            };
            if IsZoomed(hwnd) == 0 {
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
                    return ht as LRESULT;
                }
            }
            if title.has(x, y) && matches!(hit, None | Some(Hit::Caption)) {
                HT_CAPTION
            } else {
                HT_CLIENT
            }
        }
        WM_SETCURSOR if lo(lp as usize) == HT_CLIENT as u32 => {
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
            SetCursor(LoadCursorW(std::ptr::null_mut(), id));
            1
        }
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let dc = BeginPaint(hwnd, &mut ps);
            with(hwnd, |a| a.paint(dc));
            EndPaint(hwnd, &ps);
            0
        }
        WM_ERASEBKGND => 1,
        WM_SIZE => {
            if wp == SIZE_MINIMIZED as usize {
                KillTimer(hwnd, TIMER_CARET);
            } else if GetForegroundWindow() == hwnd {
                SetTimer(hwnd, TIMER_CARET, CARET_MS, None);
            }
            with(hwnd, |a| {
                a.relayout();
                a.inval();
            });
            0
        }
        WM_GETMINMAXINFO => {
            let mm = lp as *mut MINMAXINFO;
            let dpi = GetDpiForWindow(hwnd).max(96);
            (*mm).ptMinTrackSize = POINT { x: px(dpi, 480), y: px(dpi, 320) };
            0
        }
        WM_ACTIVATE => {
            if lo(wp) == 0 {
                // Stop caret blink timer while unfocused/backgrounded so idle CPU stays at 0.0%.
                KillTimer(hwnd, TIMER_CARET);
                with(hwnd, |a| {
                    a.caret_on = false;
                    a.autosave();
                    a.close_overlay();
                    if a.editing() {
                        a.inval_rect(a.geo.editor);
                    }
                });
            } else {
                if IsIconic(hwnd) == 0 {
                    SetTimer(hwnd, TIMER_CARET, CARET_MS, None);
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
            let (x, y) = xy(lp);
            let track = with(hwnd, |a| {
                a.motion(x, y);
                !std::mem::replace(&mut a.tracking, true)
            });
            if track == Some(true) {
                let mut t = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                TrackMouseEvent(&mut t);
            }
            0
        }
        WM_MOUSELEAVE_ => {
            with(hwnd, |a| a.leave());
            0
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            let (x, y) = xy(lp);
            let n = with(hwnd, |a| a.click_down(x, y, msg == WM_LBUTTONDBLCLK)).unwrap_or(Next::None);
            flow::run(hwnd, n);
            0
        }
        WM_LBUTTONUP => {
            let (x, y) = xy(lp);
            let n = with(hwnd, |a| a.click_up(x, y)).unwrap_or(Next::None);
            flow::run(hwnd, n);
            0
        }
        WM_CAPTURECHANGED => {
            with(hwnd, |a| {
                let was = std::mem::replace(&mut a.drag, Drag::None);
                if matches!(was, Drag::VScroll | Drag::PScroll) {
                    a.inval();
                }
            });
            0
        }
        WM_MOUSEWHEEL => {
            let (sx, sy) = xy(lp);
            let mut pt = POINT { x: sx, y: sy };
            ScreenToClient(hwnd, &mut pt);
            let delta = ((wp >> 16) & 0xFFFF) as u16 as i16 as i32;
            let ctrl = wp & 0x0008 != 0; // MK_CONTROL
            let shift = wp & 0x0004 != 0; // MK_SHIFT
            with(hwnd, |a| a.wheel(pt.x, pt.y, delta, ctrl, shift));
            0
        }
        WM_MOUSEHWHEEL => {
            let (sx, sy) = xy(lp);
            let mut pt = POINT { x: sx, y: sy };
            ScreenToClient(hwnd, &mut pt);
            let delta = ((wp >> 16) & 0xFFFF) as u16 as i16 as i32;
            with(hwnd, |a| a.hwheel(pt.x, pt.y, delta));
            0
        }
        WM_KEYDOWN => {
            let n = with(hwnd, |a| a.key(wp as u32)).unwrap_or(Next::None);
            flow::run(hwnd, n);
            0
        }
        WM_CHAR => {
            let n = with(hwnd, |a| a.chr(wp as u16)).unwrap_or(Next::None);
            flow::run(hwnd, n);
            0
        }
        WM_TIMER => {
            match wp {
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
                    KillTimer(hwnd, TIMER_AUTOSAVE);
                    with(hwnd, |a| a.autosave());
                    flow::sync(hwnd);
                }
                TIMER_PREVIEW => {
                    // The preview layout that was put off (large document) runs now.
                    KillTimer(hwnd, TIMER_PREVIEW);
                    with(hwnd, |a| a.inval());
                }
                _ => {}
            }
            0
        }
        super::MSG_AGENT => {
            crate::agent::link::run(windows::Win32::Foundation::LPARAM(lp), |q| {
                with(hwnd, |a| a.agent(q)).unwrap_or_else(|| Err("Notepad is busy".to_string()))
            });
            flow::sync(hwnd);
            0
        }
        // Windows is shutting down: notes and unsaved changes go to the data folder.
        WM_QUERYENDSESSION => {
            with(hwnd, |a| a.persist_all());
            1
        }
        WM_COPYDATA => {
            let (h, w, l) = (
                windows::Win32::Foundation::HWND(hwnd as *mut _),
                windows::Win32::Foundation::WPARAM(wp),
                windows::Win32::Foundation::LPARAM(lp),
            );
            if crate::agent::link::take(h, w, l, super::MSG_AGENT) {
                return 1;
            }
            let cds = &*(lp as *const COPYDATASTRUCT);
            if cds.dwData == 1 && !cds.lpData.is_null() {
                let s = std::slice::from_raw_parts(cds.lpData as *const u16, cds.cbData as usize / 2);
                let p = std::path::PathBuf::from(String::from_utf16_lossy(s));
                flow::run(hwnd, Next::Open(p));
            }
            if IsIconic(hwnd) != 0 {
                ShowWindow(hwnd, SW_RESTORE);
            }
            SetForegroundWindow(hwnd);
            1
        }
        WM_DROPFILES => {
            // Files dropped on the window: each one opens in a tab.
            for p in win::drop_paths(wp) {
                flow::run(hwnd, Next::Open(p));
            }
            0
        }
        WM_DPICHANGED_ => {
            with(hwnd, |a| a.set_dpi(lo(wp)));
            let r = &*(lp as *const RECT);
            SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            0
        }
        WM_CLOSE => {
            flow::on_close(hwnd);
            0
        }
        WM_DESTROY => {
            KillTimer(hwnd, TIMER_CARET);
            KillTimer(hwnd, TIMER_AUTOSAVE);
            KillTimer(hwnd, TIMER_PREVIEW);
            if super::unregister_window(hwnd) == 0 {
                PostQuitMessage(0);
            }
            0
        }
        _ => {
            if msg == super::settings_message() {
                crate::lang::start();
                with(hwnd, |a| a.restyle_auto());
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
    }
}

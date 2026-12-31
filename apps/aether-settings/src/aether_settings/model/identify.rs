//! Shows on every screen the number it has in the lists of Settings, for a few seconds.

use std::sync::atomic::{AtomicBool, Ordering};

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

const SHOWN_MS: u32 = 3000;
const BACK: COLORREF = COLORREF(0x0020_1C1A);
const INK: COLORREF = COLORREF(0x00FF_FFFF);

static SHOWING: AtomicBool = AtomicBool::new(false);

/// Does nothing while the numbers are still there.
pub(super) fn show() {
    if SHOWING.swap(true, Ordering::AcqRel) {
        return;
    }
    let started = std::thread::Builder::new().name("screen numbers".into()).spawn(|| {
        run();
        SHOWING.store(false, Ordering::Release);
    });
    if started.is_err() {
        SHOWING.store(false, Ordering::Release);
    }
}

fn run() {
    let class = w!("AetherRSScreenNumber");
    // SAFETY: the windows belong to this thread and end with it; the texts are constants.
    unsafe {
        let wc = WNDCLASSW { lpfnWndProc: Some(on_message), lpszClassName: class, ..Default::default() };
        RegisterClassW(&wc); // the second time it is there already
        let mut windows = Vec::new();
        for (i, s) in aether_core::screens::all().iter().enumerate() {
            let (width, height) = (s.monitor.right - s.monitor.left, s.monitor.bottom - s.monitor.top);
            let side = width.min(height) / 4;
            let style = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_LAYERED;
            let (x, y) = (s.monitor.left + (width - side) / 2, s.monitor.top + (height - side) / 2);
            let Ok(h) = CreateWindowExW(style, class, w!(""), WS_POPUP, x, y, side, side, None, None, None, None) else { continue };
            SetWindowLongPtrW(h, GWLP_USERDATA, i as isize + 1);
            let round = DWMWCP_ROUND;
            let _ = DwmSetWindowAttribute(h, DWMWA_WINDOW_CORNER_PREFERENCE, (&raw const round).cast(), size_of_val(&round) as u32);
            let _ = SetLayeredWindowAttributes(h, COLORREF(0), 235, LWA_ALPHA);
            let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
            windows.push(h);
        }
        if windows.is_empty() || SetTimer(None, 0, SHOWN_MS, None) == 0 {
            return;
        }
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            if m.message == WM_TIMER && m.hwnd.0.is_null() {
                break;
            }
            DispatchMessageW(&m);
        }
        for h in windows {
            let _ = DestroyWindow(h);
        }
    }
}

unsafe extern "system" fn on_message(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg != WM_PAINT {
        // SAFETY: passed on as it came.
        return unsafe { DefWindowProcW(h, msg, wp, lp) };
    }
    // SAFETY: painting in our own window; brush and font are freed after use.
    unsafe {
        let (mut ps, mut r) = (PAINTSTRUCT::default(), RECT::default());
        let dc = BeginPaint(h, &mut ps);
        let _ = GetClientRect(h, &mut r);
        let back = CreateSolidBrush(BACK);
        FillRect(dc, &r, back);
        let _ = DeleteObject(back.into());
        let size = -(r.bottom * 6 / 10);
        let font = CreateFontW(size, 0, 0, 0, 600, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, 0, w!("Segoe UI"));
        let before = SelectObject(dc, font.into());
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, INK);
        let mut number: Vec<u16> = GetWindowLongPtrW(h, GWLP_USERDATA).to_string().encode_utf16().collect();
        DrawTextW(dc, &mut number, &mut r, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
        SelectObject(dc, before);
        let _ = DeleteObject(font.into());
        let _ = EndPaint(h, &ps);
    }
    LRESULT(0)
}

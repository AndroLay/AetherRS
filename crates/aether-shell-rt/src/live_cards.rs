//! What small windows with live pictures of other windows have in common: the preview over the taskbar and the choice of
//! a window for an empty place.

use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;
use windows::Win32::Graphics::Dwm::{
    DWMWA_WINDOW_CORNER_PREFERENCE, DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY, DWM_TNP_RECTDESTINATION, DWM_TNP_SOURCECLIENTAREAONLY,
    DWM_TNP_VISIBLE, DwmQueryThumbnailSourceSize, DwmRegisterThumbnail, DwmSetWindowAttribute, DwmUnregisterThumbnail, DwmUpdateThumbnailProperties,
};
use crate::drawing::{MEMDC, RT, create_target, ensure_mem};
use crate::mica::{mica_begin, surface};
use crate::prelude::*;
use crate::theme::PALETTE;

/// Answers `WM_PAINT`: the background of a panel, and on it what `draw` draws.
pub fn paint(h: HWND, draw: impl FnOnce()) {
    let mut ps = PAINTSTRUCT::default();
    let (mut rc, mut wr) = (RECT::default(), RECT::default());
    // SAFETY: our own window; the outputs are ours.
    let dc = unsafe {
        let dc = BeginPaint(h, &mut ps);
        let _ = GetClientRect(h, &mut rc);
        let _ = GetWindowRect(h, &mut wr);
        dc
    };
    let (w, ht) = ((rc.right - rc.left).max(1), (rc.bottom - rc.top).max(1));
    ensure_mem(w, ht);
    let area = RECT { left: 0, top: 0, right: w, bottom: ht };
    let rt = RT.borrow().clone();
    // SAFETY: the memory picture is as large as the window; every BeginDraw has its EndDraw.
    unsafe {
        if let Some(rt) = rt.filter(|rt| rt.BindDC(MEMDC.get(), &area).is_ok()) {
            let panel: D2D1_COLOR_F = PALETTE.borrow().panel;
            rt.BeginDraw();
            rt.Clear(Some(&panel));
            mica_begin(h, &wr);
            surface(0.0, 0.0, w as f32, ht as f32, 0.0, panel);
            draw();
            if rt.EndDraw(None, None).is_err_and(|e| e.code() == D2DERR_RECREATE_TARGET) {
                create_target();
            }
            let _ = BitBlt(dc, 0, 0, w, ht, Some(MEMDC.get()), 0, 0, SRCCOPY);
        }
        let _ = EndPaint(h, &ps);
    }
}

/// The corners the user chose for windows.
pub fn round(h: HWND) {
    let pref = aether_core::corners::dwm();
    // SAFETY: a number of four bytes, as asked for.
    let _ = unsafe { DwmSetWindowAttribute(h, DWMWA_WINDOW_CORNER_PREFERENCE, (&raw const pref).cast(), size_of::<u32>() as u32) };
}

/// A live picture of `src` in the window `host`, as large as it fits in `area`: its number for `let_go` (0 = none), and
/// where it is.
pub fn picture(host: HWND, src: HWND, area: RECT) -> (isize, RECT) {
    // SAFETY: a window that is gone gives an error.
    let Ok(thumb) = (unsafe { DwmRegisterThumbnail(host, src) }) else { return (0, RECT::default()) };
    // SAFETY: the picture was just made.
    let size = unsafe { DwmQueryThumbnailSourceSize(thumb) }.unwrap_or(SIZE { cx: 16, cy: 9 });
    let (w, h) = ((area.right - area.left).max(1), (area.bottom - area.top).max(1));
    let (sw, sh) = (size.cx.max(1) as f32, size.cy.max(1) as f32);
    let scale = (w as f32 / sw).min(h as f32 / sh);
    let (dw, dh) = ((sw * scale).round() as i32, (sh * scale).round() as i32);
    let (l, t) = (area.left + ((w - dw) / 2).max(0), area.top + ((h - dh) / 2).max(0));
    let to = RECT { left: l, top: t, right: l + dw, bottom: t + dh };
    let props = DWM_THUMBNAIL_PROPERTIES {
        dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_OPACITY | DWM_TNP_SOURCECLIENTAREAONLY,
        rcDestination: to,
        rcSource: RECT::default(),
        opacity: 255,
        fVisible: BOOL(1),
        fSourceClientAreaOnly: BOOL(0),
    };
    // SAFETY: as above; the structure is complete.
    let _ = unsafe { DwmUpdateThumbnailProperties(thumb, &props) };
    (thumb, to)
}

/// Gives a picture back. Once for each.
pub fn let_go(thumb: isize) {
    if thumb != 0 {
        // SAFETY: it came from `picture`.
        let _ = unsafe { DwmUnregisterThumbnail(thumb) };
    }
}

/// The title of a window, "Window" without one.
pub fn title(h: HWND) -> String {
    let mut buf = [0u16; 128];
    // SAFETY: the output is ours.
    let n = unsafe { GetWindowTextW(h, &mut buf) }.max(0) as usize;
    let s = String::from_utf16_lossy(&buf[..n.min(buf.len())]).trim().to_string();
    if s.is_empty() { "Window".into() } else { s }
}

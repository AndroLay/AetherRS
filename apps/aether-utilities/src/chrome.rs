//! Unified AetherRS borderless Mica title strip & caption controls for `aether-utilities`.
//!
//! Shares the exact geometry and semantic hover colors from `aether_ui::caption`:
//! - Close (`×`): classic Windows red hover box (`#C42B1C`) with white glyph.
//! - Minimize (`—`): amber-orange (`#FEBC2E`) & Maximize/Restore (`□`/`❐`): emerald green (`#28C840`)
//!   over a classic translucent Windows hover highlight box.
//! - Preserves native Windows 11 rounded corners, resize borders, and Snap Layouts (`HTMAXBUTTON`).

use aether_ui::caption::{
    CaptionButton, CAPTION_BTN_W, CAPTION_STRIP_W, CAPTION_TITLE_H, CLOSE_HOVER_RGB,
    MAX_HOVER_RGB, MIN_HOVER_RGB,
};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, InvalidateRect, MonitorFromWindow, ScreenToClient, MONITORINFO,
    MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    TrackMouseEvent, TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT,
};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::canvas::{Canvas, Color, Font, Rect};

pub const TITLE_H: f32 = CAPTION_TITLE_H;
pub const STRIP_W: f32 = CAPTION_STRIP_W;

/// Trigger `WM_NCCALCSIZE` immediately after creating a `WS_OVERLAPPEDWINDOW` so borderless Mica applies on frame 1.
pub unsafe fn apply_borderless_frame(hwnd: HWND) {
    let _ = SetWindowPos(
        hwnd,
        None,
        0,
        0,
        0,
        0,
        SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
    );
}

/// Draw a modern v0.8.0 rounded glass card with a subtle specular top highlight rim.
pub fn draw_card(c: &Canvas, r: Rect, radius: f32, dark: bool, fill: Color, border: Color) {
    c.fill(r, radius, fill);
    c.stroke(r, radius, border, 1.0);
    let rim_a = if dark { 0.11 } else { 0.55 };
    let inset = radius.min(12.0);
    if r.right - r.left > inset * 2.0 + 4.0 {
        c.line(
            r.left + inset,
            r.top + 1.0,
            r.right - inset,
            r.top + 1.0,
            Color { r: 1.0, g: 1.0, b: 1.0, a: rim_a },
            1.0,
        );
    }
}

/// Unified non-client message handler for borderless Mica utility windows.
/// Handles `WM_NCCALCSIZE`, `WM_NCHITTEST`, `WM_NCMOUSEMOVE`, `WM_NCMOUSELEAVE`, and `WM_NCLBUTTONDOWN`
/// so resize borders, draggable title strip, and Windows 11 Snap Layouts (`HTMAXBUTTON`) work consistently.
pub unsafe fn handle_nc_msg(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    scale: f32,
    w: f32,
    h: f32,
    drag_left: f32,
    drag_right: f32,
    cap_hot: &mut Option<CaptionButton>,
) -> Option<LRESULT> {
    match msg {
        WM_NCCALCSIZE => Some(nc_calc_size(hwnd, wp, lp)),
        WM_NCHITTEST => Some(nc_hit_test(hwnd, lp, scale, w, h, drag_left, drag_right)),
        WM_NCMOUSEMOVE => {
            if wp.0 == HTMAXBUTTON as usize {
                if *cap_hot != Some(CaptionButton::Max) {
                    *cap_hot = Some(CaptionButton::Max);
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE | TME_NONCLIENT,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    let _ = TrackMouseEvent(&mut tme);
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            } else if *cap_hot == Some(CaptionButton::Max) {
                *cap_hot = None;
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            None
        }
        0x02A2 /* WM_NCMOUSELEAVE */ => {
            if *cap_hot == Some(CaptionButton::Max) {
                *cap_hot = None;
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            None
        }
        WM_NCLBUTTONDOWN => {
            if wp.0 == HTMAXBUTTON as usize {
                handle_caption(hwnd, CaptionButton::Max);
                return Some(LRESULT(0));
            }
            None
        }
        _ => None,
    }
}

/// Update `cap_hot` during client `WM_MOUSEMOVE`. Returns `true` if hover changed (caller should invalidate).
pub fn update_client_caption_hover(
    x: f32,
    y: f32,
    w: f32,
    cap_hot: &mut Option<CaptionButton>,
) -> bool {
    let next = hit_caption(x, y, w);
    if next != *cap_hot {
        *cap_hot = next;
        true
    } else {
        false
    }
}

/// Handle a client `WM_LBUTTONDOWN` over the caption strip. Returns `true` if consumed.
pub fn handle_client_caption_click(hwnd: HWND, x: f32, y: f32, w: f32) -> bool {
    if let Some(btn) = hit_caption(x, y, w) {
        handle_caption(hwnd, btn);
        true
    } else {
        false
    }
}

fn rgb(r: u8, g: u8, b: u8, a: f32) -> Color {
    Color { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a }
}

/// Remove the native Win32 titlebar while keeping rounded corners, shadow, and maximized monitor insets.
pub unsafe fn nc_calc_size(hwnd: HWND, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if wp.0 != 0 && lp.0 != 0 {
        let params = &mut *(lp.0 as *mut NCCALCSIZE_PARAMS);
        if IsZoomed(hwnd).as_bool() {
            let mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
            if GetMonitorInfoW(mon, &mut mi).as_bool() {
                params.rgrc[0] = mi.rcWork;
            }
        }
        return LRESULT(0);
    }
    DefWindowProcW(hwnd, WM_NCCALCSIZE, wp, lp)
}

/// Hit-test resize borders, `HTMAXBUTTON` (for Snap Layouts), and draggable title strip (`HTCAPTION`).
/// Pass `allow_caption_x` = right edge (in DIP) up to which dragging is allowed (e.g. `w - STRIP_W`),
/// or a tighter bound if interactive buttons sit inside the title strip.
pub unsafe fn nc_hit_test(
    hwnd: HWND,
    lp: LPARAM,
    scale: f32,
    w: f32,
    h: f32,
    drag_left: f32,
    drag_right: f32,
) -> LRESULT {
    let mut pt = POINT {
        x: (lp.0 & 0xFFFF) as i16 as i32,
        y: ((lp.0 >> 16) & 0xFFFF) as i16 as i32,
    };
    let _ = ScreenToClient(hwnd, &mut pt);
    let k = scale.max(0.5);
    let (x, y) = (pt.x as f32 / k, pt.y as f32 / k);

    if !IsZoomed(hwnd).as_bool() {
        let b = 6.0f32;
        let left = x < b;
        let right = x >= w - b;
        let top = y < b;
        let bot = y >= h - b;
        if top && left { return LRESULT(HTTOPLEFT as isize); }
        if top && right { return LRESULT(HTTOPRIGHT as isize); }
        if bot && left { return LRESULT(HTBOTTOMLEFT as isize); }
        if bot && right { return LRESULT(HTBOTTOMRIGHT as isize); }
        if left { return LRESULT(HTLEFT as isize); }
        if right { return LRESULT(HTRIGHT as isize); }
        if top { return LRESULT(HTTOP as isize); }
        if bot { return LRESULT(HTBOTTOM as isize); }
    }

    // Return HTMAXBUTTON over Maximize/Restore so Windows Snap Layouts hover preview works cleanly.
    if y >= 0.0 && y < TITLE_H {
        if hit_caption(x, y, w) == Some(CaptionButton::Max) {
            return LRESULT(HTMAXBUTTON as isize);
        }
        if x >= drag_left && x < drag_right.min(w - STRIP_W) {
            return LRESULT(HTCAPTION as isize);
        }
    }
    LRESULT(HTCLIENT as isize)
}

/// Hit-test the 3 top-right caption buttons in DIP coordinates.
pub fn hit_caption(x: f32, y: f32, w: f32) -> Option<CaptionButton> {
    if !(0.0..TITLE_H).contains(&y) {
        return None;
    }
    let min_l = w - STRIP_W;
    if x < min_l || x > w {
        return None;
    }
    let idx = ((x - min_l) / CAPTION_BTN_W).floor() as i32;
    match idx {
        0 => Some(CaptionButton::Min),
        1 => Some(CaptionButton::Max),
        _ => Some(CaptionButton::Close),
    }
}

/// Execute Minimize, Maximize/Restore, or Close for a caption button click.
pub fn handle_caption(hwnd: HWND, btn: CaptionButton) {
    unsafe {
        match btn {
            // Posted, never done at once: the caller holds the state of its window, and WM_SIZE would find it locked. The
            // picture then kept its old size, with the old one still to be seen around it.
            CaptionButton::Min => {
                let _ = PostMessageW(Some(hwnd), WM_SYSCOMMAND, WPARAM(SC_MINIMIZE as usize), LPARAM(0));
            }
            CaptionButton::Max => {
                let cmd = if IsZoomed(hwnd).as_bool() { SC_RESTORE } else { SC_MAXIMIZE };
                let _ = PostMessageW(Some(hwnd), WM_SYSCOMMAND, WPARAM(cmd as usize), LPARAM(0));
            }
            CaptionButton::Close => {
                let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
    }
}

/// Draw the unified AetherRS borderless title strip (optional app glyph + title + semantic caption buttons).
pub fn draw_titlebar(
    c: &Canvas,
    hwnd: HWND,
    w: f32,
    scale: f32,
    dark: bool,
    accent: Color,
    glyph: Option<&str>,
    title: &str,
    hot: Option<CaptionButton>,
) {
    let text = if dark { rgb(244, 246, 250, 0.94) } else { rgb(24, 26, 32, 0.94) };
    let f_title = Font::new("Segoe UI Variable Text", 12.5, 600, false, scale);
    let f_ico = Font::new("Segoe Fluent Icons", 13.0, 400, true, scale);
    let f_cap = Font::new("Segoe Fluent Icons", 10.0, 400, true, scale);

    let mut tx = 16.0f32;
    if let Some(g) = glyph {
        let ir = Rect { left: 14.0, top: 8.0, right: 36.0, bottom: 30.0 };
        c.fill(ir, 6.0, Color { a: if dark { 0.20 } else { 0.14 }, ..accent });
        c.text(g, &f_ico, ir, accent);
        tx = 44.0;
    }
    if !title.is_empty() {
        c.text(title, &f_title, Rect { left: tx, top: 0.0, right: (w - STRIP_W - 12.0).max(tx + 40.0), bottom: TITLE_H }, text);
    }

    let max = unsafe { IsZoomed(hwnd) }.as_bool();
    let btns = [
        (CaptionButton::Min, "\u{E921}", MIN_HOVER_RGB),
        (CaptionButton::Max, if max { "\u{E923}" } else { "\u{E922}" }, MAX_HOVER_RGB),
        (CaptionButton::Close, "\u{E8BB}", CLOSE_HOVER_RGB),
    ];
    let soft_bg = if dark { rgb(255, 255, 255, 0.10) } else { rgb(0, 0, 0, 0.06) };
    for (i, (btn, gl, hr)) in btns.into_iter().enumerate() {
        let r = Rect {
            left: w - STRIP_W + i as f32 * CAPTION_BTN_W,
            top: 0.0,
            right: w - STRIP_W + (i + 1) as f32 * CAPTION_BTN_W,
            bottom: TITLE_H,
        };
        let is_hot = hot == Some(btn);
        if btn == CaptionButton::Close {
            if is_hot {
                c.fill(r, 0.0, rgb(hr.0, hr.1, hr.2, 1.0));
            }
            c.text(gl, &f_cap, r, if is_hot { rgb(255, 255, 255, 1.0) } else { text });
        } else {
            if is_hot {
                c.fill(r, 0.0, soft_bg);
            }
            let fg = if is_hot { rgb(hr.0, hr.1, hr.2, 1.0) } else { text };
            c.text(gl, &f_cap, r, fg);
        }
    }
}

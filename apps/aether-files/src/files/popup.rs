//! Modern Windows 11 Fluent animated popup menu for File Explorer top command bar
//! (`New`, `Sort`, `View`, `More`, and `Tags`).
//! Matches the dark/light rounded Mica aesthetic of `menus/modern.rs` with smooth ease-out slide + fade animation.

use std::cell::RefCell;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW, CreatePen, CreateSolidBrush,
    DeleteDC, DeleteObject, DrawTextW, Ellipse, EndPaint, FillRect, GetTextExtentPoint32W, InvalidateRect, LineTo,
    MonitorFromPoint, MoveToEx, RoundRect, SelectObject, SetBkMode, SetTextColor, GetMonitorInfoW,
    CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DEFAULT_PITCH, DT_CENTER, DT_END_ELLIPSIS, DT_LEFT,
    DT_NOPREFIX, DT_RIGHT, DT_SINGLELINE, DT_VCENTER, FF_DONTCARE, FW_NORMAL, FW_SEMIBOLD, HDC, HFONT, HGDIOBJ,
    MONITORINFO, MONITOR_DEFAULTTONEAREST, NULL_PEN, OUT_DEFAULT_PRECIS, PAINTSTRUCT, PS_SOLID, SRCCOPY, TRANSPARENT,
    GetStockObject,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_DOWN, VK_ESCAPE, VK_RETURN, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, LoadCursorW,
    RegisterClassExW, SetCursor, SetLayeredWindowAttributes, SetWindowPos, ShowWindow, TranslateMessage,
    CS_DROPSHADOW, CS_HREDRAW, CS_VREDRAW, IDC_ARROW, IDC_HAND, LWA_ALPHA, MSG, SWP_NOACTIVATE, SWP_NOSIZE,
    SWP_NOZORDER, SW_SHOW, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, WM_ACTIVATE,
    WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_PAINT, WM_SETCURSOR, WM_TIMER,
};

use crate::wide::{pcw, to_wide, to_wide_z};
use windows::Win32::Graphics::Gdi::ClientToScreen;

const POPUP_CLASS: &str = "AetherRSFilesPopupMenu";
const T_OPEN: usize = 91;

#[derive(Clone)]
pub(crate) enum FmMenuItem {
    Action {
        id: usize,
        glyph: &'static str,
        dot_rgb: Option<u32>,
        label: String,
        shortcut: &'static str,
        checked: bool,
        enabled: bool,
    },
    Sep,
    Header(String),
}

impl FmMenuItem {
    pub(crate) fn action(
        id: usize,
        glyph: &'static str,
        label: impl Into<String>,
        shortcut: &'static str,
        checked: bool,
        enabled: bool,
    ) -> Self {
        Self::Action {
            id,
            glyph,
            dot_rgb: None,
            label: label.into(),
            shortcut,
            checked,
            enabled,
        }
    }

    pub(crate) fn tag(id: usize, dot_rgb: u32, label: impl Into<String>, count: usize) -> Self {
        Self::Action {
            id,
            glyph: "",
            dot_rgb: Some(dot_rgb),
            label: format!("{}  ({})", label.into(), count),
            shortcut: "",
            checked: false,
            enabled: true,
        }
    }

    pub(crate) fn sep() -> Self {
        Self::Sep
    }

    pub(crate) fn header(text: impl Into<String>) -> Self {
        Self::Header(text.into())
    }
}

struct PopupState {
    items: Vec<FmMenuItem>,
    rects: Vec<RECT>,
    dark: bool,
    accent: u32,
    dpi: i32,
    hover: i32,
    chosen: Option<usize>,
    closed: bool,
    tracking: bool,
    target_x: i32,
    target_y: i32,
    w: i32,
    h: i32,
    t0: std::time::Instant,
    font_ui: HFONT,
    font_semi: HFONT,
    font_ico: HFONT,
    font_small: HFONT,
}

thread_local! {
    static POPUP: RefCell<Option<PopupState>> = const { RefCell::new(None) };
}

fn px(dip: i32, dpi: i32) -> i32 {
    (dip * dpi + 48) / 96
}

fn rgb(c: u32) -> COLORREF {
    COLORREF(((c & 0xFF) << 16) | (c & 0xFF00) | ((c >> 16) & 0xFF))
}

fn mk_font(face: &str, dip: i32, weight: i32, dpi: i32) -> HFONT {
    let w = to_wide_z(face);
    unsafe {
        CreateFontW(
            -px(dip, dpi),
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            (DEFAULT_PITCH.0 | FF_DONTCARE.0) as u32,
            pcw(&w),
        )
    }
}

fn paint_popup(dc: HDC) {
    POPUP.with(|cell| {
        let borrow = cell.borrow();
        let Some(st) = borrow.as_ref() else { return };
        let (w, hh, dpi) = (st.w, st.h, st.dpi);
        let bg = if st.dark { 0x2A2A2E } else { 0xFCFCFD };
        let border = if st.dark { 0x3F3F45 } else { 0xDADCE2 };
        let hov = if st.dark { 0x3A3A40 } else { 0xEBEDF1 };
        let sep_c = if st.dark { 0x3F3F45 } else { 0xE2E4E9 };
        let fg = if st.dark { 0xF5F7FA } else { 0x181B22 };
        let dim = if st.dark { 0xACACB5 } else { 0x5B606B };
        let accent = st.accent;

        unsafe {
            let mem = CreateCompatibleDC(Some(dc));
            let bmp = CreateCompatibleBitmap(dc, w, hh);
            let old_b = SelectObject(mem, HGDIOBJ(bmp.0));

            let bg_br = CreateSolidBrush(rgb(bg));
            let full = RECT { left: 0, top: 0, right: w, bottom: hh };
            FillRect(mem, &full, bg_br);
            let _ = DeleteObject(HGDIOBJ(bg_br.0));

            let bpen = CreatePen(PS_SOLID, 1, rgb(border));
            let old_p = SelectObject(mem, HGDIOBJ(bpen.0));
            let old_br = SelectObject(mem, GetStockObject(windows::Win32::Graphics::Gdi::HOLLOW_BRUSH));
            let _ = RoundRect(mem, 0, 0, w, hh, px(10, dpi), px(10, dpi));
            SelectObject(mem, old_br);
            SelectObject(mem, old_p);
            let _ = DeleteObject(HGDIOBJ(bpen.0));

            SetBkMode(mem, TRANSPARENT);
            let pad_x = px(6, dpi);
            let rad = px(6, dpi);

            for (i, item) in st.items.iter().enumerate() {
                let r = st.rects[i];
                match item {
                    FmMenuItem::Sep => {
                        let my = (r.top + r.bottom) / 2;
                        let sp = CreatePen(PS_SOLID, 1, rgb(sep_c));
                        let op = SelectObject(mem, HGDIOBJ(sp.0));
                        let _ = MoveToEx(mem, pad_x + px(6, dpi), my, None);
                        let _ = LineTo(mem, w - pad_x - px(6, dpi), my);
                        SelectObject(mem, op);
                        let _ = DeleteObject(HGDIOBJ(sp.0));
                    }
                    FmMenuItem::Header(txt) => {
                        let of = SelectObject(mem, HGDIOBJ(st.font_small.0));
                        SetTextColor(mem, rgb(dim));
                        let mut tr = RECT { left: r.left + px(12, dpi), top: r.top, right: r.right - px(10, dpi), bottom: r.bottom };
                        let mut wtxt = to_wide(&crate::lang::tr(txt));
                        let _ = DrawTextW(mem, &mut wtxt, &mut tr, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
                        SelectObject(mem, of);
                    }
                    FmMenuItem::Action { glyph, dot_rgb, label, shortcut, checked, enabled, .. } => {
                        let is_hov = *enabled && st.hover == i as i32;
                        if is_hov {
                            let hbr = CreateSolidBrush(rgb(hov));
                            let np = GetStockObject(NULL_PEN);
                            let op = SelectObject(mem, np);
                            let ob = SelectObject(mem, HGDIOBJ(hbr.0));
                            let _ = RoundRect(mem, r.left, r.top, r.right, r.bottom, rad, rad);
                            SelectObject(mem, ob);
                            SelectObject(mem, op);
                            let _ = DeleteObject(HGDIOBJ(hbr.0));
                        }
                        if *checked {
                            // A small bar in the accent color
                            let abr = CreateSolidBrush(rgb(accent));
                            let np = GetStockObject(NULL_PEN);
                            let op = SelectObject(mem, np);
                            let ob = SelectObject(mem, HGDIOBJ(abr.0));
                            let _ = RoundRect(
                                mem,
                                r.left + px(2, dpi),
                                r.top + px(7, dpi),
                                r.left + px(5, dpi),
                                r.bottom - px(7, dpi),
                                px(3, dpi),
                                px(3, dpi),
                            );
                            SelectObject(mem, ob);
                            SelectObject(mem, op);
                            let _ = DeleteObject(HGDIOBJ(abr.0));
                        }

                        let tc = if *enabled { fg } else { dim };
                        // Left glyph or colored tag dot
                        let gx = r.left + px(10, dpi);
                        let gw = px(20, dpi);
                        if let Some(dcol) = dot_rgb {
                            let dbr = CreateSolidBrush(rgb(*dcol));
                            let np = GetStockObject(NULL_PEN);
                            let op = SelectObject(mem, np);
                            let ob = SelectObject(mem, HGDIOBJ(dbr.0));
                            let cy = (r.top + r.bottom) / 2;
                            let dr = px(4, dpi);
                            let _ = Ellipse(mem, gx + gw / 2 - dr, cy - dr, gx + gw / 2 + dr, cy + dr);
                            SelectObject(mem, ob);
                            SelectObject(mem, op);
                            let _ = DeleteObject(HGDIOBJ(dbr.0));
                        } else if !glyph.is_empty() {
                            let of = SelectObject(mem, HGDIOBJ(st.font_ico.0));
                            SetTextColor(mem, rgb(if *checked { accent } else { tc }));
                            let mut gr = RECT { left: gx, top: r.top, right: gx + gw, bottom: r.bottom };
                            let mut wg = to_wide(glyph);
                            let _ = DrawTextW(mem, &mut wg, &mut gr, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
                            SelectObject(mem, of);
                        } else if *checked {
                            let of = SelectObject(mem, HGDIOBJ(st.font_ico.0));
                            SetTextColor(mem, rgb(accent));
                            let mut gr = RECT { left: gx, top: r.top, right: gx + gw, bottom: r.bottom };
                            let mut wg = to_wide("\u{E73E}");
                            let _ = DrawTextW(mem, &mut wg, &mut gr, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
                            SelectObject(mem, of);
                        }

                        // Label
                        let of = SelectObject(mem, HGDIOBJ(if *checked { st.font_semi.0 } else { st.font_ui.0 }));
                        SetTextColor(mem, rgb(tc));
                        let sc_w = if shortcut.is_empty() { px(12, dpi) } else { px(74, dpi) };
                        let mut lr = RECT { left: gx + gw + px(8, dpi), top: r.top, right: r.right - sc_w, bottom: r.bottom };
                        let mut wl = to_wide(&crate::lang::tr(label));
                        let _ = DrawTextW(mem, &mut wl, &mut lr, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX);
                        SelectObject(mem, of);

                        // Right shortcut or check tick when glyph is also present
                        if !shortcut.is_empty() {
                            let of = SelectObject(mem, HGDIOBJ(st.font_small.0));
                            SetTextColor(mem, rgb(dim));
                            let mut sr = RECT { left: r.right - sc_w, top: r.top, right: r.right - px(10, dpi), bottom: r.bottom };
                            let mut ws = to_wide(shortcut);
                            let _ = DrawTextW(mem, &mut ws, &mut sr, DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
                            SelectObject(mem, of);
                        } else if *checked && !glyph.is_empty() {
                            let of = SelectObject(mem, HGDIOBJ(st.font_ico.0));
                            SetTextColor(mem, rgb(accent));
                            let mut cr = RECT { left: r.right - px(26, dpi), top: r.top, right: r.right - px(8, dpi), bottom: r.bottom };
                            let mut wc = to_wide("\u{E73E}");
                            let _ = DrawTextW(mem, &mut wc, &mut cr, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
                            SelectObject(mem, of);
                        }
                    }
                }
            }

            let _ = BitBlt(dc, 0, 0, w, hh, Some(mem), 0, 0, SRCCOPY);
            SelectObject(mem, old_b);
            let _ = DeleteObject(HGDIOBJ(bmp.0));
            let _ = DeleteDC(mem);
        }
    });
}

unsafe extern "system" fn popup_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    crate::files::win::guard_wndproc(
        "popup::popup_proc",
        || unsafe { popup_proc_inner(h, msg, wp, lp) },
        || unsafe { DefWindowProcW(h, msg, wp, lp) },
    )
}

unsafe fn popup_proc_inner(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(h, &mut ps);
            paint_popup(dc);
            let _ = EndPaint(h, &ps);
            return LRESULT(0);
        }
        WM_TIMER if wp.0 == T_OPEN => {
            if !aether_core::anim::beat_taken(h, T_OPEN) {
                return LRESULT(0);
            }
            let mut done = true;
            let mut pos = (0, 0);
            let mut alpha = 255u8;
            POPUP.with(|c| {
                if let Some(st) = c.borrow().as_ref() {
                    let dur = aether_core::anim::scale_ms(115.0).max(1.0);
                    let t = (st.t0.elapsed().as_secs_f32() * 1000.0 / dur).clamp(0.0, 1.0);
                    let e = aether_core::anim::ease_out_cubic(t);
                    let off = ((1.0 - e) * px(10, st.dpi) as f32).round() as i32;
                    pos = (st.target_x, st.target_y - off);
                    alpha = (e * 255.0).round().clamp(16.0, 255.0) as u8;
                    done = t >= 1.0;
                }
            });
            let _ = SetWindowPos(h, None, pos.0, pos.1, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
            let _ = SetLayeredWindowAttributes(h, COLORREF(0), alpha, LWA_ALPHA);
            if done {
                aether_core::anim::beat_end(h, T_OPEN);
            }
            return LRESULT(0);
        }
        WM_SETCURSOR => {
            let hand = POPUP.with(|c| c.try_borrow().ok().as_ref().and_then(|g| g.as_ref()).is_some_and(|st| st.hover >= 0));
            let _ = SetCursor(LoadCursorW(None, if hand { IDC_HAND } else { IDC_ARROW }).ok());
            return LRESULT(1);
        }
        WM_MOUSEMOVE => {
            let x = (lp.0 & 0xFFFF) as i16 as i32;
            let y = ((lp.0 >> 16) & 0xFFFF) as i16 as i32;
            let changed = POPUP.with(|c| {
                let mut b = c.borrow_mut();
                let Some(st) = b.as_mut() else { return false };
                if !st.tracking {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: h,
                        dwHoverTime: 0,
                    };
                    let _ = TrackMouseEvent(&mut tme);
                    st.tracking = true;
                }
                let mut nh = -1i32;
                for (i, r) in st.rects.iter().enumerate() {
                    if x >= r.left && x < r.right && y >= r.top && y < r.bottom {
                        if matches!(st.items[i], FmMenuItem::Action { enabled: true, .. }) {
                            nh = i as i32;
                        }
                        break;
                    }
                }
                let diff = nh != st.hover;
                st.hover = nh;
                diff
            });
            if changed {
                let _ = InvalidateRect(Some(h), None, false);
            }
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            POPUP.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    st.tracking = false;
                    st.hover = -1;
                }
            });
            let _ = InvalidateRect(Some(h), None, false);
            return LRESULT(0);
        }
        WM_LBUTTONDOWN | WM_LBUTTONUP => {
            if msg == WM_LBUTTONUP {
                let close = POPUP.with(|c| {
                    let mut b = c.borrow_mut();
                    let Some(st) = b.as_mut() else { return false };
                    if st.hover >= 0 {
                        if let Some(FmMenuItem::Action { id, enabled: true, .. }) = st.items.get(st.hover as usize) {
                            st.chosen = Some(*id);
                            st.closed = true;
                            return true;
                        }
                    }
                    false
                });
                if close {
                    let _ = DestroyWindow(h);
                }
            }
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            let vk = wp.0 as u16;
            if vk == VK_ESCAPE.0 {
                POPUP.with(|c| {
                    if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                        st.closed = true;
                    }
                });
                let _ = DestroyWindow(h);
                return LRESULT(0);
            }
            if vk == VK_RETURN.0 {
                let close = POPUP.with(|c| {
                    let mut b = c.borrow_mut();
                    let Some(st) = b.as_mut() else { return false };
                    if st.hover >= 0 {
                        if let Some(FmMenuItem::Action { id, enabled: true, .. }) = st.items.get(st.hover as usize) {
                            st.chosen = Some(*id);
                            st.closed = true;
                            return true;
                        }
                    }
                    false
                });
                if close {
                    let _ = DestroyWindow(h);
                }
                return LRESULT(0);
            }
            if vk == VK_DOWN.0 || vk == VK_UP.0 {
                let dir = if vk == VK_DOWN.0 { 1i32 } else { -1i32 };
                POPUP.with(|c| {
                    let mut b = c.borrow_mut();
                    let Some(st) = b.as_mut() else { return };
                    let n = st.items.len() as i32;
                    if n == 0 {
                        return;
                    }
                    let mut cur = if st.hover < 0 { if dir > 0 { -1 } else { n } } else { st.hover };
                    for _ in 0..n {
                        cur = (cur + dir + n) % n;
                        if matches!(st.items[cur as usize], FmMenuItem::Action { enabled: true, .. }) {
                            st.hover = cur;
                            break;
                        }
                    }
                });
                let _ = InvalidateRect(Some(h), None, false);
                return LRESULT(0);
            }
        }
        WM_ACTIVATE => {
            if (wp.0 & 0xFFFF) == 0 {
                POPUP.with(|c| {
                    if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                        st.closed = true;
                    }
                });
                let _ = DestroyWindow(h);
            }
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(h, msg, wp, lp)
}

/// Show a modern rounded, smoothly animated Win11 Fluent dropdown menu anchored below `anchor_screen`.
pub(crate) fn show_animated_menu(
    owner: HWND,
    dark: bool,
    accent: COLORREF,
    anchor_screen: RECT,
    items: Vec<FmMenuItem>,
) -> Option<usize> {
    let accent: u32 = ((accent.0 & 0xFF) << 16) | (accent.0 & 0xFF00) | ((accent.0 >> 16) & 0xFF);
    if items.is_empty() {
        return None;
    }
    let dpi = unsafe { GetDpiForWindow(owner) }.max(96) as i32;
    let inst = unsafe { GetModuleHandleW(PCWSTR::null()) }.unwrap_or_default();
    let cls_w = to_wide_z(POPUP_CLASS);
    unsafe {
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW | CS_DROPSHADOW,
            lpfnWndProc: Some(popup_proc),
            hInstance: inst.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: pcw(&cls_w),
            ..Default::default()
        };
        let _ = RegisterClassExW(&wc);
    }

    let font_ui = mk_font("Segoe UI Variable Text", 13, FW_NORMAL.0 as i32, dpi);
    let font_semi = mk_font("Segoe UI Variable Text", 13, FW_SEMIBOLD.0 as i32, dpi);
    let font_ico = mk_font(aether_core::glyphs::icon_font_family(), 13, FW_NORMAL.0 as i32, dpi);
    let font_small = mk_font("Segoe UI Variable Text", 11, FW_NORMAL.0 as i32, dpi);

    // Measure width & lay out item rects
    let mut max_w = px(200, dpi);
    unsafe {
        let dc = CreateCompatibleDC(None);
        let of = SelectObject(dc, HGDIOBJ(font_semi.0));
        for it in &items {
            if let FmMenuItem::Action { label, shortcut, .. } = it {
                let wl = to_wide(&crate::lang::tr(label));
                let mut sz = windows::Win32::Foundation::SIZE::default();
                let _ = GetTextExtentPoint32W(dc, &wl, &mut sz);
                let extra = px(56, dpi) + if shortcut.is_empty() { px(26, dpi) } else { px(84, dpi) };
                max_w = max_w.max(sz.cx + extra);
            }
        }
        SelectObject(dc, of);
        let _ = DeleteDC(dc);
    }
    let w = max_w.min(px(340, dpi));
    let pad_x = px(6, dpi);
    let mut y = px(6, dpi);
    let mut rects = Vec::with_capacity(items.len());
    for it in &items {
        let ih = match it {
            FmMenuItem::Sep => px(9, dpi),
            FmMenuItem::Header(_) => px(24, dpi),
            FmMenuItem::Action { .. } => px(32, dpi),
        };
        rects.push(RECT { left: pad_x, top: y, right: w - pad_x, bottom: y + ih });
        y += ih;
    }
    let h_px = y + px(6, dpi);

    // Position below anchor, clamped to monitor work area
    let mut x = anchor_screen.left;
    let mut ty = anchor_screen.bottom + px(4, dpi);
    unsafe {
        let mon = MonitorFromPoint(POINT { x: anchor_screen.left, y: anchor_screen.bottom }, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if GetMonitorInfoW(mon, &mut mi).as_bool() {
            let wa = mi.rcWork;
            if x + w > wa.right - px(6, dpi) {
                x = (anchor_screen.right - w).max(wa.left + px(6, dpi));
            }
            if ty + h_px > wa.bottom - px(6, dpi) {
                ty = (anchor_screen.top - h_px - px(4, dpi)).max(wa.top + px(6, dpi));
            }
        }
    }

    let anim_on = aether_core::anim::is_enabled();
    let start_y = if anim_on { ty - px(10, dpi) } else { ty };
    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED,
            pcw(&cls_w),
            PCWSTR::null(),
            WS_POPUP,
            x,
            start_y,
            w,
            h_px,
            Some(owner),
            None,
            Some(inst.into()),
            None,
        )
    }) else {
        unsafe {
            let _ = DeleteObject(HGDIOBJ(font_ui.0));
            let _ = DeleteObject(HGDIOBJ(font_semi.0));
            let _ = DeleteObject(HGDIOBJ(font_ico.0));
            let _ = DeleteObject(HGDIOBJ(font_small.0));
        }
        return None;
    };

    unsafe {
        let dark_val: u32 = if dark { 1 } else { 0 };
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark_val as *const u32 as *const _, 4);
        let corner = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &corner as *const _ as *const _, 4);
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), if anim_on { 24 } else { 255 }, LWA_ALPHA);
    }

    POPUP.with(|c| {
        *c.borrow_mut() = Some(PopupState {
            items,
            rects,
            dark,
            accent,
            dpi,
            hover: -1,
            chosen: None,
            closed: false,
            tracking: false,
            target_x: x,
            target_y: ty,
            w,
            h: h_px,
            t0: std::time::Instant::now(),
            font_ui,
            font_semi,
            font_ico,
            font_small,
        });
    });

    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        if anim_on {
            aether_core::anim::beat(hwnd, T_OPEN);
        }
        let mut msg = MSG::default();
        loop {
            if !GetMessageW(&mut msg, None, 0, 0).as_bool() {
                // The program is closing: hand the quit on to the main loop, or it would wait forever.
                windows::Win32::UI::WindowsAndMessaging::PostQuitMessage(msg.wParam.0 as i32);
                break;
            }
            let _ = TranslateMessage(&msg);
            let _ = DispatchMessageW(&msg);
            let done = POPUP.with(|c| c.try_borrow().ok().as_ref().and_then(|g| g.as_ref()).is_none_or(|s| s.closed));
            if done {
                break;
            }
        }
    }

    let chosen = POPUP.with(|c| {
        if let Some(st) = c.borrow_mut().take() {
            unsafe {
                let _ = DeleteObject(HGDIOBJ(st.font_ui.0));
                let _ = DeleteObject(HGDIOBJ(st.font_semi.0));
                let _ = DeleteObject(HGDIOBJ(st.font_ico.0));
                let _ = DeleteObject(HGDIOBJ(st.font_small.0));
            }
            st.chosen
        } else {
            None
        }
    });
    chosen
}

pub(crate) fn screen_pt(h: HWND, x: i32, y: i32) -> POINT {
    let mut pt = POINT { x, y };
    let _ = unsafe { ClientToScreen(h, &mut pt) };
    pt
}

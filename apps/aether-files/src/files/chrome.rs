//! aetherfiles frame styled like Windows 11 File Explorer (2026-11-18, user decision "keep aetherfiles, make it look alike").
//! Contents: tabs in the title bar (DwmExtendFrameIntoClientArea + WM_NCCALCSIZE), a breadcrumb address row with icon
//! navigation buttons, a command row with icons + labels, and a status bar (item count, selection, view buttons).
//! Replaces the old geometry, hit testing, and drawing functions of the toolbar. The folder contents remain the real IExplorerBrowser.

use aether_core::{contrast, uia};
use std::ffi::c_void;
use std::mem::{size_of, zeroed};

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DwmExtendFrameIntoClientArea, DwmGetWindowAttribute, DWMWA_CAPTION_BUTTON_BOUNDS,
};
use windows::Win32::Graphics::Gdi::{
    BitBlt, ClientToScreen, CreateCompatibleDC, CreateDIBSection, CreateFontW,
    DeleteDC, DeleteObject, DrawTextW, FillRect, GetStockObject, GetTextExtentPoint32W,
    InvalidateRect, RoundRect, ScreenToClient, SelectObject, SetBkMode, SetTextColor, BITMAPINFO, BITMAPINFOHEADER,
    BI_RGB, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DEFAULT_PITCH, DIB_RGB_COLORS, DRAW_TEXT_FORMAT,
    DT_CENTER, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, FF_DONTCARE, FW_NORMAL, HDC, HFONT,
    HGDIOBJ, NULL_PEN, OUT_DEFAULT_PRECIS, SRCCOPY, TRANSPARENT,
};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Controls::{
    ImageList_Draw, EM_SETSEL, HIMAGELIST, ILD_TRANSPARENT, MARGINS, TTM_UPDATETIPTEXTW, TTTOOLINFOW,
};
use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetFocus};
use windows::Win32::UI::Shell::{ILClone, ILRemoveLastID, SHGetNameFromIDList, SIGDN_NORMALDISPLAY};
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, GetClientRect, GetWindowRect, IsZoomed, PostMessageW, SendMessageW, ShowWindow, HTCAPTION,
    HTCLIENT, HTCLOSE, HTMAXBUTTON, HTMINBUTTON, HTTOP, HTTOPLEFT, HTTOPRIGHT, NCCALCSIZE_PARAMS, SC_CLOSE,
    SC_MAXIMIZE, SC_MINIMIZE, SC_RESTORE, SM_CXPADDEDBORDER, SM_CYFRAME, SW_HIDE, SW_SHOW, WM_NCCALCSIZE,
    WM_NCHITTEST, WM_NCLBUTTONDBLCLK, WM_NCLBUTTONDOWN, WM_NCLBUTTONUP, WM_SYSCOMMAND,
};

use crate::files::win::{fm_active, fm_with_win, free_pidl};
use crate::files::state::{
    FmHit, FmWin, FM_CMDH_DIP, FM_HIT_ADDR, FM_HIT_CMD, FM_HIT_CRUMB, FM_HIT_NAV, FM_HIT_NONE, FM_HIT_PLUS,
    FM_HIT_TAB, FM_HIT_TABCLOSE, FM_HIT_VIEWBTN, FM_HIT_SPLIT, FM_HIT_TERMBTN, FM_HIT_CHEV, FM_HIT_ZOOM, FM_HIT_FIND, FM_NAVH_DIP, FM_STATH_DIP, FM_TABH_DIP, FM_TOOL_ID, NAV_TIP,
};
use crate::fm_logic::w12_fm_cmd_enabled;
use crate::wide::{pcw, to_wide, to_wide_z};

// ---- bar commands (index 0..7 = W12FC_*, 8 = See more) ----

/// Number of command row buttons: 8 W12FC_* codes + See more + optional right-side Tags + right-pinned Details.
pub(crate) const CMD_N: usize = 11;
pub(crate) const CMD_MORE: i32 = 8;
pub(crate) const CMD_TAGS: i32 = 9;
pub(crate) const CMD_DETAILS: i32 = 10;
const CMD_W_DIP: [i32; CMD_N] = [94, 38, 38, 38, 38, 38, 98, 100, 38, 92, 96];
const CMD_GLYPH: [&str; CMD_N] = [
    "\u{E710}", "\u{E8C6}", "\u{E8C8}", "\u{E77F}", "\u{E8AC}", "\u{E74D}", "\u{E8CB}", "\u{E8FD}", "\u{E712}",
    "\u{E8EC}", "\u{E946}",
];
const CMD_TEXT: [&str; CMD_N] = ["New", "", "", "", "", "", "Sort", "View", "", "Tags", "Details"];
const CMD_CARET: [bool; CMD_N] = [true, false, false, false, false, false, true, true, false, true, false];
pub(crate) const CMD_TIP2: [&str; CMD_N] = [
    "New item (Ctrl+Shift+N)",
    "Cut (Ctrl+X)",
    "Copy (Ctrl+C)",
    "Paste (Ctrl+V)",
    "Rename (F2)",
    "Delete (Del)",
    "Sort",
    "View",
    "See more",
    "Tags (synced with sidebar)",
    "Toggle Details pane (Alt+P)",
];
/// Separator after this button (New | edit | sort-view | See more).
const CMD_SEP_AFTER: [bool; CMD_N] = [true, false, false, false, false, true, false, true, false, false, false];

/// Dynamic Fluent icon glyph for the View dropdown matching the active Windows Explorer view mode.
fn view_mode_glyph(vm: i32) -> &'static str {
    match vm {
        1 | 2 => "\u{E80A}", // FVM_ICON / FVM_SMALLICON (Grid icons)
        3 => "\u{EA37}",     // FVM_LIST
        4 => "\u{E8FD}",     // FVM_DETAILS
        6 => "\u{ECA5}",     // FVM_TILE
        8 => "\u{E8B3}",     // FVM_CONTENT
        _ => "\u{E8FD}",
    }
}
const NAV_GLYPH: [&str; 4] = ["\u{E72B}", "\u{E72A}", "\u{E74A}", "\u{E72C}"];
const VIEW_GLYPH: [&str; 2] = ["\u{E8FD}", "\u{E80A}"];
pub(crate) const VIEW_TIP: [&str; 2] = ["Details", "Large icons"];
const ICON_FACE: &str = "Segoe Fluent Icons";

// ---- palette ----

#[derive(Clone, Copy)]
pub(crate) struct Pal {
    pub tabrow: u32,
    pub layer: u32,
    pub box_fill: u32,
    pub box_line: u32,
    pub line: u32,
    pub sep: u32,
    pub text: u32,
    pub dim: u32,
    pub hover: u32,
    pub press: u32,
    pub tab_hover: u32,
    pub status: u32,
    /// Secondary text: readable, but quieter than `text` (`dim` is for disabled items).
    pub sub: u32,
    /// The rounded surface behind the file list; must match the color Windows gives the list itself.
    pub card: u32,
    pub card_line: u32,
    /// Raised blocks inside the details pane.
    pub raised: u32,
}

/// Menus, dialogs and cards of File Explorer: gray with a little of the accent color, like its window (`pal`), not the
/// purple and blue of the other apps. `lift` as in `aether_core::canvas::tint`.
pub(crate) fn surface(dark: bool, lift: f32) -> aether_core::canvas::Color {
    use aether_core::canvas::{accent, Color};
    let (g, share, lift) = if dark { ([0.125, 0.129, 0.149], 0.07, lift) } else { ([0.957, 0.961, 0.973], 0.045, (lift * 9.0).min(1.0)) };
    let a = accent(dark);
    let mix = |g: f32, a: f32| {
        let c = g + (a - g) * share;
        c + (1.0 - c) * lift
    };
    Color { r: mix(g[0], a.r), g: mix(g[1], a.g), b: mix(g[2], a.b), a: 1.0 }
}

/// Colors close to Windows 11 File Explorer (light/dark). 0xRRGGBB.
pub(crate) fn pal(dark: bool) -> Pal {
    if let Some(c) = contrast::now() {
        let [ground, ink, faint] = [c.ground, c.ink, c.faint].map(contrast::hex);
        let [soft, hot] = [c.soft(0.12), c.soft(0.2)].map(contrast::hex);
        return Pal {
            tabrow: ground,
            layer: ground,
            box_fill: ground,
            box_line: ink,
            line: ink,
            sep: ink,
            text: ink,
            dim: faint,
            hover: soft,
            press: hot,
            tab_hover: soft,
            status: ground,
            sub: ink,
            card: ground,
            card_line: ink,
            raised: ground,
        };
    }
    if dark {
        Pal {
            tabrow: 0x202023,
            layer: 0x202023,
            box_fill: 0x2B2B2F,
            box_line: 0x3A3A3F,
            line: 0x303034,
            sep: 0x3F3F45,
            text: 0xF5F5F7,
            dim: 0x77777F,
            hover: 0x303035,
            press: 0x3A3A40,
            tab_hover: 0x29292D,
            status: 0x202023,
            sub: 0xACACB5,
            card: 0x191919,
            card_line: 0x2F2F33,
            raised: 0x2A2A2E,
        }
    } else {
        Pal {
            tabrow: 0xF1F2F5,
            layer: 0xF1F2F5,
            box_fill: 0xFFFFFF,
            box_line: 0xDADCE2,
            line: 0xE2E4E9,
            sep: 0xD0D3DA,
            text: 0x1B1C1F,
            dim: 0x9A9DA6,
            hover: 0xE4E6EB,
            press: 0xD8DBE2,
            tab_hover: 0xE8EAEE,
            status: 0xF1F2F5,
            sub: 0x5B606B,
            card: 0xFFFFFF,
            card_line: 0xDFE1E7,
            raised: 0xFFFFFF,
        }
    }
}

/// Theme of the last painted frame, for controls that paint without access to the window state.
pub(crate) static DARK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// Address/search box background (used by WM_CTLCOLOREDIT).
pub(crate) fn box_color(dark: bool) -> u32 {
    pal(dark).box_fill
}

/// Title bar color (DWMWA_CAPTION_COLOR) so the window button area blends with the tab row.
pub(crate) fn caption_color(dark: bool) -> u32 {
    pal(dark).tabrow
}

fn rgb(c: u32) -> COLORREF {
    COLORREF(((c >> 16) & 0xFF) | (c & 0xFF00) | ((c & 0xFF) << 16))
}

// ---- util ----

fn px(dip: i32, dpi: i32) -> i32 {
    ((dip as i64 * dpi as i64 + 48) / 96) as i32
}

fn dpi_of(h: HWND) -> i32 {
    let d = unsafe { GetDpiForWindow(h) } as i32;
    if d > 0 {
        d
    } else {
        96
    }
}

fn inside(r: &RECT, x: i32, y: i32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

/// ClearType GDI font from a point size.
pub(crate) fn font(dpi: i32, pt: i32, face: &str) -> HFONT {
    font_w(dpi, pt, face, FW_NORMAL.0 as i32)
}

pub(crate) fn font_w(dpi: i32, pt: i32, face: &str, weight: i32) -> HFONT {
    let resolved = aether_core::glyphs::resolve_font_family(face);
    let name = to_wide_z(resolved);
    unsafe {
        CreateFontW(
            -((pt as i64 * dpi as i64 + 36) / 72) as i32,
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
            // Color fringes from ClearType are visible on thin icon strokes.
            if face == ICON_FACE { windows::Win32::Graphics::Gdi::ANTIALIASED_QUALITY } else { CLEARTYPE_QUALITY },
            (DEFAULT_PITCH.0 | FF_DONTCARE.0) as u32,
            pcw(&name),
        )
    }
}

/// Edit box UI font (Segoe UI 9 pt, like Explorer).
pub(crate) fn ui_font(dpi: i32) -> HFONT {
    font(dpi, 9, "Segoe UI Variable Text")
}

pub(crate) fn fill(dc: HDC, r: &RECT, c: u32) {
    unsafe {
        let brush = windows::Win32::Graphics::Gdi::HBRUSH(GetStockObject(windows::Win32::Graphics::Gdi::DC_BRUSH).0);
        let _ = windows::Win32::Graphics::Gdi::SetDCBrushColor(dc, rgb(c));
        let _ = FillRect(dc, r, brush);
    }
}

/// Accent COLORREF as 0xRRGGBB.
pub(crate) fn accent_rgb(c: COLORREF) -> u32 {
    ((c.0 & 0xFF) << 16) | (c.0 & 0xFF00) | ((c.0 >> 16) & 0xFF)
}

/// Black or white, whichever reads better on `c`.
pub(crate) fn on_color(c: u32) -> u32 {
    let lum = ((c >> 16) & 0xFF) * 299 + ((c >> 8) & 0xFF) * 587 + (c & 0xFF) * 114;
    if lum > 150_000 { 0x101012 } else { 0xFFFFFF }
}

/// Pixels of the 32-bit top-down DIB selected into `dc`, with its size. None for any other bitmap.
fn dib_of(dc: HDC) -> Option<(*mut u32, i32, i32)> {
    use windows::Win32::Graphics::Gdi::{GdiFlush, GetCurrentObject, GetObjectW, DIBSECTION, OBJ_BITMAP};
    // SAFETY: ds is a plain struct filled by GetObjectW; the bits stay valid while the DIB is selected.
    unsafe {
        let bmp = GetCurrentObject(dc, OBJ_BITMAP);
        let mut ds: DIBSECTION = zeroed();
        let n = GetObjectW(bmp, size_of::<DIBSECTION>() as i32, Some(&mut ds as *mut DIBSECTION as *mut c_void));
        if n as usize != size_of::<DIBSECTION>() || ds.dsBm.bmBitsPixel != 32 || ds.dsBm.bmBits.is_null() || ds.dsBmih.biHeight > 0 {
            return None;
        }
        let _ = GdiFlush();
        Some((ds.dsBm.bmBits as *mut u32, ds.dsBm.bmWidth, ds.dsBm.bmHeight))
    }
}

/// Memory DC with a 32-bit top-down DIB, so `round_fill` can draw smooth corners into it.
pub(crate) struct Surface {
    pub dc: HDC,
    pub(crate) bmp: windows::Win32::Graphics::Gdi::HBITMAP,
    pub(crate) old: HGDIOBJ,
}

impl Surface {
    pub(crate) fn new(w: i32, h: i32) -> Option<Surface> {
        if w <= 0 || h <= 0 {
            return None;
        }
        // SAFETY: DC and DIB are owned by the Surface and released in Drop.
        unsafe {
            let mut bi: BITMAPINFO = zeroed();
            bi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            bi.bmiHeader.biWidth = w;
            bi.bmiHeader.biHeight = -h;
            bi.bmiHeader.biPlanes = 1;
            bi.bmiHeader.biBitCount = 32;
            bi.bmiHeader.biCompression = BI_RGB.0;
            let mut bits: *mut c_void = std::ptr::null_mut();
            let bmp = CreateDIBSection(None, &bi, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
            let dc = CreateCompatibleDC(None);
            if dc.0.is_null() {
                let _ = DeleteObject(HGDIOBJ(bmp.0));
                return None;
            }
            let old = SelectObject(dc, HGDIOBJ(bmp.0));
            let _ = SetBkMode(dc, TRANSPARENT);
            Some(Surface { dc, bmp, old })
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        // SAFETY: objects created in new; the bitmap is deselected before deletion.
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(HGDIOBJ(self.bmp.0));
            let _ = windows::Win32::Graphics::Gdi::DeleteDC(self.dc);
        }
    }
}

/// The frame around what the keyboard would use. Only in a back buffer of ours.
pub(crate) fn focus_ring(dc: HDC, r: &RECT, c: u32, dpi: i32) {
    let Some((bits, bw, bh)) = dib_of(dc) else { return };
    let (wide, rad) = (px(2, dpi).max(2) as f32, px(6, dpi) as f32);
    let (mx, my) = ((r.left + r.right) as f32 / 2.0, (r.top + r.bottom) as f32 / 2.0);
    let (hx, hy) = ((r.right - r.left) as f32 / 2.0, (r.bottom - r.top) as f32 / 2.0);
    for y in r.top.max(0)..r.bottom.min(bh) {
        for x in r.left.max(0)..r.right.min(bw) {
            // How far this pixel is outside the round rectangle; below zero it is inside.
            let (qx, qy) = ((x as f32 + 0.5 - mx).abs() - hx + rad, (y as f32 + 0.5 - my).abs() - hy + rad);
            let far = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - rad;
            let cov = (0.5 - far).clamp(0.0, 1.0).min((far + wide + 0.5).clamp(0.0, 1.0));
            if cov > 0.0 {
                // SAFETY: x and y are clipped to the DIB.
                unsafe {
                    let p = bits.add((y * bw + x) as usize);
                    *p = 0xFF00_0000 | blend(*p & 0xFF_FFFF, c, cov);
                }
            }
        }
    }
}

/// For `uia`, which measures in parts of a pixel.
pub(crate) fn area(r: &RECT) -> uia::Area {
    [r.left as f32, r.top as f32, r.right as f32, r.bottom as f32]
}

/// Rounded rectangle without an outline, with smooth corners when `dc` holds a DIB (all our back buffers do).
pub(crate) fn round_fill(dc: HDC, r: &RECT, radius: i32, c: u32) {
    if r.right <= r.left || r.bottom <= r.top {
        return;
    }
    let rad = radius.min((r.right - r.left) / 2).min((r.bottom - r.top) / 2).max(0);
    if let Some((bits, bw, bh)) = dib_of(dc) {
        let (x0, y0, x1, y1) = (r.left.max(0), r.top.max(0), r.right.min(bw), r.bottom.min(bh));
        let rf = rad as f32;
        for y in y0..y1 {
            // Distance into the corner band, measured from pixel centers; 0 in the straight part.
            let dy = (rf - (y - r.top) as f32 - 0.5).max(rf - (r.bottom - y) as f32 + 0.5).max(0.0);
            for x in x0..x1 {
                let dx = (rf - (x - r.left) as f32 - 0.5).max(rf - (r.right - x) as f32 + 0.5).max(0.0);
                let cov = if dx > 0.0 && dy > 0.0 { (rf + 0.5 - (dx * dx + dy * dy).sqrt()).clamp(0.0, 1.0) } else { 1.0 };
                if cov <= 0.0 {
                    continue;
                }
                // SAFETY: x and y are clipped to the DIB.
                unsafe {
                    let p = bits.add((y * bw + x) as usize);
                    *p = 0xFF00_0000 | if cov >= 1.0 { c } else { blend(*p & 0xFF_FFFF, c, cov) };
                }
            }
        }
        return;
    }
    unsafe {
        let _ = windows::Win32::Graphics::Gdi::SetDCBrushColor(dc, rgb(c));
        let ob = SelectObject(dc, GetStockObject(windows::Win32::Graphics::Gdi::DC_BRUSH));
        let op = SelectObject(dc, GetStockObject(NULL_PEN));
        let _ = RoundRect(dc, r.left, r.top, r.right + 1, r.bottom + 1, rad * 2, rad * 2);
        let _ = SelectObject(dc, op);
        let _ = SelectObject(dc, ob);
    }
}

pub(crate) fn text(dc: HDC, r: &RECT, s: &str, c: u32, f: HFONT, fmt: DRAW_TEXT_FORMAT) {
    let mut w = to_wide(s);
    text_w(dc, r, &mut w, c, f, fmt);
}

fn text_w(dc: HDC, r: &RECT, s: &mut [u16], c: u32, f: HFONT, fmt: DRAW_TEXT_FORMAT) {
    let mut other;
    let s = match crate::lang::tr16(s) {
        std::borrow::Cow::Owned(v) => {
            other = v;
            &mut other[..]
        }
        std::borrow::Cow::Borrowed(_) => s,
    };
    if s.is_empty() {
        return;
    }
    if uia::asked() {
        uia::wrote(&crate::wide::from_wide(s), area(r));
    }
    let mut rr = *r;
    unsafe {
        let old = SelectObject(dc, HGDIOBJ(f.0));
        let _ = SetTextColor(dc, rgb(c));
        let _ = SetBkMode(dc, TRANSPARENT);
        let _ = DrawTextW(dc, s, &mut rr, fmt | DT_SINGLELINE | DT_NOPREFIX);
        let _ = SelectObject(dc, old);
    }
}

pub(crate) fn text_width(dc: HDC, s: &[u16], f: HFONT) -> i32 {
    let mut sz = SIZE::default();
    let s = &*crate::lang::tr16(s);
    unsafe {
        let old = SelectObject(dc, HGDIOBJ(f.0));
        let _ = GetTextExtentPoint32W(dc, s, &mut sz);
        let _ = SelectObject(dc, old);
    }
    sz.cx
}

fn vline(dc: HDC, x: i32, y1: i32, y2: i32, c: u32) {
    fill(dc, &RECT { left: x, top: y1, right: x + 1, bottom: y2 }, c);
}

// ---- geometry ----

#[derive(Clone, Copy, Default)]
pub(crate) struct Geo {
    pub dpi: i32,
    pub cw: i32,
    pub ch: i32,
    pub tab_h: i32,
    pub nav_top: i32,
    pub nav_h: i32,
    pub cmd_top: i32,
    pub cmd_h: i32,
    pub bar_h: i32,
    pub stat_top: i32,
    pub stat_h: i32,
    /// Splitter and F4 terminal panel (same as stat_top when the panel is hidden).
    pub split_top: i32,
    pub term_top: i32,
    pub x0: i32,
    pub tab_w: i32,
}

/// Left edge of the window buttons from DWM; fallback 138 DIP.
fn caption_left(h: HWND, cw: i32, dpi: i32) -> i32 {
    let mut b = RECT::default();
    let ok = unsafe {
        DwmGetWindowAttribute(
            h,
            DWMWA_CAPTION_BUTTON_BOUNDS,
            &mut b as *mut RECT as *mut c_void,
            size_of::<RECT>() as u32,
        )
    }
    .is_ok();
    if ok && b.right > b.left {
        let mut wr = RECT::default();
        let mut pt = POINT { x: 0, y: 0 };
        unsafe {
            let _ = GetWindowRect(h, &mut wr);
            let _ = ClientToScreen(h, &mut pt);
        }
        let off = pt.x - wr.left;
        return (b.left - off).clamp(0, cw);
    }
    (cw - px(138, dpi)).max(0)
}

pub(crate) fn geo(w: &FmWin) -> Geo {
    let dpi = dpi_of(w.h);
    let mut rc = RECT::default();
    let _ = unsafe { GetClientRect(w.h, &mut rc) };
    let tab_h = px(FM_TABH_DIP, dpi);
    let nav_h = px(FM_NAVH_DIP, dpi);
    let cmd_h = px(FM_CMDH_DIP, dpi);
    let stat_h = px(FM_STATH_DIP, dpi);
    let cap_x = caption_left(w.h, rc.right, dpi);
    let x0 = px(8, dpi);
    let plus_w = px(40, dpi);
    let avail = cap_x - px(40, dpi) - x0 - plus_w;
    let n = w.tabs.n.max(1);
    let tab_w = (avail / n).clamp(px(72, dpi), px(240, dpi));
    let bar_h = tab_h + nav_h + cmd_h;
    let stat_top = (rc.bottom - stat_h).max(bar_h);
    let (split_top, term_top) = if w.term_on && !w.term.0.is_null() {
        let split = px(5, dpi);
        let avail_h = (stat_top - bar_h - split).max(0);
        let th = px(w.term_h, dpi).min(avail_h - px(120, dpi)).max(px(80, dpi).min(avail_h));
        let tt = stat_top - th;
        ((tt - split).max(bar_h), tt)
    } else {
        (stat_top, stat_top)
    };
    Geo {
        dpi,
        cw: rc.right,
        ch: rc.bottom,
        tab_h,
        nav_top: tab_h,
        nav_h,
        cmd_top: tab_h + nav_h,
        cmd_h,
        bar_h: tab_h + nav_h + cmd_h,
        stat_top,
        stat_h,
        split_top,
        term_top,
        x0,
        tab_w,
    }
}

/// Content area (IExplorerBrowser): between the top bar and the status bar.
pub(crate) fn body_rect(w: &FmWin) -> RECT {
    let g = geo(w);
    let top = g.bar_h.min(g.ch);
    // While choosing a file for another app, the Open/Cancel bar sits below the file view.
    let pick = if crate::files::win::is_dialog() { px(crate::files::picker::BAR_DIP, g.dpi) } else { 0 };
    RECT { left: 0, top, right: g.cw, bottom: (g.split_top - pick).max(top) }
}

/// Gap between the card edge and the file list, wide enough for the rounded corners to show.
const CARD_PAD_DIP: i32 = 5;
const CARD_RADIUS_DIP: i32 = 9;

/// The rounded card behind the file list: the content area minus the sidebar and the details pane.
/// Those report their width through `w.side_px` and `w.det_px` (set by fm_layout).
pub(crate) fn card_rect(w: &FmWin) -> RECT {
    let b = body_rect(w);
    let dpi = dpi_of(w.h);
    let margin = px(8, dpi);
    let left = b.left + if w.side_px > 0 { w.side_px } else { margin };
    let right = (b.right - if w.det_px > 0 { w.det_px } else { margin }).max(left);
    RECT { left, top: b.top, right, bottom: b.bottom }
}

/// Where the file list sits inside its card.
pub(crate) fn card_inner(w: &FmWin, c: &RECT) -> RECT {
    let i = px(CARD_PAD_DIP, dpi_of(w.h));
    RECT {
        left: c.left + i,
        top: c.top + i,
        right: (c.right - i).max(c.left + i),
        bottom: (c.bottom - i).max(c.top + i),
    }
}

/// Paint the visible rim of a card; the file list window covers its middle.
fn paint_card(w: &FmWin, dc: HDC, c: &RECT, p: &Pal, line: u32) {
    let inn = card_inner(w, c);
    let rad = px(CARD_RADIUS_DIP, dpi_of(w.h));
    for band in [
        RECT { left: c.left, top: c.top, right: c.right, bottom: inn.top },
        RECT { left: c.left, top: inn.bottom, right: c.right, bottom: c.bottom },
        RECT { left: c.left, top: inn.top, right: inn.left, bottom: inn.bottom },
        RECT { left: inn.right, top: inn.top, right: c.right, bottom: inn.bottom },
    ] {
        let (bw, bh) = (band.right - band.left, band.bottom - band.top);
        let Some(s) = Surface::new(bw, bh) else { continue };
        fill(s.dc, &RECT { left: 0, top: 0, right: bw, bottom: bh }, p.tabrow);
        let o = RECT {
            left: c.left - band.left,
            top: c.top - band.top,
            right: c.right - band.left,
            bottom: c.bottom - band.top,
        };
        round_fill(s.dc, &o, rad, line);
        round_fill(s.dc, &RECT { left: o.left + 1, top: o.top + 1, right: o.right - 1, bottom: o.bottom - 1 }, rad - 1, p.card);
        // SAFETY: both DCs are valid for the call.
        let _ = unsafe { BitBlt(dc, band.left, band.top, bw, bh, Some(s.dc), 0, 0, SRCCOPY) };
    }
}

/// Paint the area between the top bar and the status bar that no child window covers.
fn paint_body(w: &FmWin, dc: HDC, p: &Pal) {
    let b = body_rect(w);
    let c = card_rect(w);
    fill(dc, &RECT { left: b.left, top: b.top, right: c.left, bottom: b.bottom }, p.tabrow);
    fill(dc, &RECT { left: c.right, top: b.top, right: b.right, bottom: b.bottom }, p.tabrow);
    match crate::files::win::visible_pair(w) {
        Some((lp, _)) => {
            let (l, r) = crate::files::win::pane_rects(w, c);
            fill(dc, &RECT { left: l.right, top: c.top, right: r.left, bottom: c.bottom }, p.tabrow);
            let left_active = w.tabs.active as usize == lp;
            let acc = accent_rgb(w.accent);
            paint_card(w, dc, &l, p, if left_active { acc } else { p.card_line });
            paint_card(w, dc, &r, p, if left_active { p.card_line } else { acc });
        }
        None => paint_card(w, dc, &c, p, p.card_line),
    }
}

pub(super) fn tab_rect(g: &Geo, i: i32) -> RECT {
    let left = g.x0 + i * g.tab_w;
    RECT { left, top: px(7, g.dpi), right: left + g.tab_w - px(4, g.dpi), bottom: g.tab_h - px(1, g.dpi) }
}

pub(super) fn tab_close_rect(g: &Geo, r: &RECT) -> RECT {
    let s = px(24, g.dpi);
    let right = r.right - px(6, g.dpi);
    let top = (r.top + r.bottom - s) / 2;
    RECT { left: right - s, top, right, bottom: top + s }
}

pub(super) fn plus_rect(g: &Geo, n: i32) -> RECT {
    let left = g.x0 + n * g.tab_w + px(4, g.dpi);
    let s = px(32, g.dpi);
    let top = (px(6, g.dpi) + g.tab_h - s) / 2;
    RECT { left: left - px(2, g.dpi), top, right: left - px(2, g.dpi) + s, bottom: top + s }
}

fn row_box(g: &Geo, top: i32, h: i32) -> (i32, i32) {
    let bh = px(32, g.dpi);
    let t = top + (h - bh) / 2;
    (t, t + bh)
}

pub(super) fn nav_rect(g: &Geo, i: i32) -> RECT {
    let (t, b) = row_box(g, g.nav_top, g.nav_h);
    let w = px(36, g.dpi);
    let left = px(8, g.dpi) + i * (w + px(4, g.dpi));
    RECT { left, top: t, right: left + w, bottom: b }
}

pub(crate) fn search_box(g: &Geo) -> RECT {
    let (t, b) = row_box(g, g.nav_top, g.nav_h);
    let width = (g.cw / 4).clamp(px(200, g.dpi), px(320, g.dpi));
    let right = g.cw - px(12, g.dpi);
    RECT { left: (right - width).max(0), top: t, right, bottom: b }
}

/// The magnifier button at the right end of the search box.
pub(crate) fn find_rect(g: &Geo) -> RECT {
    let b = search_box(g);
    let m = px(3, g.dpi);
    RECT { left: b.right - px(32, g.dpi), top: b.top + m, right: b.right - m, bottom: b.bottom - m }
}

pub(crate) fn addr_box(g: &Geo) -> RECT {
    let (t, b) = row_box(g, g.nav_top, g.nav_h);
    let left = nav_rect(g, 3).right + px(8, g.dpi);
    let right = (search_box(g).left - px(8, g.dpi)).max(left);
    RECT { left, top: t, right, bottom: b }
}

/// EDIT control box inside the address or search box (text vertically centered).
pub(crate) fn edit_rect(g: &Geo, boxr: &RECT, right_pad_dip: i32) -> RECT {
    let h = px(20, g.dpi);
    let top = (boxr.top + boxr.bottom - h) / 2;
    RECT {
        left: boxr.left + px(10, g.dpi),
        top,
        right: (boxr.right - px(right_pad_dip, g.dpi)).max(boxr.left + px(10, g.dpi)),
        bottom: top + h,
    }
}

/// Toolbar density: 0 = all labels, 1 = Details as an icon, 2 = Sort and View as icons too.
fn cmd_level(g: &Geo) -> i32 {
    let left: i32 = (0..=CMD_MORE as usize).map(|k| CMD_W_DIP[k] + 2 + if CMD_SEP_AFTER[k] { 15 } else { 0 }).sum();
    let room = g.cw * 96 / g.dpi.max(96) - 12 - left - 24;
    if room >= CMD_W_DIP[CMD_DETAILS as usize] {
        0
    } else if room >= CMD_ICON_DIP {
        1
    } else {
        2
    }
}

const CMD_ICON_DIP: i32 = 38;

/// Width of command `c` in DIP at the current density.
fn cmd_w(g: &Geo, c: usize) -> i32 {
    match cmd_level(g) {
        1 | 2 if c == CMD_DETAILS as usize => CMD_ICON_DIP,
        2 if c == 6 || c == 7 => 54,
        _ => CMD_W_DIP[c],
    }
}

pub(super) fn cmd_rect_g(g: &Geo, c: usize, tags_bar: bool) -> RECT {
    let (t, b) = row_box(g, g.cmd_top, g.cmd_h);
    if c == CMD_DETAILS as usize {
        let bw = px(cmd_w(g, c), g.dpi);
        let right = g.cw - px(12, g.dpi);
        return RECT { left: right - bw, top: t, right, bottom: b };
    }
    if c == CMD_TAGS as usize {
        if !tags_bar {
            return RECT::default();
        }
        let det = cmd_rect_g(g, CMD_DETAILS as usize, tags_bar);
        let bw = px(cmd_w(g, c), g.dpi);
        let right = det.left - px(8, g.dpi);
        let left_end = cmd_rect_g(g, CMD_MORE as usize, tags_bar).right + px(14, g.dpi);
        if right - bw < left_end {
            return RECT::default();
        }
        return RECT { left: right - bw, top: t, right, bottom: b };
    }
    let mut left = px(12, g.dpi);
    for k in 0..c {
        left += px(cmd_w(g, k), g.dpi) + px(2, g.dpi);
        if CMD_SEP_AFTER[k] {
            left += px(15, g.dpi);
        }
    }
    RECT { left, top: t, right: left + px(cmd_w(g, c), g.dpi), bottom: b }
}

/// Box of command button c (for popup menu placement).
pub(crate) fn cmd_rect(w: &FmWin, c: usize) -> RECT {
    cmd_rect_g(&geo(w), c.min(CMD_N - 1), w.tags_bar)
}

pub(super) fn view_btn_rect(g: &Geo, i: i32) -> RECT {
    let bw = px(28, g.dpi);
    let bh = px(22, g.dpi);
    let top = g.stat_top + (g.stat_h - bh) / 2;
    let right = g.cw - px(8, g.dpi) - (1 - i) * (bw + px(2, g.dpi));
    RECT { left: right - bw, top, right, bottom: top + bh }
}

/// Terminal panel button (Ctrl+Shift+`) in the status bar, left of the view buttons.
pub(super) fn term_btn_rect(g: &Geo) -> RECT {
    let v = view_btn_rect(g, 0);
    let bw = v.right - v.left;
    let right = v.left - px(10, g.dpi);
    RECT { left: right - bw, top: v.top, right, bottom: v.bottom }
}

/// Zoom slider (icon size) in the status bar, left of the terminal button.
pub(super) fn zoom_rect(g: &Geo) -> RECT {
    let t = term_btn_rect(g);
    let right = t.left - px(12, g.dpi);
    RECT { left: right - px(110, g.dpi), top: t.top, right, bottom: t.bottom }
}

/// How far the way of the slider ends before its place does.
pub(super) fn zoom_pad(g: &Geo) -> i32 {
    px(6, g.dpi)
}

/// Whether button `c` of the bar can be used now.
pub(super) fn cmd_on(w: &FmWin, c: i32) -> bool {
    matches!(c, CMD_MORE | CMD_TAGS | CMD_DETAILS) || w12_fm_cmd_enabled(c, w.has_sel)
}

/// Slider position 0..1 under x.
pub(crate) fn zoom_t_at(w: &FmWin, x: i32) -> f32 {
    let g = geo(w);
    let r = zoom_rect(&g);
    let pad = zoom_pad(&g);
    ((x - r.left - pad) as f32 / (r.right - r.left - 2 * pad).max(1) as f32).clamp(0.0, 1.0)
}

// ---- hit testing ----

pub(crate) fn hit_test(w: &FmWin, x: i32, y: i32) -> FmHit {
    let mut hit = FmHit { kind: FM_HIT_NONE, index: -1 };
    if y < 0 {
        return hit;
    }
    let g = geo(w);
    if y < g.tab_h {
        let n = w.tabs.n.clamp(0, w.tab.len() as i32);
        for i in 0..n {
            let r = tab_rect(&g, i);
            if inside(&r, x, y) {
                hit.index = i;
                hit.kind = if inside(&tab_close_rect(&g, &r), x, y) { FM_HIT_TABCLOSE } else { FM_HIT_TAB };
                return hit;
            }
        }
        if inside(&plus_rect(&g, n), x, y) {
            hit.kind = FM_HIT_PLUS;
        }
        return hit;
    }
    if y < g.cmd_top {
        for i in 0..4 {
            if inside(&nav_rect(&g, i), x, y) {
                hit.kind = FM_HIT_NAV;
                hit.index = i;
                return hit;
            }
        }
        if inside(&find_rect(&g), x, y) {
            hit.kind = FM_HIT_FIND;
            hit.index = 0;
            return hit;
        }
        if !w.editing && inside(&addr_box(&g), x, y) {
            for (idx, r) in &w.chev_rects {
                if inside(r, x, y) {
                    hit.kind = FM_HIT_CHEV;
                    hit.index = *idx;
                    return hit;
                }
            }
            for (idx, r) in &w.crumb_rects {
                if inside(r, x, y) {
                    hit.kind = FM_HIT_CRUMB;
                    hit.index = *idx;
                    return hit;
                }
            }
            hit.kind = FM_HIT_ADDR;
        }
        return hit;
    }
    if y < g.bar_h {
        for c in 0..CMD_N {
            let r = cmd_rect_g(&g, c, w.tags_bar);
            if r.right > r.left && inside(&r, x, y) {
                hit.kind = FM_HIT_CMD;
                hit.index = c as i32;
                return hit;
            }
        }
        return hit;
    }
    if g.term_top > g.split_top && y >= g.split_top && y < g.term_top {
        hit.kind = FM_HIT_SPLIT;
        return hit;
    }
    if y >= g.stat_top {
        if inside(&term_btn_rect(&g), x, y) {
            hit.kind = FM_HIT_TERMBTN;
            return hit;
        }
        if inside(&zoom_rect(&g), x, y) {
            hit.kind = FM_HIT_ZOOM;
            return hit;
        }
        for i in 0..2 {
            if inside(&view_btn_rect(&g, i), x, y) {
                hit.kind = FM_HIT_VIEWBTN;
                hit.index = i;
                return hit;
            }
        }
    }
    hit
}

pub(crate) fn update_tip(w: &FmWin, hit: FmHit) {
    if w.tip.0.is_null() {
        return;
    }
    let s: &str = match hit.kind {
        FM_HIT_NAV => NAV_TIP[hit.index.clamp(0, 3) as usize],
        FM_HIT_CMD => CMD_TIP2[hit.index.clamp(0, CMD_N as i32 - 1) as usize],
        FM_HIT_PLUS => "New tab (Ctrl+T)",
        FM_HIT_TABCLOSE => "Close tab (Ctrl+W)",
        FM_HIT_VIEWBTN => VIEW_TIP[hit.index.clamp(0, 1) as usize],
        FM_HIT_TERMBTN => "Terminal (Ctrl+Shift+`)",
        FM_HIT_ADDR => "Edit address (Ctrl+L)",
        FM_HIT_FIND => "Search filters (Ctrl+F)",
        FM_HIT_ZOOM => "Icon size (drag, or Ctrl+scroll)",
        _ => "",
    };
    let mut buf = to_wide_z(s);
    let ti = TTTOOLINFOW {
        cbSize: size_of::<TTTOOLINFOW>() as u32,
        hwnd: w.h,
        uId: FM_TOOL_ID,
        lpszText: windows::core::PWSTR(buf.as_mut_ptr()),
        ..Default::default()
    };
    unsafe {
        SendMessageW(w.tip, TTM_UPDATETIPTEXTW, None, Some(LPARAM(&ti as *const TTTOOLINFOW as isize)));
    }
}

pub(crate) fn set_hot(w: &mut FmWin, hit: FmHit) {
    if hit == w.hot {
        return;
    }
    w.hot = hit;
    update_tip(w, hit);
    unsafe {
        let _ = InvalidateRect(Some(w.h), None, false);
    }
}

// ---- window frame (tabs in the title bar) ----

fn frame_y(h: HWND) -> i32 {
    let dpi = dpi_of(h) as u32;
    unsafe { GetSystemMetricsForDpi(SM_CYFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi) }
}

/// WM_NCCALCSIZE: remove the built-in title bar; the left/right/bottom borders stay from the system.
pub(crate) unsafe fn nc_calcsize(h: HWND, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
    if wp.0 == 0 || lp.0 == 0 {
        return None;
    }
    let p = lp.0 as *mut NCCALCSIZE_PARAMS;
    let top = (*p).rgrc[0].top;
    let r = DefWindowProcW(h, WM_NCCALCSIZE, wp, lp);
    (*p).rgrc[0].top = top;
    if IsZoomed(h).as_bool() {
        (*p).rgrc[0].top += frame_y(h);
    }
    Some(r)
}

/// Window button at screen point (sx, sy): HTMINBUTTON / HTMAXBUTTON / HTCLOSE, from the DWM button bounds.
/// 2026-11-24: DwmDefWindowProc returns HTCAPTION over the buttons (measured while maximized),
/// so button clicks had no effect. The bounds are split into three equal widths (min, max, close), like Windows Terminal.
pub(crate) fn caption_button_at(h: HWND, sx: i32, sy: i32) -> Option<u32> {
    let rects = cap_rects(h)?;
    let mut pt = POINT { x: sx, y: sy };
    let _ = unsafe { ScreenToClient(h, &mut pt) };
    // Negative y (top screen edge while maximized, or the top frame) still hits the buttons.
    let i = rects.iter().position(|r| pt.x >= r.left && pt.x < r.right && pt.y < r.bottom)?;
    Some([HTMINBUTTON, HTMAXBUTTON, HTCLOSE][i])
}

// ---- custom-drawn window buttons ----
// DWM buttons get no hover/press (DwmDefWindowProc does not recognize them), so the buttons are drawn here
// width from the DWM button bounds, as tall as the tab row, highlight fades in ~100 ms.

/// Window button fade animation timer.
pub(crate) const FM_TIMER_CAP: usize = 0xCA9;

struct CapAnim {
    h: isize,
    hot: u32,
    press: u32,
    a: [f32; 3],
    last: std::time::Instant,
}

thread_local! {
    static CAP_ANIM: std::cell::RefCell<Vec<CapAnim>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn ht_index(ht: u32) -> Option<usize> {
    match ht {
        HTMINBUTTON => Some(0),
        HTMAXBUTTON => Some(1),
        HTCLOSE => Some(2),
        _ => None,
    }
}

/// Min/max/close button boxes in client coordinates.
fn cap_rects(h: HWND) -> Option<[RECT; 3]> {
    let mut rc = RECT::default();
    let _ = unsafe { GetClientRect(h, &mut rc) };
    let dpi = dpi_of(h);
    let left = caption_left(h, rc.right, dpi);
    let bottom = px(FM_TABH_DIP, dpi);
    let w3 = (rc.right - left) / 3;
    if w3 <= 0 {
        return None;
    }
    let r = |i: i32| RECT {
        left: left + w3 * i,
        top: 0,
        right: if i == 2 { rc.right } else { left + w3 * (i + 1) },
        bottom,
    };
    Some([r(0), r(1), r(2)])
}

fn cap_invalidate(h: HWND) {
    if let Some(r) = cap_rects(h) {
        let u = RECT { left: r[0].left, top: 0, right: r[2].right, bottom: r[0].bottom };
        let _ = unsafe { InvalidateRect(Some(h), Some(&u), false) };
    }
}

fn cap_with<R>(h: HWND, f: impl FnOnce(&mut CapAnim) -> R) -> R {
    CAP_ANIM.with(|v| {
        let mut v = v.borrow_mut();
        let i = match v.iter().position(|c| c.h == h.0 as isize) {
            Some(i) => i,
            None => {
                v.push(CapAnim { h: h.0 as isize, hot: 0, press: 0, a: [0.0; 3], last: std::time::Instant::now() });
                v.len() - 1
            }
        };
        f(&mut v[i])
    })
}

/// The button under the cursor changed (0 = none): start the fade animation.
pub(crate) fn cap_set_hot(h: HWND, ht: u32) {
    let ht = if ht_index(ht).is_some() { ht } else { 0 };
    let changed = cap_with(h, |c| {
        if c.hot == ht {
            return false;
        }
        c.hot = ht;
        if ht == 0 {
            c.press = 0;
        }
        c.last = std::time::Instant::now();
        true
    });
    if changed {
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::SetTimer(Some(h), FM_TIMER_CAP, 15, None);
        }
        cap_invalidate(h);
    }
}

/// Animation step: highlight goes toward 1 (active button) or 0 (others). The timer stops when done.
pub(crate) fn cap_tick(h: HWND) {
    let done = cap_with(h, |c| {
        let now = std::time::Instant::now();
        let dt = now.duration_since(c.last).as_secs_f32();
        c.last = now;
        let mut done = true;
        for i in 0..3 {
            let target = if ht_index(c.hot) == Some(i) { 1.0 } else { 0.0 };
            // Appears in 83 ms, disappears in 167 ms (Fluent's "fast" and "normal" curves).
            let step = dt / if target > c.a[i] { 0.083 } else { 0.167 };
            c.a[i] = if target > c.a[i] { (c.a[i] + step).min(1.0) } else { (c.a[i] - step).max(0.0) };
            if (c.a[i] - target).abs() > f32::EPSILON {
                done = false;
            }
        }
        done
    });
    if done {
        let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::KillTimer(Some(h), FM_TIMER_CAP) };
    }
    cap_invalidate(h);
}

pub(crate) fn cap_forget(h: HWND) {
    CAP_ANIM.with(|v| {
        let mut v = v.borrow_mut();
        v.retain(|c| c.h != h.0 as isize);
        if v.is_empty() {
            CHROME_CACHE.with(|c| c.borrow_mut().clear_all());
        }
    });
}

pub(crate) fn cap_refresh(h: HWND) {
    cap_invalidate(h);
}

pub(crate) fn blend(a: u32, b: u32, t: f32) -> u32 {
    let t = t.clamp(0.0, 1.0);
    let ch = |s: u32| {
        let x = ((a >> s) & 0xFF) as f32;
        let y = ((b >> s) & 0xFF) as f32;
        ((x + (y - x) * t).round() as u32) << s
    };
    ch(16) | ch(8) | ch(0)
}

/// Draw the three window buttons on the top bar DIB (unified icon-only semantic hover:
/// `-` amber-orange, `[]` green over subtle Windows hover tint, `x` classic Windows red hover box + white glyph.
fn paint_caption(h: HWND, dc: HDC, dark: bool, p: &Pal, f: &Fonts) {
    let Some(rects) = cap_rects(h) else { return };
    let (hot, press, a) = cap_with(h, |c| (c.hot, c.press, c.a));
    let active = unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() } == h;
    let zoomed = unsafe { IsZoomed(h) }.as_bool();
    let glyph_base = if active { p.text } else { p.dim };
    let pack_rgb = |(r, g, b): (u8, u8, u8)| ((r as u32) << 16) | ((g as u32) << 8) | (b as u32);
    let hover_cols = [
        pack_rgb(aether_ui::caption::MIN_HOVER_RGB),
        pack_rgb(aether_ui::caption::MAX_HOVER_RGB),
        pack_rgb(aether_ui::caption::CLOSE_HOVER_RGB),
    ];
    let soft_target = if dark { 0xFFFFFF } else { 0x000000 };
    let soft_strength = if dark { 0.10 } else { 0.06 };
    for (i, r) in rects.iter().enumerate() {
        let ht = [HTMINBUTTON, HTMAXBUTTON, HTCLOSE][i];
        let pressed = press == ht && hot == ht;
        let (bg, fg) = if i == 2 {
            let k = if pressed { 1.0 } else { a[i] };
            let bg = blend(p.tabrow, hover_cols[2], k);
            let fg = blend(glyph_base, 0xFFFFFF, k);
            (bg, fg)
        } else {
            let k = if pressed { 1.0 } else { a[i] };
            let bg = blend(p.tabrow, soft_target, soft_strength * k);
            let fg = if pressed {
                blend(hover_cols[i], glyph_base, 0.22)
            } else {
                blend(glyph_base, hover_cols[i], a[i])
            };
            (bg, fg)
        };
        fill(dc, r, bg);
        let glyph = match i {
            0 => "\u{E921}",
            1 if zoomed => "\u{E923}",
            1 => "\u{E922}",
            _ => "\u{E8BB}",
        };
        text(dc, r, glyph, fg, f.small, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
    }
}

/// WM_NCLBUTTONDOWN/UP/DBLCLK: the command runs when released over the same button. None = not a button.
pub(crate) unsafe fn nc_caption_button(h: HWND, msg: u32, wp: WPARAM) -> Option<LRESULT> {
    let ht = wp.0 as u32;
    if msg == WM_NCLBUTTONUP {
        // The press is always released, also when the mouse button is released outside the button.
        let pressed = cap_with(h, |c| std::mem::replace(&mut c.press, 0));
        if pressed != 0 {
            cap_invalidate(h);
        }
        if ht_index(ht).is_none() {
            return None;
        }
        if pressed == ht {
            let cmd = match ht {
                HTMINBUTTON => SC_MINIMIZE,
                HTMAXBUTTON if IsZoomed(h).as_bool() => SC_RESTORE,
                HTMAXBUTTON => SC_MAXIMIZE,
                _ => SC_CLOSE,
            };
            let _ = PostMessageW(Some(h), WM_SYSCOMMAND, WPARAM(cmd as usize), LPARAM(0));
        }
        return Some(LRESULT(0));
    }
    if ht_index(ht).is_none() || !matches!(msg, WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK) {
        return None;
    }
    cap_with(h, |c| {
        c.hot = ht;
        c.press = ht;
    });
    cap_invalidate(h);
    Some(LRESULT(0))
}

/// WM_NCHITTEST (after DwmDefWindowProc handles the window buttons): top edge, empty tab row area = caption.
pub(crate) unsafe fn nc_hittest(h: HWND, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let sx = (lp.0 & 0xFFFF) as u16 as i16 as i32;
    let sy = ((lp.0 >> 16) & 0xFFFF) as u16 as i16 as i32;
    if let Some(ht) = caption_button_at(h, sx, sy) {
        return LRESULT(ht as isize);
    }
    let r = DefWindowProcW(h, WM_NCHITTEST, wp, lp);
    if r.0 != HTCLIENT as isize {
        return r;
    }
    let mut pt = POINT { x: (lp.0 & 0xFFFF) as u16 as i16 as i32, y: ((lp.0 >> 16) & 0xFFFF) as u16 as i16 as i32 };
    let _ = ScreenToClient(h, &mut pt);
    let mut rc = RECT::default();
    let _ = GetClientRect(h, &mut rc);
    if !IsZoomed(h).as_bool() {
        let fy = frame_y(h);
        if pt.y < fy {
            if pt.x < fy * 2 {
                return LRESULT(HTTOPLEFT as isize);
            }
            if pt.x >= rc.right - fy * 2 {
                return LRESULT(HTTOPRIGHT as isize);
            }
            return LRESULT(HTTOP as isize);
        }
    }
    if fm_with_win(h, |w| {
        let g = geo(w);
        pt.y < g.tab_h && hit_test(w, pt.x, pt.y).kind == FM_HIT_NONE
    })
    .unwrap_or(false)
    {
        return LRESULT(HTCAPTION as isize);
    }
    LRESULT(HTCLIENT as isize)
}

/// Extend the DWM frame by the tab row height so the window buttons appear there.
pub(crate) fn extend_frame(h: HWND) {
    let m = MARGINS { cxLeftWidth: 0, cxRightWidth: 0, cyTopHeight: px(FM_TABH_DIP, dpi_of(h)), cyBottomHeight: 0 };
    let _ = unsafe { DwmExtendFrameIntoClientArea(h, &m) };
}

// ---- breadcrumb ----

/// Rebuild the breadcrumb segments from the active tab's PIDL (the Desktop root is left out, unless the folder is the Desktop itself).
pub(crate) fn crumbs_refresh(w: &mut FmWin) {
    w.crumbs.clear();
    w.crumb_rects.clear();
    let cur = match fm_active(w) {
        Some(t) => t.cur,
        None => return,
    };
    if cur.is_null() {
        return;
    }
    let p = unsafe { ILClone(cur) };
    if p.is_null() {
        return;
    }
    let mut names: Vec<Vec<u16>> = Vec::new();
    loop {
        if names.len() >= 32 {
            break;
        }
        match unsafe { SHGetNameFromIDList(p, SIGDN_NORMALDISPLAY) } {
            Ok(n) => {
                let mut v = Vec::new();
                let mut i = 0usize;
                // SAFETY: n is a NUL-terminated PWSTR from the Shell.
                unsafe {
                    while *n.0.add(i) != 0 {
                        v.push(*n.0.add(i));
                        i += 1;
                    }
                    CoTaskMemFree(Some(n.0 as *const c_void));
                }
                names.push(v);
            }
            Err(_) => names.push(Vec::new()),
        }
        // SAFETY: p is a valid PIDL from ILClone.
        if unsafe { (*p).mkid.cb } == 0 {
            break;
        }
        if !unsafe { ILRemoveLastID(Some(p)) }.as_bool() {
            break;
        }
        // SAFETY: every id list has at least a length.
        if unsafe { (*p).mkid.cb } == 0 {
            break;
        }
    }
    free_pidl(p);
    names.reverse();
    // Inside the Tags root the breadcrumb reads "Tags › <tag>" instead of the AppData path.
    let mut buf = [0u16; 260];
    if unsafe { windows::Win32::UI::Shell::SHGetPathFromIDListW(cur, &mut buf) }.as_bool() {
        let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        if let Some(t) = crate::files::tags::crumb_names(&String::from_utf16_lossy(&buf[..n])) {
            names = t.iter().map(|s| s.encode_utf16().collect()).collect();
        }
    }
    w.crumbs = names;
}

/// Click on breadcrumb segment `idx`: go up to the matching ancestor.
/// Folder behind breadcrumb `idx` (parsing name), for drops onto the address bar.
pub(crate) fn crumb_path(w: &FmWin, idx: i32) -> Option<String> {
    use windows::Win32::UI::Shell::SIGDN_DESKTOPABSOLUTEPARSING;
    let ups = w.crumbs.len() as i32 - 1 - idx;
    let cur = w.tab.get(usize::try_from(w.tabs.active).ok()?)?.cur;
    if idx < 0 || ups < 0 || cur.is_null() {
        return None;
    }
    // SAFETY: works on a private copy of the tab's PIDL; the name is freed after it is copied.
    unsafe {
        let p = ILClone(cur);
        if p.is_null() {
            return None;
        }
        let ok = (0..ups).all(|_| ILRemoveLastID(Some(p)).as_bool());
        let name = if ok { SHGetNameFromIDList(p, SIGDN_DESKTOPABSOLUTEPARSING).ok() } else { None };
        free_pidl(p);
        name.map(|n| {
            let s = String::from_utf16_lossy(n.as_wide());
            CoTaskMemFree(Some(n.0 as *const c_void));
            s
        })
    }
}

/// Show or hide the address edit box (typing mode) on top of the breadcrumb.
pub(crate) fn addr_edit(w: &mut FmWin, on: bool) {
    if w.addr.0.is_null() {
        return;
    }
    if w.editing != on {
        w.editing = on;
        unsafe {
            let _ = ShowWindow(w.addr, if on { SW_SHOW } else { SW_HIDE });
        }
    }
    if on {
        unsafe {
            let _ = SetFocus(Some(w.addr));
            let _ = SendMessageW(w.addr, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
        }
    }
    unsafe {
        let _ = InvalidateRect(Some(w.h), None, false);
    }
}

// ---- drawing ----

#[derive(Clone, Copy)]
struct Fonts {
    ui: HFONT,
    ui_semi: HFONT,
    icon: HFONT,
    nav: HFONT,
    small: HFONT,
    /// Status bar and search glyphs.
    tiny: HFONT,
}

struct ChromeCache {
    dpi: i32,
    fonts: Option<Fonts>,
    top_dc: HDC,
    top_dib: windows::Win32::Graphics::Gdi::HBITMAP,
    top_old: HGDIOBJ,
    top_bits: *mut c_void,
    top_w: i32,
    top_h: i32,
    stat_dc: HDC,
    stat_bmp: windows::Win32::Graphics::Gdi::HBITMAP,
    stat_old: HGDIOBJ,
    stat_bits: *mut c_void,
    stat_w: i32,
    stat_h: i32,
}

impl ChromeCache {
    const fn empty() -> Self {
        Self {
            dpi: 0,
            fonts: None,
            top_dc: HDC(std::ptr::null_mut()),
            top_dib: windows::Win32::Graphics::Gdi::HBITMAP(std::ptr::null_mut()),
            top_old: HGDIOBJ(std::ptr::null_mut()),
            top_bits: std::ptr::null_mut(),
            top_w: 0,
            top_h: 0,
            stat_dc: HDC(std::ptr::null_mut()),
            stat_bmp: windows::Win32::Graphics::Gdi::HBITMAP(std::ptr::null_mut()),
            stat_old: HGDIOBJ(std::ptr::null_mut()),
            stat_bits: std::ptr::null_mut(),
            stat_w: 0,
            stat_h: 0,
        }
    }

    fn fonts_for(&mut self, dpi: i32) -> Fonts {
        if self.dpi == dpi {
            if let Some(f) = self.fonts {
                return f;
            }
        }
        if let Some(old) = self.fonts.take() {
            fonts_free(&old);
        }
        let f = fonts(dpi);
        self.dpi = dpi;
        self.fonts = Some(f);
        f
    }

    fn ensure_top(&mut self, dc: HDC, w: i32, h: i32) -> Option<(HDC, *mut c_void)> {
        if self.top_w == w && self.top_h == h && !self.top_dc.0.is_null() && !self.top_bits.is_null() {
            return Some((self.top_dc, self.top_bits));
        }
        self.free_top();
        let mut bi: BITMAPINFO = unsafe { zeroed() };
        bi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        bi.bmiHeader.biWidth = w;
        bi.bmiHeader.biHeight = -h;
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        bi.bmiHeader.biCompression = BI_RGB.0;
        let mut bits: *mut c_void = std::ptr::null_mut();
        let dib = unsafe { CreateDIBSection(Some(dc), &bi, DIB_RGB_COLORS, &mut bits, None, 0) }.ok()?;
        if dib.0.is_null() || bits.is_null() {
            return None;
        }
        let mem = unsafe { CreateCompatibleDC(Some(dc)) };
        if mem.0.is_null() {
            unsafe { let _ = DeleteObject(HGDIOBJ(dib.0)); }
            return None;
        }
        let old = unsafe { SelectObject(mem, HGDIOBJ(dib.0)) };
        self.top_dc = mem;
        self.top_dib = dib;
        self.top_old = old;
        self.top_bits = bits;
        self.top_w = w;
        self.top_h = h;
        Some((mem, bits))
    }

    fn ensure_stat(&mut self, dc: HDC, w: i32, h: i32) -> Option<(HDC, *mut c_void)> {
        if self.stat_w == w && self.stat_h == h && !self.stat_dc.0.is_null() && !self.stat_bits.is_null() {
            return Some((self.stat_dc, self.stat_bits));
        }
        self.free_stat();
        let mut bi: BITMAPINFO = unsafe { zeroed() };
        bi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        bi.bmiHeader.biWidth = w;
        bi.bmiHeader.biHeight = -h;
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        bi.bmiHeader.biCompression = BI_RGB.0;
        let mut bits: *mut c_void = std::ptr::null_mut();
        let dib = unsafe { CreateDIBSection(Some(dc), &bi, DIB_RGB_COLORS, &mut bits, None, 0) }.ok()?;
        if dib.0.is_null() || bits.is_null() {
            return None;
        }
        let mem = unsafe { CreateCompatibleDC(Some(dc)) };
        if mem.0.is_null() {
            unsafe { let _ = DeleteObject(HGDIOBJ(dib.0)); }
            return None;
        }
        let old = unsafe { SelectObject(mem, HGDIOBJ(dib.0)) };
        self.stat_dc = mem;
        self.stat_bmp = dib;
        self.stat_old = old;
        self.stat_bits = bits;
        self.stat_w = w;
        self.stat_h = h;
        Some((mem, bits))
    }

    fn free_top(&mut self) {
        if !self.top_dc.0.is_null() {
            unsafe {
                let _ = SelectObject(self.top_dc, self.top_old);
                let _ = DeleteObject(HGDIOBJ(self.top_dib.0));
                let _ = DeleteDC(self.top_dc);
            }
        }
        self.top_dc = HDC(std::ptr::null_mut());
        self.top_dib = windows::Win32::Graphics::Gdi::HBITMAP(std::ptr::null_mut());
        self.top_old = HGDIOBJ(std::ptr::null_mut());
        self.top_bits = std::ptr::null_mut();
        self.top_w = 0;
        self.top_h = 0;
    }

    fn free_stat(&mut self) {
        if !self.stat_dc.0.is_null() {
            unsafe {
                let _ = SelectObject(self.stat_dc, self.stat_old);
                let _ = DeleteObject(HGDIOBJ(self.stat_bmp.0));
                let _ = DeleteDC(self.stat_dc);
            }
        }
        self.stat_dc = HDC(std::ptr::null_mut());
        self.stat_bmp = windows::Win32::Graphics::Gdi::HBITMAP(std::ptr::null_mut());
        self.stat_old = HGDIOBJ(std::ptr::null_mut());
        self.stat_bits = std::ptr::null_mut();
        self.stat_w = 0;
        self.stat_h = 0;
    }

    fn clear_all(&mut self) {
        self.free_top();
        self.free_stat();
        if let Some(f) = self.fonts.take() {
            fonts_free(&f);
        }
        self.dpi = 0;
    }
}

impl Drop for ChromeCache {
    fn drop(&mut self) {
        self.clear_all();
    }
}

thread_local! {
    static CHROME_CACHE: std::cell::RefCell<ChromeCache> = const { std::cell::RefCell::new(ChromeCache::empty()) };
}

fn fonts(dpi: i32) -> Fonts {
    Fonts {
        ui: font(dpi, 9, "Segoe UI Variable Text"),
        ui_semi: font_w(dpi, 9, "Segoe UI Variable Text", 600),
        tiny: font(dpi, 9, ICON_FACE),
        icon: font(dpi, 12, ICON_FACE),
        nav: font(dpi, 11, ICON_FACE),
        small: font(dpi, 7, ICON_FACE),
    }
}

fn fonts_free(f: &Fonts) {
    // SAFETY: every HFONT in `Fonts` was created by `CreateFontW` in `fonts()` and is no longer selected.
    unsafe {
        for h in [f.ui, f.ui_semi, f.icon, f.nav, f.small, f.tiny] {
            let _ = DeleteObject(HGDIOBJ(h.0));
        }
    }
}

fn draw_icon(w: &FmWin, dc: HDC, idx: i32, x: i32, y: i32) {
    if idx < 0 || w.himl == 0 {
        return;
    }
    let _ = unsafe { ImageList_Draw(HIMAGELIST(w.himl), idx, dc, x, y, ILD_TRANSPARENT) };
}

fn btn_fill(dc: HDC, r: &RECT, hot: bool, pressed: bool, p: &Pal, dpi: i32) {
    if hot && pressed {
        round_fill(dc, r, px(6, dpi), p.press);
    } else if hot {
        round_fill(dc, r, px(6, dpi), p.hover);
    }
}

fn paint_tabs(w: &FmWin, dc: HDC, g: &Geo, p: &Pal, f: &Fonts) {
    let _raw = crate::lang::raw();
    let n = w.tabs.n.clamp(0, w.tab.len() as i32);
    let is_hot = |i: i32| (w.hot.kind == FM_HIT_TAB || w.hot.kind == FM_HIT_TABCLOSE) && w.hot.index == i;
    let icon_sz = px(16, g.dpi);
    let drag_float: Option<(i32, i32)> = w.tab_drag.and_then(|td| {
        (td.phase == crate::files::state::FmTabDragPhase::Reorder && td.moved && w.drag_tab >= 0 && w.drag_tab < n)
            .then_some((w.drag_tab, td.cursor_x - td.grab_x))
    });

    let draw_one = |i: i32, r: RECT, lifted: bool| {
        let active = i == w.tabs.active || lifted;
        let hot = is_hot(i) && !lifted;
        let acc = accent_rgb(w.accent);
        if active {
            let rim = if lifted { acc } else { p.box_line };
            round_fill(dc, &r, px(8, g.dpi), rim);
            let inner = RECT { left: r.left + 1, top: r.top + 1, right: r.right - 1, bottom: r.bottom - 1 };
            round_fill(dc, &inner, px(8, g.dpi) - 1, p.box_fill);
            let ind_w = px(20, g.dpi).min(((r.right - r.left) / 3).max(px(10, g.dpi)));
            let ind_x = (r.left + r.right - ind_w) / 2;
            let ind_h = px(2, g.dpi).max(2);
            round_fill(
                dc,
                &RECT { left: ind_x, top: r.bottom - ind_h - px(1, g.dpi), right: ind_x + ind_w, bottom: r.bottom - px(1, g.dpi) },
                px(1, g.dpi).max(1),
                acc,
            );
        } else if hot {
            round_fill(dc, &r, px(8, g.dpi), p.tab_hover);
        }
        let cy = (r.top + r.bottom) / 2;
        let ix = r.left + px(12, g.dpi);
        draw_icon(w, dc, w.tab[i as usize].icon, ix, cy - icon_sz / 2);
        let cr = tab_close_rect(g, &r);
        let show_close = active || hot;
        let tr = RECT {
            left: ix + icon_sz + px(8, g.dpi),
            top: r.top,
            right: if show_close { cr.left - px(2, g.dpi) } else { r.right - px(8, g.dpi) },
            bottom: r.bottom,
        };
        let mut title = {
            let t = &w.tab[i as usize].title;
            let k = t.iter().position(|&c| c == 0).unwrap_or(t.len());
            if k == 0 {
                to_wide("New tab")
            } else {
                t[..k].to_vec()
            }
        };
        text_w(
            dc,
            &tr,
            &mut title,
            if active { p.text } else { p.sub },
            if active { f.ui_semi } else { f.ui },
            DT_LEFT | DT_VCENTER | DT_END_ELLIPSIS,
        );
        if show_close {
            let close_hot = w.hot.kind == FM_HIT_TABCLOSE && w.hot.index == i && !lifted;
            let close_press = w.press.kind == FM_HIT_TABCLOSE && w.press.index == i && !lifted;
            if close_hot {
                round_fill(dc, &cr, px(5, g.dpi), if close_press { p.press } else { p.hover });
            }
            text(dc, &cr, "\u{E711}", if close_hot { p.text } else { p.sub }, f.small, DT_CENTER | DT_VCENTER);
        }
        if !lifted {
            let next_plain = i + 1 < n
                && i + 1 != w.tabs.active
                && !is_hot(i + 1)
                && drag_float.is_none_or(|(di, _)| di != i + 1);
            if !active && !hot && next_plain {
                vline(dc, r.right + px(2, g.dpi), cy - px(8, g.dpi), cy + px(8, g.dpi), p.sep);
            }
        }
    };

    // Pass 1: draw non-dragged tabs at their smoothly animated slot positions.
    for i in 0..n {
        if drag_float.is_some_and(|(di, _)| di == i) {
            continue;
        }
        let mut r = tab_rect(g, i);
        let off = w.tab_slide[i as usize].round() as i32;
        r.left += off;
        r.right += off;
        draw_one(i, r, false);
    }

    let pr = plus_rect(g, n);
    let plus_hot = w.hot.kind == FM_HIT_PLUS;
    btn_fill(dc, &pr, plus_hot, w.press.kind == FM_HIT_PLUS, p, g.dpi);
    text(dc, &pr, "\u{E710}", if plus_hot { p.text } else { p.sub }, f.small, DT_CENTER | DT_VCENTER);

    // Pass 2: draw the dragged tab LAST on top of Z-order following the cursor 1:1.
    if let Some((di, fx)) = drag_float {
        let max_l = (g.x0 + (n - 1).max(0) * g.tab_w).max(g.x0);
        let clamped_l = fx.clamp(g.x0, max_l);
        let base = tab_rect(g, di);
        let tw = base.right - base.left;
        let lifted_r = RECT {
            left: clamped_l,
            top: (base.top - px(2, g.dpi)).max(px(2, g.dpi)),
            right: clamped_l + tw,
            bottom: base.bottom,
        };
        draw_one(di, lifted_r, true);
    }
}

fn paint_nav(w: &FmWin, dc: HDC, g: &Geo, p: &Pal, f: &Fonts, enabled: [bool; 4]) {
    for i in 0..4 {
        let r = nav_rect(g, i);
        let hot = w.hot.kind == FM_HIT_NAV && w.hot.index == i;
        let pressed = w.press.kind == FM_HIT_NAV && w.press.index == i;
        if enabled[i as usize] {
            btn_fill(dc, &r, hot, pressed, p, g.dpi);
        }
        let c = if enabled[i as usize] { p.text } else { p.dim };
        text(dc, &r, NAV_GLYPH[i as usize], c, f.nav, DT_CENTER | DT_VCENTER);
    }
}

fn paint_box(dc: HDC, r: &RECT, p: &Pal, focused: bool, hovered: bool, accent: COLORREF, dpi: i32) {
    // Focus shows as a full accent ring; idle hover subtly lifts the border.
    let edge = if focused { px(1, dpi).max(1) + (dpi > 120) as i32 } else { 1 };
    let rad = px(8, dpi);
    let border = if focused {
        accent_rgb(accent)
    } else if hovered {
        blend(p.box_line, p.sub, 0.45)
    } else {
        p.box_line
    };
    round_fill(dc, r, rad, border);
    let inner = RECT { left: r.left + edge, top: r.top + edge, right: r.right - edge, bottom: r.bottom - edge };
    round_fill(dc, &inner, rad - edge, p.box_fill);
}

fn paint_addr(w: &mut FmWin, dc: HDC, g: &Geo, p: &Pal, f: &Fonts) {
    let _raw = crate::lang::raw();
    let ab = addr_box(g);
    let addr_hot = !w.editing && w.hot.kind == FM_HIT_ADDR;
    paint_box(dc, &ab, p, w.editing, addr_hot, w.accent, g.dpi);
    w.crumb_rects.clear();
    w.chev_rects.clear();
    if w.editing || ab.right - ab.left < px(60, g.dpi) {
        return;
    }
    let cy = (ab.top + ab.bottom) / 2;
    let icon_sz = px(16, g.dpi);
    let mut x = ab.left + px(10, g.dpi);
    let icon = fm_active_icon(w);
    draw_icon(w, dc, icon, x, cy - icon_sz / 2);
    x += icon_sz + px(2, g.dpi);
    let chev = px(20, g.dpi);
    let pad = px(6, g.dpi);
    let last_idx = w.crumbs.len().saturating_sub(1);
    let widths: Vec<i32> = w
        .crumbs
        .iter()
        .enumerate()
        .map(|(k, s)| text_width(dc, s, if k == last_idx { f.ui_semi } else { f.ui }) + pad * 2)
        .collect();
    let avail = ab.right - px(8, g.dpi) - x;
    let mut start = 0usize;
    let mut total: i32 = widths.iter().map(|v| v + chev).sum();
    while total > avail && start + 1 < widths.len() {
        total -= widths[start] + chev;
        start += 1;
    }
    let inner_top = ab.top + px(4, g.dpi);
    let inner_bot = ab.bottom - px(4, g.dpi);
    for k in start..w.crumbs.len() {
        paint_chev(w, dc, g, p, f, k as i32 - 1, RECT { left: x, top: inner_top, right: x + chev, bottom: inner_bot });
        x += chev;
        let right = (x + widths[k]).min(ab.right - px(4, g.dpi));
        if right <= x {
            break;
        }
        let sr = RECT { left: x, top: inner_top, right, bottom: inner_bot };
        let hot = w.hot.kind == FM_HIT_CRUMB && w.hot.index == k as i32;
        let pressed = w.press.kind == FM_HIT_CRUMB && w.press.index == k as i32;
        btn_fill(dc, &sr, hot, pressed, p, g.dpi);
        let mut s = w.crumbs[k].clone();
        let is_cur = k + 1 == w.crumbs.len();
        let here = is_cur || hot;
        text_w(
            dc,
            &sr,
            &mut s,
            if here { p.text } else { p.sub },
            if is_cur { f.ui_semi } else { f.ui },
            DT_CENTER | DT_VCENTER | DT_END_ELLIPSIS,
        );
        w.crumb_rects.push((k as i32, sr));
        x = right;
    }
    // Trailing chevron: subfolders of the active folder.
    let last = w.crumbs.len() as i32 - 1;
    if last >= 0 && x + chev <= ab.right - px(4, g.dpi) {
        paint_chev(w, dc, g, p, f, last, RECT { left: x, top: inner_top, right: x + chev, bottom: inner_bot });
    }
}

/// Clickable breadcrumb chevrons (subfolder dropdown of segment `k`; -1 = root).
fn paint_chev(w: &mut FmWin, dc: HDC, g: &Geo, p: &Pal, f: &Fonts, k: i32, r: RECT) {
    let hot = w.hot.kind == FM_HIT_CHEV && w.hot.index == k;
    let pressed = w.press.kind == FM_HIT_CHEV && w.press.index == k;
    btn_fill(dc, &r, hot, pressed, p, g.dpi);
    let glyph = if pressed { "\u{E70D}" } else { "\u{E76C}" };
    text(dc, &r, glyph, if hot { p.text } else { p.dim }, f.small, DT_CENTER | DT_VCENTER);
    w.chev_rects.push((k, r));
}

fn fm_active_icon(w: &FmWin) -> i32 {
    let a = w.tabs.active;
    if a >= 0 && (a as usize) < w.tab.len() {
        w.tab[a as usize].icon
    } else {
        -1
    }
}

fn paint_search(w: &FmWin, dc: HDC, g: &Geo, p: &Pal, f: &Fonts) {
    let sb = search_box(g);
    // SAFETY: GetFocus has no preconditions on the UI thread.
    let focused = !w.search.0.is_null() && unsafe { GetFocus() } == w.search;
    let find_hot = w.hot.kind == FM_HIT_FIND;
    let find_press = w.press.kind == FM_HIT_FIND;
    paint_box(dc, &sb, p, focused, find_hot, w.accent, g.dpi);
    let gr = find_rect(g);
    btn_fill(dc, &gr, find_hot, find_press, p, g.dpi);
    text(dc, &gr, "\u{E721}", if find_hot || find_press || focused { p.text } else { p.sub }, f.tiny, DT_CENTER | DT_VCENTER);
}

fn paint_cmd(w: &FmWin, dc: HDC, g: &Geo, p: &Pal, f: &Fonts) {
    let det_open = crate::files::panes::pane_on(true);
    let more_r = cmd_rect_g(g, CMD_MORE as usize, w.tags_bar);
    let tags_r = cmd_rect_g(g, CMD_TAGS as usize, w.tags_bar);
    let tags_shown = tags_r.right > tags_r.left;
    for c in 0..CMD_N {
        let idx = c as i32;
        let r = cmd_rect_g(g, c, w.tags_bar);
        if r.right <= r.left {
            continue;
        }
        let enabled = cmd_on(w, idx);
        let hot = w.hot.kind == FM_HIT_CMD && w.hot.index == idx;
        let pressed = w.press.kind == FM_HIT_CMD && w.press.index == idx;
        let active_toggle = idx == CMD_DETAILS && det_open;
        let acc = accent_rgb(w.accent);
        if enabled {
            if active_toggle && !pressed {
                // On: subtle accent border + soft accent fill + centered bottom indicator pill.
                let rad = px(6, g.dpi);
                round_fill(dc, &r, rad, blend(p.box_line, acc, if hot { 0.55 } else { 0.40 }));
                let inner = RECT { left: r.left + 1, top: r.top + 1, right: r.right - 1, bottom: r.bottom - 1 };
                round_fill(dc, &inner, (rad - 1).max(1), blend(p.layer, acc, if hot { 0.28 } else { 0.20 }));
                let uw = px(18, g.dpi).min(((r.right - r.left) / 3).max(px(10, g.dpi)));
                let ux = (r.left + r.right - uw) / 2;
                let uh = px(2, g.dpi).max(2);
                round_fill(
                    dc,
                    &RECT { left: ux, top: r.bottom - uh - px(1, g.dpi), right: ux + uw, bottom: r.bottom - px(1, g.dpi) },
                    px(1, g.dpi).max(1),
                    acc,
                );
            } else {
                btn_fill(dc, &r, hot, pressed, p, g.dpi);
            }
        }
        let tc = if !enabled {
            p.dim
        } else if active_toggle {
            blend(acc, p.text, 0.28)
        } else {
            p.text
        };
        // Inside the Recycle Bin the first button becomes "Restore" (restore / empty dropdown), like Windows 11.
        let bin = c == 0 && crate::files::win::in_recycle_bin(w);
        let glyph = if c == 7 { view_mode_glyph(w.view_mode) } else if bin { "\u{E777}" } else { CMD_GLYPH[c] };
        let compact = cmd_w(g, c) < CMD_W_DIP[c];
        let label = if bin { "Restore" } else if compact { "" } else { CMD_TEXT[c] };
        if label.is_empty() && !CMD_CARET[c] {
            text(dc, &r, glyph, tc, f.icon, DT_CENTER | DT_VCENTER);
        } else {
            let gr = RECT { left: r.left + px(8, g.dpi), top: r.top, right: r.left + px(28, g.dpi), bottom: r.bottom };
            text(dc, &gr, glyph, tc, f.icon, DT_CENTER | DT_VCENTER);
            let caret_w = if CMD_CARET[c] { px(18, g.dpi) } else { px(6, g.dpi) };
            let tr = RECT { left: gr.right + px(5, g.dpi), top: r.top, right: r.right - caret_w, bottom: r.bottom };
            text(
                dc,
                &tr,
                label,
                if active_toggle { p.text } else { tc },
                if active_toggle { f.ui_semi } else { f.ui },
                DT_LEFT | DT_VCENTER | DT_END_ELLIPSIS,
            );
            if CMD_CARET[c] {
                let kr = RECT { left: r.right - px(20, g.dpi), top: r.top, right: r.right - px(4, g.dpi), bottom: r.bottom };
                let kc = if !enabled { p.dim } else if hot || active_toggle { tc } else { p.sub };
                text(dc, &kr, "\u{E70D}", kc, f.small, DT_CENTER | DT_VCENTER);
            }
        }
        if CMD_SEP_AFTER[c] && c + 1 < CMD_N {
            let x = r.right + px(9, g.dpi);
            let cy = (r.top + r.bottom) / 2;
            vline(dc, x, cy - px(10, g.dpi), cy + px(10, g.dpi), p.sep);
        }
        let right_group_first = (tags_shown && idx == CMD_TAGS) || (!tags_shown && idx == CMD_DETAILS);
        if right_group_first {
            let x = r.left - px(8, g.dpi);
            if x > more_r.right + px(4, g.dpi) {
                let cy = (r.top + r.bottom) / 2;
                vline(dc, x, cy - px(10, g.dpi), cy + px(10, g.dpi), p.sep);
            }
        }
    }
}

/// Alpha-blend a single pixel `(x, y)` into a 32-bit top-down BGRA DIB buffer (`col` = `0xRRGGBB`, `a` in `0..=1`).
#[inline]
unsafe fn dib_blend_px(bits: *mut u8, w: i32, h: i32, x: i32, y: i32, col: u32, a: f32) {
    if x < 0 || y < 0 || x >= w || y >= h || a <= 0.001 {
        return;
    }
    let off = ((y * w + x) * 4) as usize;
    let sr = ((col >> 16) & 0xFF) as f32;
    let sg = ((col >> 8) & 0xFF) as f32;
    let sb = (col & 0xFF) as f32;
    let a = a.clamp(0.0, 1.0);
    let inv = 1.0 - a;
    let db = *bits.add(off) as f32;
    let dg = *bits.add(off + 1) as f32;
    let dr = *bits.add(off + 2) as f32;
    *bits.add(off) = (sb * a + db * inv + 0.5).clamp(0.0, 255.0) as u8;
    *bits.add(off + 1) = (sg * a + dg * inv + 0.5).clamp(0.0, 255.0) as u8;
    *bits.add(off + 2) = (sr * a + dr * inv + 0.5).clamp(0.0, 255.0) as u8;
    *bits.add(off + 3) = 255;
}

/// Draw a subpixel anti-aliased horizontal capsule from `x0` to `x1` centered at `cy` with radius `r`.
unsafe fn dib_aa_capsule(bits: *mut u8, w: i32, h: i32, x0: f32, x1: f32, cy: f32, r: f32, col: u32, alpha: f32) {
    let ax = x0.min(x1);
    let bx = x0.max(x1);
    let min_x = ((ax - r - 1.5).floor() as i32).max(0);
    let max_x = ((bx + r + 1.5).ceil() as i32).min(w - 1);
    let min_y = ((cy - r - 1.5).floor() as i32).max(0);
    let max_y = ((cy + r + 1.5).ceil() as i32).min(h - 1);
    for y in min_y..=max_y {
        let py = y as f32 + 0.5;
        let dy = py - cy;
        for x in min_x..=max_x {
            let px = x as f32 + 0.5;
            let dx = if px < ax { ax - px } else if px > bx { px - bx } else { 0.0 };
            let dist = (dx * dx + dy * dy).sqrt() - r;
            let cov = (0.5 - dist).clamp(0.0, 1.0);
            if cov > 0.0 {
                dib_blend_px(bits, w, h, x, y, col, cov * alpha);
            }
        }
    }
}

/// Draw a perfectly round subpixel anti-aliased circle at `(cx, cy)` with radius `r`.
unsafe fn dib_aa_circle(bits: *mut u8, w: i32, h: i32, cx: f32, cy: f32, r: f32, col: u32, alpha: f32) {
    let min_x = ((cx - r - 1.5).floor() as i32).max(0);
    let max_x = ((cx + r + 1.5).ceil() as i32).min(w - 1);
    let min_y = ((cy - r - 1.5).floor() as i32).max(0);
    let max_y = ((cy + r + 1.5).ceil() as i32).min(h - 1);
    for y in min_y..=max_y {
        let py = y as f32 + 0.5;
        let dy = py - cy;
        for x in min_x..=max_x {
            let px = x as f32 + 0.5;
            let dx = px - cx;
            let dist = (dx * dx + dy * dy).sqrt() - r;
            let cov = (0.5 - dist).clamp(0.0, 1.0);
            if cov > 0.0 {
                dib_blend_px(bits, w, h, x, y, col, cov * alpha);
            }
        }
    }
}

/// The words at the left of the status bar.
fn status_text(w: &FmWin, free: Option<String>) -> String {
    let n_all = w.n_items.max(0) as u64;
    let mut s = format!("{} item{}", crate::files::status::fmt_count(n_all), if n_all == 1 { "" } else { "s" });
    if w.n_sel > 0 {
        s.push_str(&format!("  ·  {} selected", crate::files::status::fmt_count(w.n_sel as u64)));
        if let Some(sz) = crate::files::status::sel_label(w) {
            s.push_str("  ·  ");
            s.push_str(&sz);
        }
    }
    if w.n_sel <= 0 {
        if let Some(fr) = free {
            s.push_str("  ·  ");
            s.push_str(&fr);
        }
    }
    let k = w.status.iter().position(|&c| c == 0).unwrap_or(w.status.len());
    if k > 0 {
        s.push_str("  ·  ");
        s.push_str(&String::from_utf16_lossy(&w.status[..k]));
    }
    s
}

fn paint_status(w: &FmWin, dc: HDC, g: &Geo, p: &Pal, f: &Fonts, zoom: f32, s: &str, ring: Option<RECT>) {
    let acc = accent_rgb(w.accent);
    if g.stat_h <= 0 || g.cw <= 0 || g.stat_top >= g.ch {
        return;
    }
    let Some((mem, stat_bits)) = CHROME_CACHE.with(|c| c.borrow_mut().ensure_stat(dc, g.cw, g.stat_h)) else {
        return;
    };
    // Draw with local coordinates (y minus stat_top).
    let mut lg = *g;
    lg.stat_top = 0;
    fill(mem, &RECT { left: 0, top: 0, right: g.cw, bottom: g.stat_h }, p.status);
    fill(mem, &RECT { left: 0, top: 0, right: g.cw, bottom: 1 }, p.line);
    let tr = RECT { left: px(16, g.dpi), top: 1, right: zoom_rect(&lg).left - px(8, g.dpi), bottom: g.stat_h };
    let tc = if w.status_error && w.status[0] != 0 { if w.dark { 0xFF7B80 } else { 0xC42B1C } } else { p.sub };
    text(mem, &tr, s, tc, f.ui, DT_LEFT | DT_VCENTER | DT_END_ELLIPSIS);
    let draw_stat_btn = |r: &RECT, on: bool, hot: bool, glyph: &str| {
        if on {
            round_fill(mem, r, px(4, g.dpi), blend(p.status, acc, if hot { 0.28 } else if w.dark { 0.22 } else { 0.14 }));
            let uw = px(12, g.dpi).min((r.right - r.left) / 2);
            let ux = (r.left + r.right - uw) / 2;
            let uh = px(2, g.dpi).max(2);
            round_fill(
                mem,
                &RECT { left: ux, top: r.bottom - uh, right: ux + uw, bottom: r.bottom },
                px(1, g.dpi).max(1),
                acc,
            );
        } else if hot {
            round_fill(mem, r, px(4, g.dpi), p.hover);
        }
        let gc = if on { p.text } else if hot { p.text } else { p.sub };
        text(mem, r, glyph, gc, f.tiny, DT_CENTER | DT_VCENTER);
    };
    for i in 0..2 {
        let r = view_btn_rect(&lg, i);
        let on = (i == 0) == w.details;
        let hot = w.hot.kind == FM_HIT_VIEWBTN && w.hot.index == i;
        draw_stat_btn(&r, on, hot, VIEW_GLYPH[i as usize]);
    }
    {
        let r = term_btn_rect(&lg);
        let hot = w.hot.kind == FM_HIT_TERMBTN;
        draw_stat_btn(&r, w.term_on, hot, "\u{E756}");
        // Zoom slider: crisp SDF anti-aliased capsule track + perfectly round Fluent 2 knob.
        let z = zoom_rect(&lg);
        let pad = px(8, g.dpi) as f32;
        let cy = (z.top + z.bottom) as f32 * 0.5;
        let track_r = (g.dpi as f32 / 96.0 * 1.75).max(1.5);
        let x0 = z.left as f32 + pad;
        let x1 = z.right as f32 - pad;
        let kx = x0 + (x1 - x0) * zoom.clamp(0.0, 1.0);
        let active_zoom = w.hot.kind == FM_HIT_ZOOM || w.press.kind == FM_HIT_ZOOM;
        let pressed_zoom = w.press.kind == FM_HIT_ZOOM;
        let scale = g.dpi as f32 / 96.0;
        let outer_r = (if active_zoom { 7.0 } else { 6.5 }) * scale;
        let inner_r = (if pressed_zoom { 3.5 } else if active_zoom { 4.6 } else { 3.9 }) * scale;
        let knob_ring_col = if w.dark { 0x3D3D3D } else { 0xFFFFFF };
        let knob_border_col = if w.dark { 0x626262 } else { 0xBDBDBD };
        let sep_r = (r.right + view_btn_rect(&lg, 0).left) / 2;
        vline(mem, sep_r, r.top + px(4, g.dpi), r.bottom - px(4, g.dpi), p.sep);
        let sep_l = (z.right + r.left) / 2;
        vline(mem, sep_l, r.top + px(4, g.dpi), r.bottom - px(4, g.dpi), p.sep);
        // SAFETY: `stat_bits` points to the cached 32-bit DIB of size `g.cw * g.stat_h`, flushed before raw pixel writes.
        unsafe {
            let _ = windows::Win32::Graphics::Gdi::GdiFlush();
            let ptr = stat_bits as *mut u8;
            dib_aa_capsule(ptr, g.cw, g.stat_h, x0, x1, cy, track_r, p.sep, 1.0);
            if kx > x0 + 0.5 {
                dib_aa_capsule(ptr, g.cw, g.stat_h, x0, kx, cy, track_r, acc, 1.0);
            }
            // Subtle drop shadow + crisp circular border + outer ring + vibrant accent core
            dib_aa_circle(ptr, g.cw, g.stat_h, kx, cy + 0.8 * scale, outer_r + 0.6 * scale, 0x000000, if w.dark { 0.34 } else { 0.16 });
            dib_aa_circle(ptr, g.cw, g.stat_h, kx, cy, outer_r + 0.6 * scale, knob_border_col, 1.0);
            dib_aa_circle(ptr, g.cw, g.stat_h, kx, cy, outer_r, knob_ring_col, 1.0);
            dib_aa_circle(ptr, g.cw, g.stat_h, kx, cy, inner_r, acc, 1.0);
        }
    }
    if let Some(r) = ring {
        focus_ring(mem, &RECT { top: r.top - g.stat_top, bottom: r.bottom - g.stat_top, ..r }, p.text, g.dpi);
    }
    unsafe {
        let _ = BitBlt(dc, 0, g.stat_top, g.cw, g.stat_h, Some(mem), 0, 0, SRCCOPY);
    }
}

/// Release cached top-bar and status-bar DIBs when the window is minimized or idle.
pub(crate) fn clear_cache() {
    CHROME_CACHE.with(|c| {
        let mut cache = c.borrow_mut();
        cache.free_top();
        cache.free_stat();
    });
}

/// Draw the top bar through a cached 32-bit DIB and cached DPI fonts (0 GDI allocations per steady frame).
/// `items` names what stands on it.
pub(crate) fn paint(w: &mut FmWin, dc: HDC, enabled_nav: [bool; 4], items: impl Fn(&FmWin, &Geo, [bool; 4], f32, &str) -> Vec<uia::Item>) {
    let g = geo(w);
    if g.cw <= 0 || g.bar_h <= 0 {
        return;
    }
    uia::begin();
    DARK.store(w.dark, std::sync::atomic::Ordering::Relaxed);
    let p = pal(w.dark);
    let (f, mem, bits) = CHROME_CACHE.with(|c| {
        let mut cache = c.borrow_mut();
        let f = cache.fonts_for(g.dpi);
        let top = cache.ensure_top(dc, g.cw, g.bar_h);
        (f, top.map(|t| t.0), top.map(|t| t.1))
    });
    let (Some(mem), Some(bits)) = (mem, bits) else {
        return;
    };
    fill(mem, &RECT { left: 0, top: 0, right: g.cw, bottom: g.tab_h }, p.tabrow);
    paint_tabs(w, mem, &g, &p, &f);
    fill(mem, &RECT { left: 0, top: g.tab_h, right: g.cw, bottom: g.bar_h }, p.layer);
    fill(mem, &RECT { left: px(12, g.dpi), top: g.cmd_top, right: (g.cw - px(12, g.dpi)).max(px(12, g.dpi)), bottom: g.cmd_top + 1 }, blend(p.layer, p.line, 0.72));
    fill(mem, &RECT { left: 0, top: g.bar_h - 1, right: g.cw, bottom: g.bar_h }, p.line);
    paint_nav(w, mem, &g, &p, &f, enabled_nav);
    paint_addr(w, mem, &g, &p, &f);
    paint_search(w, mem, &g, &p, &f);
    paint_cmd(w, mem, &g, &p, &f);
    // Window buttons drawn here (covering the DWM buttons below).
    paint_caption(w.h, mem, w.dark, &p, &f);
    let zoom = crate::files::view::options::zoom_pos(w);
    let free = crate::files::status::free_label(w);
    let status = status_text(w, free);
    let ring = uia::offer(w.h, 0.0, 1.0, || items(w, &g, enabled_nav, zoom, &crate::lang::tr(&status)));
    let ring = ring.map(|[l, t, r, b]| RECT { left: l as i32, top: t as i32, right: r as i32, bottom: b as i32 });
    let below = ring.filter(|r| r.top >= g.bar_h);
    if let Some(r) = ring.filter(|r| r.top < g.bar_h) {
        focus_ring(mem, &r, p.text, g.dpi);
    }
    // Alpha: GDI writes alpha 0; the whole bar is made opaque.
    // SAFETY: bits points to the cached DIB's cw*bar_h 32-bit pixels, selected into mem.
    unsafe {
        let px_all = std::slice::from_raw_parts_mut(bits as *mut u32, (g.cw * g.bar_h) as usize);
        for v in px_all.iter_mut() {
            *v |= 0xFF00_0000;
        }
        let _ = BitBlt(dc, 0, 0, g.cw, g.bar_h, Some(mem), 0, 0, SRCCOPY);
    }
    paint_status(w, dc, &g, &p, &f, zoom, &status, below);
    // Terminal panel splitter: status background + a thin line on top (like the Explorer pane edge).
    if g.term_top > g.split_top {
        fill(dc, &RECT { left: 0, top: g.split_top, right: g.cw, bottom: g.term_top }, p.status);
        fill(dc, &RECT { left: 0, top: g.split_top, right: g.cw, bottom: g.split_top + 1 }, p.line);
    }
    paint_body(w, dc, &p);
}

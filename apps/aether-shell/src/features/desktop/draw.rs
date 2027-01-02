//! Drawing the icons with GDI: sharp icons from IShellItemImageFactory (premultiplied alpha), the shortcut arrow from the
//! stock icon, the system's icon title font, and transparent highlights for hover and selection.

use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi, SystemParametersInfoForDpi};
use windows::Win32::UI::Shell::{
    IShellItem, IShellItemImageFactory, SHCreateItemFromIDList, SHGSI_ICONLOCATION, SHGetStockIconInfo, SHSTOCKICONINFO,
    SIID_LINK, SIIGBF_ICONONLY,
};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use aether_core::contrast::hex;
use aether_shell_rt::prelude::*;
use super::icons::{desk_icon_size, desk_icons_layout};
use super::state::{DeskIcon, Metrics, desk_hwnd, scale, state};

pub(super) fn build_metrics() -> Metrics {
    let h = desk_hwnd();
    // SAFETY: GetDpiForWindow takes any HWND; 0 when it is invalid.
    let mut dpi = if h.0.is_null() { 0 } else { unsafe { GetDpiForWindow(h) } };
    if dpi == 0 {
        dpi = 96;
    }
    let icon_px = scale(desk_icon_size(), dpi);
    let mut lf: LOGFONTW = unsafe { zeroed() };
    // SAFETY: lf lives during the call; its size is that of SPI_GETICONTITLELOGFONT.
    let ok = unsafe {
        SystemParametersInfoForDpi(
            SPI_GETICONTITLELOGFONT.0,
            size_of::<LOGFONTW>() as u32,
            Some(&mut lf as *mut LOGFONTW as *mut c_void),
            0,
            dpi,
        )
    }
    .is_ok();
    if !ok {
        lf.lfHeight = -scale(12, dpi);
        let face: Vec<u16> = "Segoe UI".encode_utf16().collect();
        lf.lfFaceName[..face.len()].copy_from_slice(&face);
    }
    // SAFETY: lf is valid; the module owns the HFONT (freed in free_metrics).
    let font = unsafe { CreateFontIndirectW(&lf) };
    let mut line_h = scale(16, dpi);
    // SAFETY: a temporary screen DC; the font is selected and put back.
    unsafe {
        let dc = GetDC(None);
        let old = SelectObject(dc, HGDIOBJ(font.0));
        let mut tm: TEXTMETRICW = zeroed();
        if GetTextMetricsW(dc, &mut tm).as_bool() {
            line_h = tm.tmHeight;
        }
        SelectObject(dc, old);
        ReleaseDC(None, dc);
    }
    // SAFETY: system metrics without pointers.
    let spacing = unsafe { GetSystemMetricsForDpi(SM_CXICONSPACING, dpi) };
    let cell_w = spacing.max(icon_px + scale(30, dpi));
    let pad = scale(4, dpi);
    let cell_h = pad + icon_px + pad + 2 * line_h + pad * 2;
    Metrics { icon_px, cell_w, cell_h, line_h, margin: scale(4, dpi), pad, font, link: link_overlay(icon_px) }
}

pub(super) fn free_metrics(m: &Metrics) {
    // SAFETY: the objects were made by build_metrics and are no longer used.
    unsafe {
        if !m.font.0.is_null() {
            let _ = DeleteObject(HGDIOBJ(m.font.0));
        }
        if !m.link.0.is_null() {
            let _ = DestroyIcon(m.link);
        }
    }
}

/// The shortcut arrow exactly as large as the icon (the place of the stock icon SIID_LINK, through
/// PrivateExtractIconsW).
fn link_overlay(px: i32) -> HICON {
    let mut sii: SHSTOCKICONINFO = unsafe { zeroed() };
    sii.cbSize = size_of::<SHSTOCKICONINFO>() as u32;
    // SAFETY: cbSize of sii is set.
    if unsafe { SHGetStockIconInfo(SIID_LINK, SHGSI_ICONLOCATION, &mut sii) }.is_err() {
        return HICON::default();
    }
    let mut hi = [HICON::default()];
    // SAFETY: szPath ends with a NUL; the caller owns the HICON.
    let n = unsafe { PrivateExtractIconsW(&sii.szPath, sii.iIcon, px, px, Some(&mut hi), None, 0) };
    if n == 0 || n == u32::MAX {
        return HICON::default();
    }
    hi[0]
}

/// HBITMAP from the image factory -> our own top-down, premultiplied 32 bpp DIB. `src` is always freed.
fn to_premultiplied(src: HBITMAP) -> HBITMAP {
    let mut out = HBITMAP::default();
    // SAFETY: every buffer is as large as its header says; src is freed at the end.
    unsafe {
        let mut bm: BITMAP = zeroed();
        if GetObjectW(HGDIOBJ(src.0), size_of::<BITMAP>() as i32, Some(&mut bm as *mut BITMAP as *mut c_void)) != 0
            && bm.bmWidth > 0
            && bm.bmHeight != 0
        {
            let w = bm.bmWidth;
            let h = bm.bmHeight.saturating_abs();
            if w > 4096 || h <= 0 || h > 4096 {
                return src;
            }
            let Some(byte_len) = (w as usize).checked_mul(h as usize).and_then(|n| n.checked_mul(4)) else {
                return src;
            };
            let mut bi: BITMAPINFO = zeroed();
            bi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            bi.bmiHeader.biWidth = w;
            bi.bmiHeader.biHeight = -h;
            bi.bmiHeader.biPlanes = 1;
            bi.bmiHeader.biBitCount = 32;
            let mut px: Vec<u8> = vec![0; byte_len];
            let dc = GetDC(None);
            let got = GetDIBits(dc, src, 0, h as u32, Some(px.as_mut_ptr() as *mut c_void), &mut bi, DIB_RGB_COLORS);
            ReleaseDC(None, dc);
            if got > 0 {
                let any_alpha = px.chunks_exact(4).any(|p| p[3] != 0);
                if !any_alpha {
                    px.chunks_exact_mut(4).for_each(|p| p[3] = 255);
                } else if px.chunks_exact(4).any(|p| p[0] > p[3] || p[1] > p[3] || p[2] > p[3]) {
                    // Not premultiplied yet: multiply the colors with alpha.
                    for p in px.chunks_exact_mut(4) {
                        let a = p[3] as u32;
                        p[0] = (p[0] as u32 * a / 255) as u8;
                        p[1] = (p[1] as u32 * a / 255) as u8;
                        p[2] = (p[2] as u32 * a / 255) as u8;
                    }
                }
                let mut bits: *mut c_void = std::ptr::null_mut();
                if let Ok(b) = CreateDIBSection(None, &bi, DIB_RGB_COLORS, &mut bits, None, 0) {
                    if !bits.is_null() {
                        std::ptr::copy_nonoverlapping(px.as_ptr(), bits as *mut u8, px.len());
                        out = b;
                    } else {
                        let _ = DeleteObject(HGDIOBJ(b.0));
                    }
                }
            }
        }
        let _ = DeleteObject(HGDIOBJ(src.0));
    }
    out
}

pub(super) fn icon_bitmap(pidl: *const ITEMIDLIST, px: i32) -> HBITMAP {
    // SAFETY: an absolute pidl (child of the Desktop) that lives during the call.
    unsafe {
        let Ok(si) = SHCreateItemFromIDList::<IShellItem>(pidl) else { return HBITMAP::default() };
        let Ok(f) = si.cast::<IShellItemImageFactory>() else { return HBITMAP::default() };
        match f.GetImage(SIZE { cx: px, cy: px }, SIIGBF_ICONONLY) {
            Ok(hb) if !hb.0.is_null() => to_premultiplied(hb),
            _ => HBITMAP::default(),
        }
    }
}

/// The icon's rectangle with the longer text it has when selected (5 lines).
fn icon_bounds(ic: &DeskIcon, m: &Metrics) -> RECT {
    RECT { left: ic.x, top: ic.y, right: ic.x + m.cell_w, bottom: ic.y + m.cell_h + 3 * m.line_h + m.pad }
}

static DIRTY: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
/// Desktop window: draw the icons.
pub(super) const WM_DESK_LAYER: u32 = WM_APP + 0x3D3;

pub(super) fn invalidate_all() {
    desk_icons_dirty();
}

/// The icons look different now: they are drawn once, after everything that is waiting. See layer.rs.
pub fn desk_icons_dirty() {
    let h = desk_hwnd();
    if !h.0.is_null() && !DIRTY.replace(true) {
        // SAFETY: our own desktop window.
        if unsafe { PostMessageW(Some(h), WM_DESK_LAYER, WPARAM(0), LPARAM(0)) }.is_err() {
            DIRTY.set(false);
        }
    }
}

/// The part of the desktop window that icons, names, and the selection frame take.
fn used_area() -> Option<RECT> {
    let st = state();
    let m = st.m?;
    let icons = st.icons.iter().map(|ic| icon_bounds(ic, &m));
    let r = icons.chain(st.marquee.as_ref().map(|q| norm_rect(q.start, q.cur))).reduce(|a, b| RECT {
        left: a.left.min(b.left),
        top: a.top.min(b.top),
        right: a.right.max(b.right),
        bottom: a.bottom.max(b.bottom),
    })?;
    // SAFETY: plain questions to Windows.
    let (w, h) = unsafe { (GetSystemMetrics(SM_CXVIRTUALSCREEN), GetSystemMetrics(SM_CYVIRTUALSCREEN)) };
    Some(RECT { left: r.left.max(0), top: r.top.max(0), right: r.right.min(w), bottom: r.bottom.min(h) })
}

pub(super) fn draw_layer() {
    DIRTY.set(false);
    desk_icons_layout();
    super::layer::icons_show(desk_hwnd(), used_area(), desk_icons_paint);
}

pub(super) fn invalidate_icon(i: i32) {
    if i >= 0 {
        desk_icons_dirty();
    }
}

pub(super) fn invalidate_rect(_rc: &RECT) {
    desk_icons_dirty();
}

/// Fills a rectangle with the color `rgb` (0xRRGGBB) and alpha `a`, through a 1x1 AlphaBlend.
fn fill_alpha(dc: HDC, rc: &RECT, rgb: u32, a: u8) {
    if rc.right <= rc.left || rc.bottom <= rc.top {
        return;
    }
    let r = ((rgb >> 16) & 0xFF) * a as u32 / 255;
    let g = ((rgb >> 8) & 0xFF) * a as u32 / 255;
    let b = (rgb & 0xFF) * a as u32 / 255;
    // SAFETY: the 1x1 DIB is made, used and freed in this function.
    unsafe {
        let mut bi: BITMAPINFO = zeroed();
        bi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        bi.bmiHeader.biWidth = 1;
        bi.bmiHeader.biHeight = 1;
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        let mut bits: *mut c_void = std::ptr::null_mut();
        let Ok(bmp) = CreateDIBSection(None, &bi, DIB_RGB_COLORS, &mut bits, None, 0) else { return };
        if !bits.is_null() {
            *(bits as *mut u32) = (a as u32) << 24 | r << 16 | g << 8 | b;
            let mdc = CreateCompatibleDC(Some(dc));
            let old = SelectObject(mdc, HGDIOBJ(bmp.0));
            let bf = BLENDFUNCTION { BlendOp: 0, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: 1 };
            let _ = AlphaBlend(dc, rc.left, rc.top, rc.right - rc.left, rc.bottom - rc.top, mdc, 0, 0, 1, 1, bf);
            SelectObject(mdc, old);
            let _ = DeleteDC(mdc);
        }
        let _ = DeleteObject(HGDIOBJ(bmp.0));
    }
}

/// Highlight box: fill + 1 px border (both transparent).
fn highlight(dc: HDC, rc: &RECT, rgb: u32, fill: u8, edge: u8) {
    fill_alpha(dc, &RECT { left: rc.left + 1, top: rc.top + 1, right: rc.right - 1, bottom: rc.bottom - 1 }, rgb, fill);
    fill_alpha(dc, &RECT { left: rc.left, top: rc.top, right: rc.right, bottom: rc.top + 1 }, rgb, edge);
    fill_alpha(dc, &RECT { left: rc.left, top: rc.bottom - 1, right: rc.right, bottom: rc.bottom }, rgb, edge);
    fill_alpha(dc, &RECT { left: rc.left, top: rc.top + 1, right: rc.left + 1, bottom: rc.bottom - 1 }, rgb, edge);
    fill_alpha(dc, &RECT { left: rc.right - 1, top: rc.top + 1, right: rc.right, bottom: rc.bottom - 1 }, rgb, edge);
}

/// Draws icons, labels, highlights and the selection box (layer.rs calls it twice: on black and on white).
fn desk_icons_paint(dc: HDC) {
    let st = state();
    let Some(m) = st.m else { return };
    let renaming = st.rename.as_ref().map(|r| r.pidl);
    let fmt = DRAW_TEXT_FORMAT(DT_CENTER.0 | DT_WORDBREAK.0 | DT_NOPREFIX.0 | DT_END_ELLIPSIS.0 | DT_EDITCONTROL.0);
    // SAFETY: dc is valid, from WM_PAINT; GDI objects are selected and put back.
    unsafe {
        let old_font = SelectObject(dc, HGDIOBJ(m.font.0));
        SetBkMode(dc, TRANSPARENT);
        let mdc = CreateCompatibleDC(Some(dc));
        let bf = BLENDFUNCTION { BlendOp: 0, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: 1 };
        for (i, ic) in st.icons.iter().enumerate() {
            let hot = st.hover == i as i32;
            let tx_top = ic.y + m.pad + m.icon_px + m.pad;
            let lines = if ic.selected { 5 } else { 2 };
            let mut buf: Vec<u16> = ic.label.encode_utf16().collect();
            // The real height of the text (limited in lines), for the highlight box.
            let mut calc = RECT { left: ic.x + m.pad, top: tx_top, right: ic.x + m.cell_w - m.pad, bottom: tx_top };
            let _ = DrawTextW(dc, &mut buf.clone(), &mut calc, DRAW_TEXT_FORMAT(fmt.0 | DT_CALCRECT.0));
            let text_h = (calc.bottom - calc.top).clamp(m.line_h, lines * m.line_h);
            if ic.selected || hot {
                let rc = RECT {
                    left: ic.x + 2,
                    top: ic.y + 2,
                    right: ic.x + m.cell_w - 2,
                    bottom: tx_top + text_h + m.pad,
                };
                if let Some(h) = aether_shell_rt::contrast::now() {
                    highlight(dc, &rc, hex(h.mark), 0, 0xFF);
                } else if ic.selected {
                    highlight(dc, &rc, 0x99C9EF, if hot { 0x80 } else { 0x66 }, 0xB0);
                } else {
                    highlight(dc, &rc, 0xFFFFFF, 0x26, 0x50);
                }
            }
            if !ic.bmp.0.is_null() {
                let ix = ic.x + (m.cell_w - m.icon_px) / 2;
                let old = SelectObject(mdc, HGDIOBJ(ic.bmp.0));
                let _ = AlphaBlend(dc, ix, ic.y + m.pad, m.icon_px, m.icon_px, mdc, 0, 0, m.icon_px, m.icon_px, bf);
                SelectObject(mdc, old);
                if ic.is_link() && !m.link.0.is_null() {
                    let _ = DrawIconEx(dc, ix, ic.y + m.pad, m.link, m.icon_px, m.icon_px, 0, None, DI_NORMAL);
                }
            }
            if renaming == Some(ic.pidl) {
                continue;
            }
            let mut tr = RECT {
                left: ic.x + m.pad,
                top: tx_top,
                right: ic.x + m.cell_w - m.pad,
                bottom: tx_top + lines * m.line_h,
            };
            // In a contrast theme every name stands on a plate, the chosen one on the color of the mark.
            if let Some(h) = aether_shell_rt::contrast::now() {
                let (under, ink) = if ic.selected { (h.mark, h.on_mark) } else { (h.ground, h.ink) };
                let (mid, half) = (ic.x + m.cell_w / 2, (calc.right - calc.left) / 2 + 3);
                fill_alpha(dc, &RECT { left: mid - half, top: tx_top, right: mid + half, bottom: tx_top + text_h }, hex(under), 0xFF);
                SetTextColor(dc, COLORREF(hex(ink).swap_bytes() >> 8));
                let _ = DrawTextW(dc, &mut buf, &mut tr, fmt);
                continue;
            }
            let mut sh = RECT { left: tr.left + 1, top: tr.top + 1, right: tr.right + 1, bottom: tr.bottom + 1 };
            SetTextColor(dc, COLORREF(0x0000_0000));
            let _ = DrawTextW(dc, &mut buf.clone(), &mut sh, fmt);
            SetTextColor(dc, COLORREF(0x00FF_FFFF));
            let _ = DrawTextW(dc, &mut buf, &mut tr, fmt);
        }
        let _ = DeleteDC(mdc);
        SelectObject(dc, old_font);
        if let Some(mq) = &st.marquee {
            highlight(dc, &norm_rect(mq.start, mq.cur), 0x3399FF, 0x40, 0xC0);
        }
    }
}

pub(super) fn norm_rect(a: POINT, b: POINT) -> RECT {
    RECT { left: a.x.min(b.x), top: a.y.min(b.y), right: a.x.max(b.x) + 1, bottom: a.y.max(b.y) + 1 }
}

//! The toolbar of the capture overlay: its place, its buttons, and drawing it.

use aether_core::uia::{Item, Role};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use aether_core::canvas::{Canvas, Color as CColor, Font as CFont, Rect as CRect};
use aether_shell_rt::prelude::*;
use super::area::{Mode, Shot, mode, pt_in};

/// Toolbar buttons, left to right.
pub(super) const B_RECT: i32 = 0;
pub(super) const B_WINDOW: i32 = 1;
pub(super) const B_FULL: i32 = 2;
pub(super) const B_FREE: i32 = 3;
pub(super) const B_RECORD: i32 = 4;
pub(super) const B_CLOSE: i32 = 5;
const TB_W: f32 = 6.0 + 4.0 * 40.0 + 3.0 * 2.0 + 13.0 + 40.0 + 13.0 + 40.0 + 6.0;
const TB_H: f32 = 48.0;
/// Room under the toolbar for the hover label.
const TIP_H: f32 = 40.0;

/// Toolbar at the top centre of the monitor under the cursor, in client pixels, plus its DPI scale.
pub(super) fn toolbar_rect(vx: i32, vy: i32) -> (RECT, f32) {
    let mut pt = POINT::default();
    let _ = unsafe { GetCursorPos(&mut pt) };
    let mon = unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTOPRIMARY) };
    let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    let _ = unsafe { GetMonitorInfoW(mon, &mut mi) };
    let (mut dx, mut dy) = (96u32, 96u32);
    let _ = unsafe { GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy) };
    let scale = dx.max(96) as f32 / 96.0;
    let w = (TB_W * scale).round() as i32;
    let h = (TB_H * scale).round() as i32;
    let m = mi.rcMonitor;
    let left = m.left + ((m.right - m.left) - w) / 2 - vx;
    let top = m.top + (16.0 * scale).round() as i32 - vy;
    (RECT { left, top, right: left + w, bottom: top + h }, scale)
}

/// Toolbar plus the hover label area below it.
pub(super) fn tb_paint_rect(s: &Shot) -> RECT {
    let extra = (TIP_H * s.scale).round() as i32;
    RECT { left: s.tb.left - extra * 2, top: s.tb.top, right: s.tb.right + extra * 2, bottom: s.tb.bottom + extra }
}

/// Button rectangles in toolbar DIPs.
fn tb_buttons() -> [(i32, f32); 6] {
    let mut x = 6.0;
    let mut out = [(0, 0.0); 6];
    for (i, slot) in out.iter_mut().enumerate() {
        let id = i as i32;
        if id == B_RECORD || id == B_CLOSE {
            x += 13.0 - 2.0; // separator replaces the gap
        }
        *slot = (id, x);
        x += 40.0 + 2.0;
    }
    out
}

pub(super) fn tb_hit(s: &Shot, p: (i32, i32)) -> i32 {
    if !pt_in(s.tb, p) {
        return -1;
    }
    let x = (p.0 - s.tb.left) as f32 / s.scale;
    let y = (p.1 - s.tb.top) as f32 / s.scale;
    if !(6.0..=TB_H - 6.0).contains(&y) {
        return -1;
    }
    tb_buttons().iter().find(|(_, bx)| x >= *bx && x < bx + 40.0).map_or(-1, |(id, _)| *id)
}

pub(super) fn c_rgba(r: u8, g: u8, b: u8, a: f32) -> CColor {
    CColor { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a }
}

/// The buttons for the Tab key and for screen readers. The picture is put together off-screen, so `Canvas` can't tell it.
/// The answer is where the frame of the keyboard belongs, in DIPs of the window.
fn tell(s: &Shot) -> Option<aether_core::uia::Area> {
    aether_core::uia::offer(s.hwnd, 0.0, s.scale, || {
        let (l, t) = (s.tb.left as f32 / s.scale, s.tb.top as f32 / s.scale);
        let one = |(id, x): (i32, f32)| {
            let (name, chosen) = match id {
                B_RECT => ("Rectangle", mode() == Mode::Rect),
                B_WINDOW => ("Window", mode() == Mode::Window),
                B_FULL => ("Full screen", mode() == Mode::Full),
                B_FREE => ("Freeform", mode() == Mode::Free && !s.record),
                B_RECORD => ("Record a video", s.record),
                _ => ("Close", false),
            };
            let role = if id == B_CLOSE { Role::Button } else { Role::Choice(chosen) };
            let at = [l + x, t + 6.0, l + x + 40.0, t + TB_H - 6.0];
            Item { enabled: id != B_FREE || !s.record, ..Item::new(id + 1, role, at).called(name) }
        };
        tb_buttons().into_iter().map(one).collect()
    })
}

/// Draw the toolbar (and the hover label) into `dc`, whose logical origin is the client origin.
pub(super) fn paint_toolbar(s: &Shot, dc: HDC) {
    let area = tb_paint_rect(s);
    let (aw, ah) = (area.right - area.left, area.bottom - area.top);
    if aw <= 0 || ah <= 0 {
        return;
    }
    let Some(c) = Canvas::new(aw, ah, s.scale) else { return };
    // Background: the dimmed screen under the toolbar, so the rounded corners blend in.
    let mut bg = vec![0u32; (aw * ah) as usize];
    // SAFETY: dim_bits is the vw*vh 32bpp DIB owned by the shot.
    let dim = unsafe { std::slice::from_raw_parts(s.dim_bits as *const u32, (s.vw * s.vh) as usize) };
    for y in 0..ah {
        let sy = area.top + y;
        if sy < 0 || sy >= s.vh {
            continue;
        }
        for x in 0..aw {
            let sx = area.left + x;
            if sx >= 0 && sx < s.vw {
                bg[(y * aw + x) as usize] = dim[(sy * s.vw + sx) as usize] | 0xFF00_0000;
            }
        }
    }
    c.blit_premul_bgra(&bg, aw, ah, 0, 0, aw, ah);

    let ox = (s.tb.left - area.left) as f32 / s.scale;
    let white = c_rgba(255, 255, 255, 1.0);
    let bar = CRect { left: ox, top: 0.0, right: ox + TB_W, bottom: TB_H };
    c.fill(bar, 8.0, c_rgba(36, 36, 36, 0.97));
    c.stroke(bar, 8.0, c_rgba(255, 255, 255, 0.12), 1.0);

    let md = mode();
    let f_glyph = CFont::new("Segoe Fluent Icons", 16.0, 400, true, s.scale);
    let f_tip = CFont::new("Segoe UI Variable Text", 12.0, 400, true, s.scale);
    let ink = c_rgba(255, 255, 255, 0.92);
    let off = c_rgba(255, 255, 255, 0.35);
    for (id, bx) in tb_buttons() {
        let br = CRect { left: ox + bx, top: 6.0, right: ox + bx + 40.0, bottom: TB_H - 6.0 };
        let selected = match id {
            B_RECT => md == Mode::Rect,
            B_WINDOW => md == Mode::Window,
            B_FULL => md == Mode::Full,
            B_FREE => md == Mode::Free && !s.record,
            B_RECORD => s.record,
            _ => false,
        };
        let disabled = id == B_FREE && s.record;
        if selected {
            c.fill(br, 4.0, if id == B_RECORD { c_rgba(196, 43, 28, 1.0) } else { c_rgba(255, 255, 255, 0.14) });
        } else if s.hover_btn == id && !disabled {
            c.fill(br, 4.0, c_rgba(255, 255, 255, 0.08));
        }
        let col = if disabled { off } else { ink };
        let (cx, cy) = ((br.left + br.right) * 0.5, (br.top + br.bottom) * 0.5);
        match id {
            B_RECT => c.stroke(CRect { left: cx - 8.0, top: cy - 6.0, right: cx + 8.0, bottom: cy + 6.0 }, 1.0, col, 1.5),
            B_WINDOW => {
                let r = CRect { left: cx - 8.0, top: cy - 6.5, right: cx + 8.0, bottom: cy + 6.5 };
                c.stroke(r, 2.0, col, 1.5);
                c.fill(CRect { left: r.left, top: r.top, right: r.right, bottom: r.top + 4.0 }, 1.5, col);
            }
            B_FULL => c.text("\u{E740}", &f_glyph, br, col),
            B_FREE => {
                c.stroke(CRect { left: cx - 8.0, top: cy - 6.5, right: cx + 8.0, bottom: cy + 4.5 }, 6.0, col, 1.5);
                c.line(cx - 5.0, cy + 3.5, cx - 7.5, cy + 8.0, col, 1.5);
            }
            B_RECORD => c.text("\u{E714}", &f_glyph, br, white),
            _ => c.text("\u{E711}", &f_glyph, br, ink),
        }
    }
    // Separators before Record and Close.
    for sep_before in [B_RECORD, B_CLOSE] {
        let bx = tb_buttons()[sep_before as usize].1;
        let x = ox + bx - 6.5;
        c.line(x, 14.0, x, TB_H - 14.0, c_rgba(255, 255, 255, 0.16), 1.0);
    }

    // Hover label, like a tooltip.
    let label = match s.hover_btn {
        B_RECT => "Rectangle",
        B_WINDOW => "Window",
        B_FULL => "Full screen",
        B_FREE if s.record => "Freeform (not for recording)",
        B_FREE => "Freeform",
        B_RECORD if s.record => "Switch to screenshot",
        B_RECORD => "Record a video",
        B_CLOSE => "Close (Esc)",
        _ => "",
    };
    let hint = if label.is_empty() {
        match (md, s.record) {
            (_, true) => "Drag or pick a window to choose the area to record",
            (Mode::Rect, _) => "Drag to capture an area",
            (Mode::Window, _) => "Click a window to capture it",
            (Mode::Free, _) => "Draw around what you want to capture",
            (Mode::Full, _) => "Click anywhere to capture the full screen",
        }
    } else {
        label
    };
    if !hint.is_empty() {
        let tw = c.text_w(hint, &f_tip) + 24.0;
        let cx = ox + TB_W * 0.5;
        let tr = CRect { left: cx - tw * 0.5, top: TB_H + 8.0, right: cx + tw * 0.5, bottom: TB_H + 34.0 };
        c.fill(tr, 4.0, c_rgba(36, 36, 36, 0.95));
        c.stroke(tr, 4.0, c_rgba(255, 255, 255, 0.10), 1.0);
        c.text(hint, &f_tip, tr, ink);
    }
    if let Some([l, t, r, b]) = tell(s) {
        let (x, y) = (area.left as f32 / s.scale, area.top as f32 / s.scale);
        c.stroke(CRect { left: l - x - 2.0, top: t - y - 2.0, right: r - x + 2.0, bottom: b - y + 2.0 }, 6.0, white, 2.0);
    }

    // SAFETY: dc is the paint back buffer; the viewport origin is restored right after.
    unsafe {
        let mut old = POINT::default();
        let _ = GetViewportOrgEx(dc, &mut old);
        let _ = SetViewportOrgEx(dc, old.x + area.left, old.y + area.top, None);
        c.blit(dc);
        let _ = SetViewportOrgEx(dc, old.x, old.y, None);
    }
}

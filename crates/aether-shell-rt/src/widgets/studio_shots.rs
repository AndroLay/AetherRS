//! Edit Desktop: the pictures of widgets and parts in its lists.

use aether_widget_sdk::{WidgetStyle, WidgetSurface};
use crate::bar_fields::Look;
use crate::bar_plan::Part;
use crate::drawing::{MEMDC, RT, RT_GEN, ensure_mem, fill_rr};
use crate::prefs::look;
use crate::prelude::*;
use crate::theme::{LIGHT, PALETTE};
use crate::win::sf;
use super::board::{PREVIEW_SLOT, ensure_slot_vecs};
use super::calls::bar_part;
use super::draw::widget_draw_id;
use super::feeds::tick_now;
use super::history::wg_kind;
use super::shelf_layout::GalCard;
use super::state::WG;
use super::studio_paint::Pen;

struct Picture {
    key: String,
    w: i32,
    h: i32,
    px: Vec<u32>,
    /// When it was drawn, and when it was last shown.
    at: u64,
    used: u64,
    gen: i32,
}

static PICTURES: SyncCell<RefCell<Vec<Picture>>> = SyncCell::new(RefCell::new(Vec::new()));
/// A clock in the library may be this old (ms).
pub(super) const PICTURE_AGE: u64 = 5_000;
const PICTURES_KEPT: usize = 28;

pub(super) fn studio_pictures_free() {
    PICTURES.borrow_mut().clear();
    PICTURES.borrow_mut().shrink_to_fit();
}

/// Everything `draw` paints with the shared Direct2D target, as `w` x `h` pixels.
fn picture_take(w: i32, h: i32, draw: &dyn Fn()) -> Option<Vec<u32>> {
    use windows::Win32::Graphics::Gdi::{GdiFlush, GetCurrentObject, GetObjectW, DIBSECTION, OBJ_BITMAP};
    let rt = RT.borrow().clone()?;
    ensure_mem(w, h);
    let area = RECT { left: 0, top: 0, right: w, bottom: h };
    // SAFETY: our own target and memory DC, on the thread that owns both; nothing else draws meanwhile.
    unsafe {
        rt.BindDC(MEMDC.get(), &area).ok()?;
        rt.BeginDraw();
        rt.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
    }
    draw();
    // SAFETY: as above.
    unsafe { rt.EndDraw(None, None) }.ok()?;
    let mut dib = DIBSECTION::default();
    let size = std::mem::size_of::<DIBSECTION>() as i32;
    // SAFETY: `dib` has room for what is asked; the bitmap is a DIB section of `ensure_mem`.
    let got = unsafe {
        let _ = GdiFlush();
        GetObjectW(GetCurrentObject(MEMDC.get(), OBJ_BITMAP), size, Some((&mut dib as *mut DIBSECTION).cast()))
    };
    let (bw, bh, bits) = (dib.dsBm.bmWidth, dib.dsBm.bmHeight, dib.dsBm.bmBits as *const u32);
    if got != size || bits.is_null() || bw < w || bh < h {
        return None;
    }
    let mut out = Vec::with_capacity((w * h) as usize);
    for y in 0..h as usize {
        // SAFETY: the bitmap has `bw` x `bh` pixels of 32 bits, from the top down, and w <= bw, h <= bh.
        out.extend_from_slice(unsafe { std::slice::from_raw_parts(bits.add(y * bw as usize), w as usize) });
    }
    Some(out)
}

/// Shows the picture `key` in `r` (DIP) and draws it first when it is missing or too old. `draw` gets its size (px).
fn picture_show(pen: &Pen, key: &str, r: aether_core::canvas::Rect, age: u64, draw: &dyn Fn(f32, f32)) {
    let k = pen.k;
    let (x, y) = ((r.left * k).round() as i32, (r.top * k).round() as i32);
    let (w, h) = (((r.right - r.left) * k).round() as i32, ((r.bottom - r.top) * k).round() as i32);
    if !(4..=4000).contains(&w) || !(4..=4000).contains(&h) {
        return;
    }
    let (now, gen) = (tick_now(), RT_GEN.get());
    // While a panel is made wider the old picture is stretched; drawing all of them for every pixel would be slow.
    let pulled = WG.studio.try_borrow().is_ok_and(|s| s.grip.is_some());
    let fresh = PICTURES.borrow().iter().any(|p| p.key == key && (pulled || (p.w, p.h) == (w, h) && p.gen == gen && now.saturating_sub(p.at) < age));
    if !fresh {
        let Some(px) = picture_take(w, h, &|| draw(w as f32, h as f32)) else { return };
        let mut all = PICTURES.borrow_mut();
        all.retain(|p| p.key != key);
        if all.len() >= PICTURES_KEPT {
            if let Some(old) = all.iter().enumerate().min_by_key(|(_, p)| p.used).map(|(i, _)| i) {
                all.swap_remove(old);
            }
        }
        all.push(Picture { key: key.into(), w, h, px, at: now, used: now, gen });
    }
    if let Some(p) = PICTURES.borrow_mut().iter_mut().find(|p| p.key == key) {
        p.used = now;
        pen.c.blit_premul_bgra(&p.px, p.w, p.h, x, y, w, h);
    }
}

fn scaled(k: f32, x: f32, y: f32) -> windows_numerics::Matrix3x2 {
    windows_numerics::Matrix3x2 { M11: k, M12: 0.0, M21: 0.0, M22: k, M31: x, M32: y }
}

/// How a widget looks when it is added.
pub(super) fn widget_first_style(id: &str) -> WidgetStyle {
    let mut st = WidgetStyle::default();
    match wg_kind(id) {
        // Its tiles stand on the wallpaper by themselves.
        "flipclock" => (st.surface, st.border, st.shadow) = (WidgetSurface::Transparent, false, true),
        // Large enough to be read without a card.
        "clock" | "today" | "calendar" | "system" => (st.design, st.surface, st.border) = (1, WidgetSurface::Transparent, false),
        "network" | "mini" => st.design = 1,
        _ => {}
    }
    st
}

/// A widget from the library in `r`, which has its proportions.
pub(super) fn widget_picture(pen: &Pen, card: &GalCard, r: aether_core::canvas::Rect) {
    picture_show(pen, &format!("w {} {}", card.id, LIGHT.get()), r, PICTURE_AGE, &|w, _| {
        let Some(rt) = RT.borrow().clone() else { return };
        ensure_slot_vecs();
        let (cw, ch) = card.size;
        // SAFETY: between BeginDraw and EndDraw of `picture_take`.
        unsafe { rt.SetTransform(&scaled(w / cw.max(1.0), 0.0, 0.0)) };
        let style = widget_first_style(&card.id);
        if style.surface != WidgetSurface::Transparent {
            let mut veil = PALETTE.borrow().veil;
            veil.a = if LIGHT.get() { 0.90 } else { 0.84 };
            fill_rr(0.0, 0.0, cw, ch, sf(18.0), veil, 1.0);
        }
        widget_draw_id(&card.id, PREVIEW_SLOT, style, cw, ch);
        // SAFETY: as above.
        unsafe { rt.SetTransform(&scaled(1.0, 0.0, 0.0)) };
    });
}

/// Height of the piece of taskbar that a part is shown on (DIP).
pub(super) const PART_HIGH: f32 = 40.0;

/// Width of a part on a taskbar that lies (DIP). `None` = there is nothing to draw now, as without a battery.
pub(super) fn part_wide(p: Part) -> Option<f32> {
    bar_part(p, false).map(|(_, w)| w / sf(1.0).max(0.1))
}

/// A sign for parts that can't be drawn on this PC now.
fn part_sign(p: Part) -> &'static str {
    match p {
        Part::Apps => "\u{E71D}",
        Part::Battery => "\u{E83F}",
        Part::Usb => "\u{E88E}",
        Part::Printer => "\u{E749}",
        Part::Keyboard => "\u{E765}",
        Part::Music => "\u{E8D6}",
        Part::Event => "\u{E787}",
        Part::Timer => "\u{E916}",
        Part::Title => "\u{E737}",
        _ => "\u{E7C4}",
    }
}

/// A part as it is on the taskbar, in the middle of `r`.
pub(super) fn part_picture(pen: &Pen, p: Part, r: aether_core::canvas::Rect, age: u64) {
    let (mx, my) = ((r.left + r.right) / 2.0, (r.top + r.bottom) / 2.0);
    match p {
        // These two are only seen by what is beside them.
        Part::Gap => {
            let half = (look(Look::GapLen) as f32 * 0.5).min((r.right - r.left) * 0.4);
            for s in [-1.0f32, 1.0] {
                let q = aether_core::canvas::Rect { left: mx + s * (half + 13.0) - 11.0, top: my - 11.0, right: mx + s * (half + 13.0) + 11.0, bottom: my + 11.0 };
                pen.c.fill(q, 6.0, pen.ink(0.16));
            }
            return pen.c.line(mx - half, my, mx + half, my, pen.acc(0.9), 1.5);
        }
        Part::Line => {
            for s in [-1.0f32, 1.0] {
                let q = aether_core::canvas::Rect { left: mx + s * 20.0 - 11.0, top: my - 11.0, right: mx + s * 20.0 + 11.0, bottom: my + 11.0 };
                pen.c.fill(q, 6.0, pen.ink(0.16));
            }
            return pen.c.line(mx, my - 11.0, mx, my + 11.0, pen.ink(0.6), 1.5);
        }
        _ => {}
    }
    let Some(wide) = part_wide(p) else {
        return pen.mid(part_sign(p), &pen.g_big, r, pen.ink(0.8));
    };
    let k = ((r.right - r.left) / wide).min((r.bottom - r.top) / PART_HIGH).min(1.0);
    let (w, h) = (wide * k, PART_HIGH * k);
    let q = aether_core::canvas::Rect { left: mx - w / 2.0, top: my - h / 2.0, right: mx + w / 2.0, bottom: my + h / 2.0 };
    picture_show(pen, &format!("p {p:?} {}", LIGHT.get()), q, age, &|pw, _| {
        let Some(rt) = RT.borrow().clone() else { return };
        let full = (sf(wide), sf(PART_HIGH));
        // SAFETY: between BeginDraw and EndDraw of `picture_take`.
        unsafe { rt.SetTransform(&scaled(pw / full.0.max(1.0), 0.0, 0.0)) };
        (crate::hooks::tb().draw_part)(p, 0.0, full.0, full.1);
        // SAFETY: as above.
        unsafe { rt.SetTransform(&scaled(1.0, 0.0, 0.0)) };
    });
}

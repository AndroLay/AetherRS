//! Buttons, bars, rings and text that the pages are made of.

use crate::bar::PanHitRec;
use crate::drawing::{
    BR, D2D, RT, RT_GEN, TF_GLYPH_SM, TF_SS, TF_XS, bt_card, fill_rr, glyph, measure_text, rf, rgba, round_ends, set_color, text,
    wf_text_c,
};
use crate::notch::state::NT_MAXHIT;
use crate::prelude::*;
use crate::theme::{LIGHT, PALETTE, Palette, accents_into};
use crate::win::{sf, w12_invalidate};
use super::pages::nt_k;
use super::spoken::chosen;
use super::state::{NOTCH, NT_WND};

// Notch button records (like the boxes in features/panel_area).
const NT_HIT_EMPTY: PanHitRec = PanHitRec { r: D2D_RECT_F { left: 0.0, top: 0.0, right: 0.0, bottom: 0.0 }, id: 0 };

static NT_HIT: SyncCell<RefCell<[PanHitRec; NT_MAXHIT as usize]>> =
    SyncCell::new(RefCell::new([NT_HIT_EMPTY; NT_MAXHIT as usize]));

// ---------------------------------------------------------------- drawing: helpers
// Record a new hit area.
pub(super) fn nt_hit(l: f32, t: f32, r: f32, b: f32, id: i32) {
    let (dx, dy, k) = NOTCH.hit_space.get();
    let (l, t, r, b) = (dx + l * k, dy + t * k, dx + r * k, dy + b * k);
    let n = NOTCH.hits.get();
    if NOTCH.no_hit.get() || n >= NT_MAXHIT {
        return;
    }
    {
        let mut hits = NT_HIT.borrow_mut();
        hits[n as usize] = PanHitRec { r: rf(l, t, r, b), id };
    }
    NOTCH.hits.set(n + 1);
}

// Record a hit area and draw the background when hovered or pressed.
pub(super) fn nt_hover(l: f32, t: f32, r: f32, b: f32, rad: f32, id: i32) {
    nt_hit(l, t, r, b, id);
    if NOTCH.no_hit.get() {
        return;
    }
    let p = *PALETTE.borrow();
    if NOTCH.down.get() == id {
        fill_rr(l, t, r, b, rad, p.press, 1.0);
    } else if NOTCH.hover.get() == id {
        fill_rr(l, t, r, b, rad, p.hover, 1.0);
    }
}

// Round button: the hit box is always the size of r; when pressed the shape shrinks by 12%.
pub(super) fn nt_round_btn(cx: f32, cy: f32, r: f32, id: i32, fill: Option<D2D1_COLOR_F>) {
    nt_hit(cx - r, cy - r, cx + r, cy + r, id);
    let down = !NOTCH.no_hit.get() && NOTCH.down.get() == id;
    let hov = !NOTCH.no_hit.get() && NOTCH.hover.get() == id;
    let d = if down { r * 0.88 } else { r };
    let p = *PALETTE.borrow();
    if let Some(f) = fill {
        fill_rr(cx - d, cy - d, cx + d, cy + d, d, f, 1.0);
    }
    if down {
        fill_rr(cx - d, cy - d, cx + d, cy + d, d, p.press, 1.0);
    } else if hov {
        fill_rr(cx - d, cy - d, cx + d, cy + d, d, p.hover, 1.0);
    }
}

/// Window x as the content counts it: from its left edge and before it was made larger or smaller.
pub(super) fn nt_local(x: f32) -> f32 {
    (x - NOTCH.origin_x.get()) / nt_k()
}

/// Everything on this picture that can be clicked, in pixels of the window. What comes later lies above.
pub(super) fn nt_hits() -> Vec<(i32, aether_core::uia::Area)> {
    let (x, y, k) = (NOTCH.origin_x.get(), NOTCH.origin_y.get(), nt_k());
    let place = |r: &D2D_RECT_F| [x + r.left * k, y + r.top * k, x + r.right * k, y + r.bottom * k];
    NT_HIT.borrow()[..NOTCH.hits.get().max(0) as usize].iter().map(|h| (h.id, place(&h.r))).collect()
}

/// Where the thing `id` was drawn last, in the same measure as `nt_local`.
pub(super) fn nt_hit_rect(id: i32) -> Option<D2D_RECT_F> {
    let hits = NT_HIT.borrow();
    hits[..NOTCH.hits.get().max(0) as usize].iter().rev().find(|h| h.id == id).map(|h| h.r)
}

// Id of the last (topmost) hit area under point (x, y) in window coordinates; -1 when none.
pub(super) fn nt_hit_at(x: i32, y: i32) -> i32 {
    let (lx, ly) = (nt_local(x as f32), (y as f32 - NOTCH.origin_y.get()) / nt_k());
    let hits = NT_HIT.borrow();
    for i in (0..NOTCH.hits.get()).rev() {
        let r = &hits[i as usize].r;
        if lx >= r.left && lx < r.right && ly >= r.top && ly < r.bottom {
            return hits[i as usize].id;
        }
    }
    -1
}

// Notch background card.
pub(super) fn nt_card(l: f32, t: f32, r: f32, b: f32) {
    let p = *PALETTE.borrow();
    bt_card(l, t, r, b, sf(16.0), &p.chip, &p.line, 1.0);
}

// Small text chip; `on` uses the accent color.
pub(super) fn nt_chip(l: f32, t: f32, r: f32, b: f32, s: &str, id: i32, on: bool) {
    let rad = (b - t) * 0.5;
    let p = *PALETTE.borrow();
    if on {
        chosen(id);
        bt_card(l, t, r, b, rad, &p.accent_soft, &p.accent_line, 1.0);
    } else {
        fill_rr(l, t, r, b, rad, p.chip_hover, 1.0);
    }
    nt_hover(l, t, r, b, rad, id);
    let c = if on { p.accent_ink } else { p.text };
    // long labels are shortened to the chip so they never run into the next chip
    let label = nt_fit(s, TF_XS.borrow().as_ref(), (r - l - sf(8.0)).max(sf(8.0)));
    wf_text_c(&label, TF_XS.borrow().as_ref(), (l + r) * 0.5, t, b, &c);
}

// Labeled pill button.
pub(super) fn nt_button(l: f32, t: f32, r: f32, b: f32, s: &str, id: i32, accent: bool) {
    let rad = (b - t) * 0.5;
    let p = *PALETTE.borrow();
    if accent {
        fill_rr(l, t, r, b, rad, p.accent, 1.0);
    } else {
        bt_card(l, t, r, b, rad, &p.chip, &p.line, 1.0);
    }
    nt_hover(l, t, r, b, rad, id);
    let c = if accent { crate::hooks::on_accent(p.accent) } else { p.text };
    let label = nt_fit(s, TF_SS.borrow().as_ref(), (r - l - sf(8.0)).max(sf(8.0)));
    wf_text_c(&label, TF_SS.borrow().as_ref(), (l + r) * 0.5, t, b, &c);
}

// Flat progress bar; frac < 0 means empty.
pub(super) fn nt_bar(l: f32, cy: f32, r: f32, th: f32, frac: f32, c: D2D1_COLOR_F) {
    let p = *PALETTE.borrow();
    fill_rr(l, cy - th * 0.5, r, cy + th * 0.5, th * 0.5, p.track, 1.0);
    if frac < 0.0 {
        return;
    }
    let frac = frac.min(1.0);
    if frac > 0.005 {
        fill_rr(l, cy - th * 0.5, l + (r - l) * frac, cy + th * 0.5, th * 0.5, c, 1.0);
    }
}

// DrawEllipse with brush BR and width sw (used by rings).
fn nt_draw_ellipse(e: &D2D1_ELLIPSE, sw: f32) {
    let rt_g = RT.borrow();
    let br_g = BR.borrow();
    if let (Some(rt), Some(br)) = (rt_g.as_ref(), br_g.as_ref()) {
        let brush: &ID2D1Brush = br;
        unsafe { rt.DrawEllipse(e, brush, sw, None::<&ID2D1StrokeStyle>) };
    }
}

// Progress ring: full track then an arc of frac starting at 12 o'clock.
pub(super) fn nt_ring(cx: f32, cy: f32, r: f32, sw: f32, frac: f32, c: D2D1_COLOR_F) {
    let e = D2D1_ELLIPSE { point: Vector2 { X: cx, Y: cy }, radiusX: r, radiusY: r };
    let track = PALETTE.borrow().track;
    set_color(track, 1.0);
    nt_draw_ellipse(&e, sw);
    if frac <= 0.002 {
        return;
    }
    set_color(c, 1.0);
    if frac >= 0.998 {
        nt_draw_ellipse(&e, sw);
        return;
    }
    thread_local! {
        static NT_ARC_CACHE: RefCell<Option<(i32, [i32; 4], ID2D1PathGeometry)>> = const { RefCell::new(None) };
    }
    let gen = RT_GEN.get();
    let key = [
        (cx * 4.0).round() as i32,
        (cy * 4.0).round() as i32,
        (r * 4.0).round() as i32,
        (frac * 1000.0).round() as i32,
    ];
    let pg = NT_ARC_CACHE.with(|cell| -> Option<ID2D1PathGeometry> {
        let mut guard = cell.borrow_mut();
        if let Some((g, k, geo)) = guard.as_ref() {
            if *g == gen && *k == key {
                return Some(geo.clone());
            }
        }
        let d2d = D2D.borrow().as_ref().cloned()?;
        let pg = unsafe { d2d.CreatePathGeometry() }.ok()?;
        let sk = unsafe { pg.Open() }.ok()?;
        let a0 = -std::f32::consts::FRAC_PI_2;
        let a1 = a0 + frac * std::f32::consts::TAU;
        let p0 = Vector2 { X: cx + r * a0.cos(), Y: cy + r * a0.sin() };
        let p1 = Vector2 { X: cx + r * a1.cos(), Y: cy + r * a1.sin() };
        let arc = D2D1_ARC_SEGMENT {
            point: p1,
            size: D2D_SIZE_F { width: r, height: r },
            rotationAngle: 0.0,
            sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
            arcSize: if frac > 0.5 { D2D1_ARC_SIZE_LARGE } else { D2D1_ARC_SIZE_SMALL },
        };
        unsafe {
            sk.BeginFigure(p0, D2D1_FIGURE_BEGIN_HOLLOW);
            sk.AddArc(&arc);
            sk.EndFigure(D2D1_FIGURE_END_OPEN);
        }
        let _ = unsafe { sk.Close() };
        *guard = Some((gen, key, pg.clone()));
        Some(pg)
    });
    let Some(pg) = pg else { return };
    let rt_g = RT.borrow();
    let br_g = BR.borrow();
    let round_g = round_ends();
    if let (Some(rt), Some(br)) = (rt_g.as_ref(), br_g.as_ref()) {
        let brush: &ID2D1Brush = br;
        let geo: &ID2D1Geometry = &pg;
        match round_g.as_ref() {
            Some(sty) => unsafe { rt.DrawGeometry(geo, brush, sw, sty) },
            None => unsafe { rt.DrawGeometry(geo, brush, sw, None::<&ID2D1StrokeStyle>) },
        }
    }
}

/// Round slider handle that grows a little while hot.
pub(super) fn nt_knob(x: f32, y: f32, hot: bool, down: bool, c: D2D1_COLOR_F) {
    let p = *PALETTE.borrow();
    let o = if down { sf(8.0) } else if hot { sf(7.0) } else { sf(5.5) };
    fill_rr(x - o, y - o + sf(1.0), x + o, y + o + sf(1.0), o, p.shadow, 0.6);
    fill_rr(x - o, y - o, x + o, y + o, o, rgba(255, 255, 255, 1.0), 1.0);
    let i = o * 0.52;
    fill_rr(x - i, y - i, x + i, y + i, i, c, 1.0);
}

/// Ink for text on a filled accent shape: dark on bright colours, white on dark ones.
pub(super) fn nt_on(c: &D2D1_COLOR_F) -> D2D1_COLOR_F {
    if 0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b > 0.58 { rgba(16, 18, 34, 1.0) } else { rgba(255, 255, 255, 1.0) }
}

/// Load colour for the system bars: calm, then amber, then red.
pub(super) fn nt_load_color(v: f32) -> D2D1_COLOR_F {
    if v >= 90.0 {
        rgba(232, 72, 85, 1.0)
    } else if v >= 75.0 {
        rgba(245, 166, 35, 1.0)
    } else {
        PALETTE.borrow().accent
    }
}

// Right-aligned text at the edge of r (BtTextR; panel_area::text_right is the same for the panels).
pub(super) fn nt_text_r(s: &str, f: Option<&IDWriteTextFormat>, r: f32, t: f32, b: f32, c: D2D1_COLOR_F) {
    let w = measure_text(s, f) + sf(2.0);
    text(s, f, r - w, t, r, b, c, 1.0);
}

// NUL-terminated UTF-16 buffer to String.
pub(super) fn nt_wstr(w: &[u16]) -> String {
    let n = w.iter().position(|&c| c == 0).unwrap_or(w.len());
    String::from_utf16_lossy(&w[..n])
}

thread_local! {
    // Cache of the last truncated text (text, width, result) to avoid remeasuring on every paint.
    static NT_FIT_CACHE: std::cell::RefCell<(String, i32, String)> =
        const { std::cell::RefCell::new((String::new(), -1, String::new())) };
}

// Truncate `s` to fit in `maxw` with a trailing ellipsis. Text that already fits is returned as is.
pub(super) fn nt_fit(s: &str, f: Option<&IDWriteTextFormat>, maxw: f32) -> String {
    if s.is_empty() || measure_text(s, f) <= maxw {
        return s.to_string();
    }
    let key_w = maxw.floor() as i32;
    let hit = NT_FIT_CACHE.with(|c| {
        let c = c.borrow();
        if c.0 == s && c.1 == key_w { Some(c.2.clone()) } else { None }
    });
    if let Some(v) = hit {
        return v;
    }
    // Binary search for the longest prefix that fits together with the ellipsis.
    let chars: Vec<char> = s.chars().collect();
    let (mut lo, mut hi) = (0usize, chars.len());
    while lo < hi {
        let mid = (lo + hi + 1) / 2;
        let cand: String = chars[..mid].iter().collect::<String>() + "\u{2026}";
        if measure_text(&cand, f) <= maxw {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    let out: String = chars[..lo].iter().collect::<String>() + "\u{2026}";
    NT_FIT_CACHE.with(|c| *c.borrow_mut() = (s.to_string(), key_w, out.clone()));
    out
}

/// A small button with a sign instead of words.
pub(super) fn nt_sign(l: f32, t: f32, r: f32, b: f32, g: u16, id: i32) {
    let p = *PALETTE.borrow();
    let rad = (b - t) * 0.5;
    fill_rr(l, t, r, b, rad, p.chip_hover, 1.0);
    nt_hover(l, t, r, b, rad, id);
    glyph(g, TF_GLYPH_SM.borrow().as_ref(), (l + r) * 0.5, (t + b) * 0.5, sf(8.0), p.text, 1.0);
}

/// Windows 11 toggle (40x20): on = accent fill + white knob on the right; off = outline + knob on the left.
pub(super) fn nt_switch(r: f32, cy: f32, on: bool, id: i32) {
    let p = *PALETTE.borrow();
    let (w, h) = (sf(40.0), sf(20.0));
    let (l, t) = (r - w, cy - h * 0.5);
    nt_hit(l - sf(6.0), t - sf(6.0), r + sf(4.0), t + h + sf(6.0), id);
    let hov = !NOTCH.no_hit.get() && NOTCH.hover.get() == id;
    let down = !NOTCH.no_hit.get() && NOTCH.down.get() == id;
    let kr = if down { sf(7.0) } else if hov { sf(6.0) } else { sf(5.0) };
    if on {
        chosen(id);
        fill_rr(l, t, r, t + h, h * 0.5, p.accent, if hov { 0.9 } else { 1.0 });
        fill_rr(r - h * 0.5 - kr, cy - kr, r - h * 0.5 + kr, cy + kr, kr, rgba(255, 255, 255, 1.0), 1.0);
    } else {
        let fill = if hov { p.hover } else { p.chip };
        bt_card(l, t, r, t + h, h * 0.5, &fill, &p.sub, 1.0);
        fill_rr(l + h * 0.5 - kr, cy - kr, l + h * 0.5 + kr, cy + kr, kr, p.sub, 1.0);
    }
}

/// Segmented control (single choice); `sel` = selected index, id = id0 + index.
pub(super) fn nt_segment(l: f32, t: f32, r: f32, b: f32, labels: &[&str], sel: usize, id0: i32) {
    let p = *PALETTE.borrow();
    let rad = sf(6.0);
    bt_card(l, t, r, b, rad, &p.chip_hover, &p.line, 1.0);
    let n = labels.len().max(1) as f32;
    let sw = (r - l) / n;
    for (i, s) in labels.iter().enumerate() {
        let sl = l + sw * i as f32;
        let id = id0 + i as i32;
        if i == sel {
            chosen(id);
            bt_card(sl + sf(2.0), t + sf(2.0), sl + sw - sf(2.0), b - sf(2.0), rad - sf(1.0), &p.chip, &p.line, 1.0);
            // small accent line under the selection, like the Windows 11 segmented picker
            let cx = sl + sw * 0.5;
            fill_rr(cx - sf(8.0), b - sf(5.0), cx + sf(8.0), b - sf(3.0), sf(1.0), p.accent, 1.0);
            nt_hit(sl, t, sl + sw, b, id);
        } else {
            nt_hover(sl + sf(2.0), t + sf(2.0), sl + sw - sf(2.0), b - sf(2.0), rad - sf(1.0), id);
        }
        let c = if i == sel { p.text } else { p.sub };
        wf_text_c(s, TF_XS.borrow().as_ref(), sl + sw * 0.5, t, b - sf(2.0), &c);
    }
}

/// One settings row: title + description on the left (up to `tr`), the caller draws the control on the right.
pub(super) fn nt_set_row(l: f32, t: f32, tr: f32, h: f32, title: &str, desc: &str) {
    let p = *PALETTE.borrow();
    if desc.is_empty() {
        text(title, TF_SS.borrow().as_ref(), l, t, tr, t + h, p.text, 1.0);
    } else {
        let m = (h - sf(34.0)).max(0.0) * 0.5;
        text(title, TF_SS.borrow().as_ref(), l, t + m, tr, t + m + sf(18.0), p.text, 1.0);
        text(desc, TF_XS.borrow().as_ref(), l, t + m + sf(17.0), tr, t + m + sf(34.0), p.sub, 1.0);
    }
}

/// While the notch is drawn, the palette has the notch's own accent color, if one was chosen.
pub(super) struct NotchAccent(pub(super) Option<Palette>);

impl NotchAccent {
    pub(super) fn begin() -> NotchAccent {
        let c = crate::prefs::NOTCH_ACCENT.get();
        if c == u32::MAX {
            return NotchAccent(None);
        }
        let mut p = PALETTE.borrow_mut();
        let was = *p;
        accents_into(&mut p, rgba((c >> 16 & 0xFF) as i32, (c >> 8 & 0xFF) as i32, (c & 0xFF) as i32, 1.0), LIGHT.get());
        NotchAccent(Some(was))
    }
}

impl Drop for NotchAccent {
    fn drop(&mut self) {
        if let Some(was) = self.0 {
            *PALETTE.borrow_mut() = was;
        }
    }
}

// Refresh the whole notch client (equivalent of InvalidateRect(g_nt, nullptr, FALSE)).
pub(super) fn nt_inval() {
    let h = NT_WND.get();
    if h.0.is_null() {
        return;
    }
    // h is not null; w12_invalidate posts WM_W12_RENDER for layered windows (notch_render).
    let _ = w12_invalidate(h, None, false);
}

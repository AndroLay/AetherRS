//! One picture of the notch.

use crate::contrast;
use crate::bar::{IT_CLOCK, IT_TCLOCK, layer_present, seen_on_top};
use crate::bar_fields::Look;
use crate::clock::{DATE_SHORT, TIME};
use crate::drawing::{
    MEMDC, RT, TF_BS, TF_GLYPH_MD, TF_S, TF_SS, TF_XS, bt_card, create_target, ensure_mem, fill_rr, glyph, measure_text,
    mix_c, rf, rgba, stroke_rr, text,
};
use crate::mica::{mica_begin, surface};
use crate::notch::state::{NTT_HOME, NTT_NOTES, NTT_TIMER, NT_IDLE};
use crate::prefs::look_on;
use crate::prelude::*;
use crate::theme::PALETTE;
use crate::win::{sf, w12_invalidate};
use super::calendar::nt_cal_tab;
use super::downloads_tab::nt_down_tab;
use super::edit::{NT_EDIT_LANE, nt_draw_lane, nt_draw_note_edit};
use super::studio;
use super::focus::{nt_timer_tab, pm, pm_state};
use super::home::{nt_home_activity, nt_home_clock, nt_home_media, nt_home_sys, nt_home_timer};
use super::hud::nt_status;
use super::ids::{
    NI_BODY, NI_EDIT, NI_SET, NI_TAB, NTT_CAL, NTT_CUSTOM, NTT_DOWN, NTT_NOTIF, NTT_SHELF,
};
use super::messages::nt_notif_tab;
use super::notes::{nt_note_row, nt_note_visible, nt_notes_tab};
use super::pages::{CARDS, PAGES, nt_cards, nt_columns, nt_content, nt_custom_tab, nt_k, nt_page_label, nt_pages};
use super::parts::{NotchAccent, nt_card, nt_hit, nt_hover, nt_text_r};
use super::place::{beside_clock, nt_cur, nt_ear, nt_hanging, nt_target};
use super::settings_tab::nt_settings_tab;
use super::shelf::nt_shelf_tab;
use super::song::{nt_always, nt_has_media};
use super::state::{NOTCH, NT_SHADOW, NT_STATE, NT_WND};

const NT_GREETS: f32 = 780.0;
static NT_LAYER_AUTO: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(true));

pub(super) fn nt_draw_open(w: f32, h: f32) {
    let p = *PALETTE.borrow();
    let pad = sf(crate::prefs::NOTCH_PAD.get().clamp(8, 24) as f32);
    let gap = sf(crate::prefs::NOTCH_GAP.get().clamp(6, 20) as f32);
    let t0 = pad;
    let t1 = pad + sf(32.0);
    let cy = (t0 + t1) * 0.5;
    // the open tab shows its name; the others are icons
    const TABS: [(i32, u16, &str); 8] = [
        (NTT_HOME, 0xE80F, "Home"),
        (NTT_DOWN, 0xE896, "Downloads"),
        (NTT_SHELF, 0xE8B7, "Shelf"),
        (NTT_TIMER, 0xE916, "Timer"),
        (NTT_NOTES, 0xE70B, "Notes"),
        (NTT_NOTIF, 0xEA8F, "Notifications"),
        (NTT_CAL, 0xE787, "Calendar"),
        (NTT_CUSTOM, 0xE734, "Custom"),
    ];
    let tab = NOTCH.tab.get();
    let on_set = NOTCH.settings_open.get();
    let on_edit = NOTCH.edit.on.get();
    let shelf_n = NOTCH.shelf.items.borrow().len();
    // badge follows the worker history, so dismissed items stop counting
    let notif_n = crate::notifications::history_len();
    let rad = sf(16.0);
    let mut x = pad;
    let mut tab_rects: Vec<(usize, (f32, f32))> = Vec::with_capacity(8);
    for (tid, g, default_name) in nt_pages().into_iter().filter_map(|n| TABS.iter().find(|t| t.0 == n).copied()) {
        let on = !on_set && tab == tid;
        let label = nt_page_label(tid, default_name);
        let badge = match tid {
            NTT_SHELF if shelf_n > 99 => "99+".to_string(),
            NTT_SHELF if shelf_n > 0 => shelf_n.to_string(),
            _ => String::new(),
        };
        let mut tw = sf(34.0);
        if on {
            tw += measure_text(&label, TF_SS.borrow().as_ref()) + sf(8.0);
        }
        if !badge.is_empty() {
            tw += measure_text(&badge, TF_XS.borrow().as_ref()) + sf(8.0);
        }
        if on {
            super::spoken::chosen(NI_TAB + tid);
            fill_rr(x, t0, x + tw, t1, rad, p.accent_soft, 1.0);
        } else if on_edit {
            bt_card(x, t0, x + tw, t1, rad, &rgba(0, 0, 0, 0.0), &p.accent_line, 1.0);
        }
        nt_hover(x, t0, x + tw, t1, rad, NI_TAB + tid);
        if let Some(pidx) = PAGES.iter().position(|(_, id)| *id == tid) {
            tab_rects.push((pidx, (x, x + tw)));
        }
        let c = if on { p.accent_ink } else { p.sub };
        glyph(g, TF_GLYPH_MD.borrow().as_ref(), x + sf(17.0), cy, sf(9.0), c, 1.0);
        if on {
            text(&label, TF_SS.borrow().as_ref(), x + sf(31.0), t0, x + tw, t1, p.text, 1.0);
        }
        if !badge.is_empty() {
            nt_text_r(&badge, TF_XS.borrow().as_ref(), x + tw - sf(9.0), t0, t1, p.accent_ink);
        } else if tid == NTT_NOTIF && notif_n > 0 && !on {
            let dr = sf(3.0);
            let (dx, dy) = (x + sf(23.0), t0 + sf(6.0));
            fill_rr(dx, dy, dx + dr * 2.0, dy + dr * 2.0, dr, p.accent, 1.0);
        }
        x += tw + sf(4.0);
    }
    *NOTCH.edit.tab_rects.borrow_mut() = tab_rects.clone();
    // Draw live drag drop-indicator on tabs during Edit Mode drag-and-drop
    if on_edit && NOTCH.edit.dragging.get() && NOTCH.edit.drag_kind.get() == 1 {
        let cx = NOTCH.edit.drag_x.get();
        let drop_x = tab_rects
            .iter()
            .find(|(_, (l, r))| cx < (*l + *r) * 0.5)
            .map(|(_, (l, _))| *l - sf(2.0))
            .or_else(|| tab_rects.last().map(|(_, (_, r))| *r + sf(2.0)))
            .unwrap_or(pad);
        fill_rr(drop_x - sf(1.5), t0 + sf(2.0), drop_x + sf(1.5), t1 - sf(2.0), sf(1.5), p.accent, 1.0);
    }
    // right side: status, time, date, edit pencil, then the gear
    let gs = sf(32.0);
    let gl = w - pad - gs;
    if on_set {
        fill_rr(gl, t0, gl + gs, t1, rad, p.accent_soft, 1.0);
    }
    nt_hover(gl, t0, gl + gs, t1, rad, NI_SET);
    glyph(0xE713, TF_GLYPH_MD.borrow().as_ref(), gl + gs * 0.5, cy, sf(9.0), if on_set { p.accent_ink } else { p.sub }, 1.0);
    let el = gl - sf(4.0) - gs;
    if on_edit {
        fill_rr(el, t0, el + gs, t1, rad, p.accent_soft, 1.0);
    }
    nt_hover(el, t0, el + gs, t1, rad, NI_EDIT);
    glyph(0xE70F, TF_GLYPH_MD.borrow().as_ref(), el + gs * 0.5, cy, sf(9.0), if on_edit { p.accent_ink } else { p.sub }, 1.0);
    let mut rx = el - sf(10.0);
    // the greeting on Home already shows the time and date
    let mut cards = nt_cards();
    if cards.len() == CARDS.len() && w < sf(NT_GREETS) {
        cards.retain(|c| *c != 0); // a narrow screen
    }
    let greets = cards.contains(&0);
    // and a bar right above needs no second clock below it
    let mon = crate::monitors::target_monitor().monitor;
    let clock = seen_on_top(&mon, &[IT_TCLOCK, IT_CLOCK]);
    if (on_set || tab != NTT_HOME || !greets) && !(clock && look_on(Look::ClockDay)) {
        let ds = DATE_SHORT.borrow().clone();
        let tm = if clock { String::new() } else { TIME.borrow().clone() };
        let dw = measure_text(&ds, TF_S.borrow().as_ref());
        let tw = measure_text(&tm, TF_BS.borrow().as_ref());
        if rx - dw - tw - sf(18.0) > x {
            nt_text_r(&ds, TF_S.borrow().as_ref(), rx, t0, t1, p.sub);
            nt_text_r(&tm, TF_BS.borrow().as_ref(), rx - dw - sf(8.0), t0, t1, p.text);
            rx -= dw + tw + sf(24.0);
        }
    }
    if rx - sf(110.0) > x {
        // narrow screen: the status cluster is skipped
        nt_status(rx, cy, TF_XS.borrow().as_ref(), p.panel, Some(&mon));
    }
    let b0 = t1 + sf(10.0);
    let note = nt_note_visible();
    let arranged = on_edit && !on_set && tab == NTT_HOME;
    let b1 = if arranged || note {
        h - pad - sf(34.0) - sf(10.0)
    } else {
        h - pad
    };
    if on_set {
        nt_settings_tab(pad, b0, w - pad, b1);
    } else if tab == NTT_HOME {
        // While music has a card, a download or another activity takes the place of the idle timer.
        let act = nt_has_media() && pm_state(&pm()) == 0 && crate::island_host::primary_activity().is_some();
        let cols = nt_columns(&cards, w, pad, gap);
        let top = if arranged { b0 + sf(NT_EDIT_LANE) } else { b0 };
        for (card, (l, r)) in cards.iter().zip(&cols) {
            match card {
                0 => nt_home_clock(*l, top, *r, b1),
                1 => nt_home_media(*l, top, *r, b1),
                2 => {
                    if act {
                        nt_card(*l, top, *r, b1);
                    }
                    if !act || !nt_home_activity(*l, top, *r, b1) {
                        nt_home_timer(*l, top, *r, b1);
                    }
                }
                _ => nt_home_sys(*l, top, *r, b1),
            }
            if on_edit {
                let chosen = NOTCH.edit.card.get() == *card as i32;
                let (line, wide) = if chosen { (&p.accent, 3.0) } else { (&p.accent_line, 1.5) };
                bt_card(*l, b0, *r, b1, sf(16.0), &rgba(0, 0, 0, 0.0), line, wide);
                nt_draw_lane(*card, *l, b0, *r, cards.len() > 1);
            }
        }
        // Draw live drag drop-indicator between cards during Edit Mode drag-and-drop
        if on_edit && NOTCH.edit.dragging.get() && NOTCH.edit.drag_kind.get() == 2 {
            let cx = NOTCH.edit.drag_x.get();
            let drop_x = cols
                .iter()
                .find(|(l, r)| cx < (*l + *r) * 0.5)
                .map(|(l, _)| *l - gap * 0.5)
                .or_else(|| cols.last().map(|(_, r)| *r + sf(3.0)))
                .unwrap_or(pad);
            fill_rr(drop_x - sf(2.0), b0 + sf(6.0), drop_x + sf(2.0), b1 - sf(6.0), sf(2.0), p.accent, 1.0);
        }
        *NOTCH.columns.borrow_mut() = cards.into_iter().zip(cols).collect();
        if arranged {
            nt_draw_note_edit(pad, h - pad - sf(34.0), w - pad, h - pad);
        }
    } else if tab == NTT_CUSTOM {
        nt_custom_tab(w, pad, gap, b0, b1);
    } else if tab == NTT_DOWN {
        nt_down_tab(pad, b0, w - pad, b1);
    } else if tab == NTT_SHELF {
        nt_shelf_tab(pad, b0, w - pad, b1);
    } else if tab == NTT_TIMER {
        nt_timer_tab(pad, b0, w - pad, b1);
    } else if tab == NTT_NOTIF {
        nt_notif_tab(pad, b0, w - pad, b1);
    } else if tab == NTT_CAL {
        nt_cal_tab(pad, b0, w - pad, b1);
    } else {
        nt_notes_tab(pad, b0, w - pad, b1);
    }
    if note {
        nt_note_row(pad, h - pad - sf(34.0), w - pad, h - pad);
    }
}

/// How strong the glass has to be for its text to be read: as strong as chosen, or stronger where the wallpaper behind
/// it is too much like the text. `seen` is how light the wallpaper is and how much that differs, `None` when it moves.
/// The setting itself is never changed.
fn readable(glass: D2D1_COLOR_F, text: D2D1_COLOR_F, sub: D2D1_COLOR_F, seen: Option<(f32, f32)>) -> f32 {
    let light = |c: [f32; 3]| {
        let v = c.map(|x| if x <= 0.04045 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) });
        0.2126 * v[0] + 0.7152 * v[1] + 0.0722 * v[2]
    };
    let over = |c: D2D1_COLOR_F, a: f32, below: [f32; 3]| {
        let mix = |t: f32, b: f32| t * a + b * (1.0 - a);
        [mix(c.r, below[0]), mix(c.g, below[1]), mix(c.b, below[2])]
    };
    let text_is_light = light([text.r, text.g, text.b]) > 0.5;
    // The part of the wallpaper that is most like the text.
    let behind = match (seen, text_is_light) {
        (Some((mean, spread)), true) => (mean + spread * 0.5).min(1.0),
        (Some((mean, spread)), false) => (mean - spread * 0.5).max(0.0),
        (None, true) => 1.0,
        (None, false) => 0.0,
    };
    let good = |a: f32| {
        let ground = over(glass, a, [behind; 3]);
        [(text, 4.5), (sub, 3.0)].iter().all(|(c, least)| {
            let (x, y) = (light(over(*c, c.a, ground)) + 0.05, light(ground) + 0.05);
            x.max(y) / x.min(y) >= *least
        })
    };
    // A colour that is too much like the text by itself gets no better with more of it.
    (0..=20).map(|i| glass.a + (1.0 - glass.a) * i as f32 / 20.0).find(|a| good(*a)).unwrap_or(glass.a)
}

// Draw the whole island: shadow, surface, then content (or a crossfade while animating).
pub(super) fn notch_render() {
    let h = NT_WND.get();
    if h.0.is_null() {
        return;
    }
    // SAFETY: h is not null; RemovePropW only removes a property marker owned by this window.
    let _ = unsafe { RemovePropW(h, w!("w12p")) };
    if !NOTCH.shown.get() {
        return;
    }
    if NT_STATE.get() == NT_IDLE && !nt_always() && NOTCH.progress.get() >= 1.0 {
        return; // hidden: clock/theme changes need no drawing
    }
    let Some(rt) = RT.borrow().as_ref().cloned() else {
        return;
    };
    let _own = NotchAccent::begin();
    let p = *PALETTE.borrow();
    let g = nt_cur();
    // A notch that hangs from the edge of the screen: round only at the bottom, with a small curve where it begins.
    let hangs = crate::prefs::NOTCH_SHAPE.get() != 0;
    let ear = nt_ear(g.h);
    let hang_rad = if ear > 0.0 { g.rad.min(g.h * 0.5) } else { sf(crate::prefs::NOTCH_CORNERS.get() as f32) };
    let m = (sf(NT_SHADOW) * g.e).max(ear); // shadow room, only while open
    let mon = crate::monitors::target_monitor().monitor;
    let sw = (mon.right - mon.left).max(640);
    let align_margin = sf(16.0);
    let left_of = |w: f32| match crate::prefs::NOTCH_ALIGN.get() {
        1 => mon.left as f32 + align_margin,
        2 => (mon.right as f32 - w - align_margin).max(mon.left as f32 + align_margin),
        _ => mon.left as f32 + beside_clock(w, g.e, sw as f32).unwrap_or((sw as f32 - w) * 0.5),
    };
    let shape_x = left_of(g.w);
    let shape_y = mon.top as f32 + g.y;
    // While arranging the window reaches over the panel as well.
    let panel = studio::open().then(|| {
        let r = studio::place(&mon, NOTCH.target.get().y, g.y + g.h);
        rf(r.left + mon.left as f32, r.top + mon.top as f32, r.right + mon.left as f32, r.bottom + mon.top as f32)
    });
    let pm = sf(12.0); // room for its shadow
    let x0 = panel.map_or(shape_x - m, |r| (shape_x - m).min(r.left - pm)).floor() as i32;
    let y0 = (shape_y - m).floor() as i32;
    let sx = shape_x - x0 as f32;
    let sy = shape_y - y0 as f32;
    let ww = panel.map_or(sx + g.w + m, |r| (sx + g.w + m).max(r.right + pm - x0 as f32)).ceil() as i32 + 1;
    let wh = panel.map_or(sy + g.h + m, |r| (sy + g.h + m).max(r.bottom + pm - y0 as f32)).ceil() as i32 + 1;
    let wr = RECT { left: x0, top: y0, right: x0 + ww, bottom: y0 + wh };
    ensure_mem(ww, wh);
    let br = RECT { left: 0, top: 0, right: ww, bottom: wh };
    // SAFETY: MEMDC was created by ensure_mem; br lives for the BindDC call.
    let bind = unsafe { rt.BindDC(MEMDC.get(), &br) };
    if bind.is_err() {
        create_target();
        let _ = w12_invalidate(h, None, false);
        return;
    }
    NOTCH.hits.set(0);
    NOTCH.chosen.borrow_mut().clear();
    NOTCH.no_hit.set(false);
    NOTCH.origin_x.set(sx);
    NOTCH.origin_y.set(sy);
    let o = Matrix3x2 { M11: 1.0, M12: 0.0, M21: 0.0, M22: 1.0, M31: sx, M32: sy };
    let ident = Matrix3x2 { M11: 1.0, M12: 0.0, M21: 0.0, M22: 1.0, M31: 0.0, M32: 0.0 };
    // SAFETY: rt is valid and bound to MEMDC; BeginDraw and EndDraw are paired below.
    unsafe {
        rt.BeginDraw();
        rt.Clear(Some(&rgba(0, 0, 0, 0.0)));
        rt.SetTransform(&o);
    }
    mica_begin(h, &wr);
    let shadow_k = (crate::prefs::NOTCH_SHADOW.get().clamp(0, 100) as f32) / 100.0;
    let k = nt_k();
    if g.e > 0.01 && shadow_k > 0.01 {
        // Outer-only shadow matching the exact active shape so Notch / Rectangle / Dynamic NEVER show
        // a dark rounded Island capsule bleeding through behind a semi-transparent surface!
        let n: i32 = if NOTCH.progress.get() < 1.0 { 3 } else { 6 };
        if hangs {
            let transparent = rgba(0, 0, 0, 0.0);
            for i in 1..=n {
                let sw = sf((i * 12 / n) as f32).max(1.5);
                let mut sc = p.shadow;
                sc.a *= (0.34 * shadow_k / n as f32 * g.e).clamp(0.0, 0.25);
                // Stroke-only outer halo along the exact hanging notch/rectangle contour (zero inner bleed).
                nt_hanging(&rt, g.w, g.h + sf(1.0), hang_rad, ear, g.loose, transparent, sc);
                let _ = sw;
            }
        } else {
            for i in 1..=n {
                let e = sf((i * 12 / n) as f32);
                let a = (0.38 * shadow_k / n as f32 * g.e).clamp(0.0, 0.28);
                stroke_rr(-e * 0.5, -e * 0.3 + sf(2.5), g.w + e * 0.5, g.h + e * 0.6 + sf(2.5), g.rad + e * 0.5, p.shadow, a, e.max(1.5));
            }
        }
    }
    let style = crate::prefs::NOTCH_STYLE.get();
    let op_f = (crate::prefs::NOTCH_OPACITY.get() as f32 / 100.0).clamp(0.20, 1.0);
    let mut bg_col = match style {
        1 => {
            let mut c = mix_c(p.veil, p.panel, g.e);
            c.a = (op_f * 0.68).clamp(0.18, 0.85);
            c
        }
        2 => {
            let mut c = mix_c(p.veil, p.panel, g.e);
            c.a = 1.0;
            c
        }
        3 => {
            let mut c = mix_c(p.panel, p.accent, 0.30);
            c.a = op_f;
            c
        }
        4 => {
            let hex = crate::prefs::NOTCH_COLOR.get();
            rgba(((hex >> 16) & 0xFF) as i32, ((hex >> 8) & 0xFF) as i32, (hex & 0xFF) as i32, op_f)
        }
        _ => {
            let mut c = mix_c(p.veil, p.panel, g.e);
            if op_f < 0.99 {
                c.a = (c.a * op_f / 0.84).clamp(0.25, 1.0);
            }
            c
        }
    };
    if let Some(h) = contrast::now() {
        bg_col = h.ground;
    }
    if bg_col.a < 0.9 {
        // Where it is going to be, so that the glass doesn't change its strength on the way.
        let to = NOTCH.target.get();
        let (x, y) = (left_of(to.w) as i32, mon.top + to.y as i32);
        let area = RECT { left: x, top: y, right: x + to.w as i32, bottom: y + to.h as i32 };
        let seen = if crate::hooks::wallapps_live_here() { None } else { crate::mica::wallpaper_light(area) };
        bg_col.a = readable(bg_col, p.text, p.sub, seen);
    }
    let border_col = match crate::prefs::NOTCH_BORDER.get() {
        _ if contrast::now().is_some() => p.line,
        0 => rgba(0, 0, 0, 0.0),
        2 => p.accent_line,
        _ => p.line,
    };
    if hangs {
        nt_hanging(&rt, g.w, g.h, hang_rad, ear, g.loose, bg_col, border_col);
    } else if style == 1 || style == 2 || style == 4 || crate::hooks::wallapps_live_here() {
        // Skip static wallpaper Mica so transparent/solid/custom/live-wallpaper notch looks crisp and true.
        fill_rr(0.0, 0.0, g.w, g.h, g.rad, bg_col, 1.0);
        let rr = if g.rad > 0.5 { g.rad - 0.5 } else { 0.0 };
        bt_card(0.0, 0.0, g.w, g.h, rr, &rgba(0, 0, 0, 0.0), &border_col, 1.0);
    } else {
        bg_col.a = bg_col.a.clamp(0.25, 1.0);
        surface(0.0, 0.0, g.w, g.h, g.rad, bg_col);
        if crate::prefs::NOTCH_BORDER.get() == 2 {
            let rr = if g.rad > 0.5 { g.rad - 0.5 } else { 0.0 };
            bt_card(0.0, 0.0, g.w, g.h, rr, &rgba(0, 0, 0, 0.0), &border_col, 1.0);
        }
    }
    nt_hit(0.0, 0.0, g.w / k, g.h / k, NI_BODY);
    if NOTCH.progress.get() >= 1.0 {
        // SAFETY: the same target; set back right after.
        unsafe { rt.SetTransform(&Matrix3x2 { M11: k, M22: k, ..o }) };
        nt_content(NT_STATE.get(), g.w / k, g.h / k);
        unsafe { rt.SetTransform(&o) };
    } else {
        // Animation: old content fades out in the first 35%, new content appears after; both are clipped to the island shape.
        NOTCH.no_hit.set(true);
        // Since Windows 8 PushLayer may be called without a layer object: D2D reuses its memory between frames. If rejected
        // (EndDraw fails), NT_LAYER_AUTO is turned off and a layer is created per frame as before.
        let ly: Option<ID2D1Layer> = if NT_LAYER_AUTO.get() {
            None
        } else {
            let made = unsafe { rt.CreateLayer(None) };
            made.ok()
        };
        let use_layer = NT_LAYER_AUTO.get() || ly.is_some();
        let t = NOTCH.progress.get();
        for pass in 0..2 {
            let old = pass == 0;
            if old && NOTCH.prev.get() == NT_STATE.get() {
                continue;
            }
            let st = if old { NOTCH.prev.get() } else { NT_STATE.get() };
            let mut op = if old {
                1.0 - t / 0.35
            } else if NOTCH.prev.get() == NT_STATE.get() {
                1.0
            } else {
                (t - 0.35) / 0.65
            };
            if op <= 0.01 {
                continue;
            }
            if op > 1.0 {
                op = 1.0;
            }
            let sz = if old { nt_target(st) } else { NOTCH.target.get() };
            if use_layer {
                let lp = D2D1_LAYER_PARAMETERS {
                    contentBounds: rf(0.0, 0.0, g.w, g.h),
                    geometricMask: std::mem::ManuallyDrop::new(None),
                    maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                    maskTransform: ident,
                    opacity: op,
                    opacityBrush: std::mem::ManuallyDrop::new(None),
                    layerOptions: D2D1_LAYER_OPTIONS_NONE,
                };
                // SAFETY: lp lives for the call; ly None means D2D uses an internal layer.
                unsafe { rt.PushLayer(&lp, ly.as_ref()) };
            }
            let rise = if old { 0.0 } else { -sf(8.0) * (1.0 - op) * (1.0 - op) };
            let oc = Matrix3x2 { M11: k, M12: 0.0, M21: 0.0, M22: k, M31: sx + (g.w - sz.w) * 0.5, M32: sy + rise };
            unsafe { rt.SetTransform(&oc) };
            nt_content(st, sz.w / k, sz.h / k);
            unsafe { rt.SetTransform(&o) };
            if use_layer {
                unsafe { rt.PopLayer() };
            }
        }
        NOTCH.no_hit.set(false);
    }
    if let Some(r) = panel {
        let (px, py) = (r.left - x0 as f32, r.top - y0 as f32);
        // SAFETY: the same target; set back right after.
        unsafe { rt.SetTransform(&Matrix3x2 { M31: px, M32: py, ..ident }) };
        NOTCH.hit_space.set(((px - sx) / k, (py - sy) / k, 1.0 / k));
        studio::draw(r.right - r.left, r.bottom - r.top);
        NOTCH.hit_space.set((0.0, 0.0, 1.0));
    }
    unsafe { rt.SetTransform(&ident) };
    let hr = unsafe { rt.EndDraw(None, None) };
    if let Err(e) = &hr {
        if e.code() == D2DERR_RECREATE_TARGET {
            create_target();
            let _ = w12_invalidate(h, None, false);
            return;
        }
        if NOTCH.progress.get() < 1.0 && NT_LAYER_AUTO.get() {
            NT_LAYER_AUTO.set(false);
            let _ = w12_invalidate(h, None, false);
            return;
        }
    }
    let a = g.a.clamp(0.0, 1.0);
    layer_present(h, &wr, (255.0 * a + 0.5) as u8);
    super::spoken::tell(h);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_glass_gets_stronger_only_where_the_text_needs_it() {
        let night = (rgba(21, 26, 58, 0.4), rgba(242, 243, 250, 1.0), rgba(232, 235, 250, 0.72));
        let day = (rgba(252, 251, 255, 0.4), rgba(23, 24, 42, 1.0), rgba(23, 24, 42, 0.70));
        let of = |t: (D2D1_COLOR_F, D2D1_COLOR_F, D2D1_COLOR_F), seen| readable(t.0, t.1, t.2, seen);
        assert_eq!(of(night, Some((0.1, 0.1))), 0.4);
        assert_eq!(of(day, Some((0.9, 0.1))), 0.4);
        for a in [of(night, Some((0.95, 0.1))), of(night, None), of(day, Some((0.05, 0.1))), of(day, None)] {
            assert!((0.5..0.8).contains(&a), "{a}");
        }
        // Dark glass under dark text: no strength helps, so the choice stays.
        assert_eq!(readable(night.0, day.1, day.2, Some((0.1, 0.0))), 0.4);
    }
}

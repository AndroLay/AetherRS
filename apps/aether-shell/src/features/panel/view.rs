//! Where the panel stands and how it is drawn: glass, shadow, content, and its rise into place.

use std::time::Instant;
use aether_shell_rt::bar::{PAN, PANEL_OPEN, PN_START, layer_present};
use aether_shell_rt::drawing::{MEMDC, RT, create_target, ensure_mem, fill_rr, offer};
use aether_shell_rt::mica::mica_begin;
use aether_shell_rt::prelude::*;
use aether_shell_rt::theme::PALETTE;
use aether_shell_rt::win::{s, sf, w12_invalidate};
use crate::features::panel_area;
use crate::features::panel_area::ids::{PAN_EDGE, PAN_GAP, PAN_MARGIN, PAN_RADIUS, PAN_RISE};
use super::{boost_set, contents, state, uia, with};

/// Room around the content for its shadow.
pub(super) fn margin() -> i32 {
    s(PAN_MARGIN as f32)
}

// quartic ease-out
fn ease() -> f32 {
    aether_core::anim::ease_panel(with(|s| s.t))
}

/// Start is centered in the work area; other panels are above the icon that opened them. The content's bottom = the
/// dock's top - PAN_GAP. Gives the window's (x, y, width, height).
pub(super) fn place(cw: i32, ch: i32) -> (i32, i32, i32, i32) {
    let (anchor, bar, from, off) = with(|s| (s.anchor, s.bar, s.from, s.off));
    let down = from == 1;
    let pt = POINT { x: anchor, y: if down { bar + 1 } else { bar - 1 } };
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        let mon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        let _ = GetMonitorInfoW(mon, &mut mi);
    }
    let wa = mi.rcWork;
    let m = margin();
    let edge = s(PAN_EDGE as f32);
    let gap = s(PAN_GAP as f32);
    let centered = PANEL_OPEN.get() == PN_START;
    let side = (from - 1).max(0);
    // Start where the user put it, as a whole on the screen.
    let moved = |r: (i32, i32, i32, i32)| {
        let y = if centered && off != 0 { (r.1 + m + off).min(wa.bottom - gap - ch).max(wa.top + gap) - m } else { r.1 };
        (r.0, y, r.2, r.3)
    };
    if side != 0 {
        // Next to a taskbar that stands: level with what was clicked, and always as a whole on the screen.
        let x = if side == 1 { wa.left + gap.min(edge) } else { wa.right - gap.min(edge) - cw };
        let y = (bar - ch / 2).min(wa.bottom - edge - ch).max(wa.top + edge);
        return moved((x - m, y - m, cw + 2 * m, ch + 2 * m));
    }
    if down {
        // The bar is at the top: the panel hangs below it. The work area begins where the bar ends.
        let r = state::place_panel_rect((wa.left, wa.top, wa.right, wa.bottom), anchor, wa.bottom, (cw, ch), centered, edge, gap, m);
        return moved((r.0, wa.top + gap.min(edge) - m, r.2, r.3));
    }
    moved(state::place_panel_rect((wa.left, wa.top, wa.right, wa.bottom), anchor, bar, (cw, ch), centered, edge, gap, m))
}

/// A soft shadow without a GPU blur: 4 calibrated layers (2x faster in Software D2D with identical falloff).
fn shadow(w: f32, h: f32, rad: f32) {
    let pal = *PALETTE.borrow();
    for (i, a) in [(1, 0.14f32), (3, 0.11), (5, 0.08), (7, 0.05)] {
        let e = sf((i * 2) as f32);
        fill_rr(-e, -e + sf(5.0), w + e, h + e + sf(5.0), rad + e, pal.shadow, a);
    }
}

fn rise() -> i32 {
    ((1.0 - ease()) * sf(PAN_RISE as f32)).round() as i32
}

/// One step of the opening: the finished picture is moved and faded by Windows. Drawing everything again for each step
/// took longer than a step lasts.
fn slide(h: HWND) {
    let mut wr = RECT::default();
    let up = rise();
    let bf = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: (255.0 * ease()) as u8, AlphaFormat: AC_SRC_ALPHA as u8 };
    // SAFETY: our own layered window, which has its picture already.
    unsafe {
        if GetWindowRect(h, &mut wr).is_err() {
            return;
        }
        let to = POINT { x: wr.left, y: wr.top - with(|s| s.up) + up };
        if UpdateLayeredWindow(h, None, Some(&to), None, None, None, COLORREF(0), Some(&bf), ULW_ALPHA).is_ok() {
            with(|s| s.up = up);
            return;
        }
    }
    render(h);
}

pub(super) fn render(h: HWND) {
    let begun = Instant::now();
    unsafe {
        let _ = RemovePropW(h, w!("w12p"));
    }
    if h.0.is_null() || PANEL_OPEN.get() < 0 {
        return;
    }
    let Some(rt) = RT.borrow().as_ref().cloned() else { return };
    let mut wr = RECT::default();
    unsafe {
        let _ = GetWindowRect(h, &mut wr);
    }
    let up = with(|s| s.up);
    wr.top -= up;
    wr.bottom -= up;
    let ww = wr.right - wr.left;
    let wh = wr.bottom - wr.top;
    let m = margin();
    if ww <= 0 || wh <= 0 {
        return;
    }
    let cw = (ww - 2 * m) as f32;
    let ch = (wh - 2 * m) as f32;
    ensure_mem(ww, wh);
    let br = RECT { left: 0, top: 0, right: ww, bottom: wh };
    if unsafe { rt.BindDC(MEMDC.get(), &br) }.is_err() {
        return;
    }
    let fm = m as f32;
    let origin = Matrix3x2 { M11: 1.0, M12: 0.0, M21: 0.0, M22: 1.0, M31: fm, M32: fm };
    let ident = Matrix3x2 { M11: 1.0, M12: 0.0, M21: 0.0, M22: 1.0, M31: 0.0, M32: 0.0 };
    panel_area::clear();
    let rad = sf(PAN_RADIUS as f32);
    unsafe {
        rt.BeginDraw();
        rt.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
        rt.SetTransform(&origin);
    }
    // Live behind-window Acrylic glass: blurs the actual windows behind Start Menu / Quick Settings!
    crate::log::timed("glass", || mica_begin(h, &wr));
    shadow(cw, ch, rad);
    let pal = *PALETTE.borrow();
    crate::features::glass::surface_live(0.0, 0.0, cw, ch, rad, pal.panel);
    contents::draw(cw, ch);
    unsafe {
        rt.SetTransform(&ident);
    }
    offer(h, || uia::items(fm));
    let hr = crate::log::timed("EndDraw", || unsafe { rt.EndDraw(None, None) });
    if let Err(e) = hr {
        if e.code() == D2DERR_RECREATE_TARGET {
            create_target();
            let _ = w12_invalidate(h, None, false);
            return;
        }
    }
    let up = rise();
    let at = RECT { top: wr.top + up, bottom: wr.bottom + up, ..wr };
    with(|s| s.up = up);
    crate::log::timed("show", || layer_present(h, &at, (255.0 * ease()) as u8));
    let ms = begun.elapsed().as_millis();
    if ms > 40 {
        log(&format!("panel {}: one picture took {ms} ms ({ww} x {wh}){}", PANEL_OPEN.get(), crate::log::slow_steps()));
    }
}

/// One beat of the opening (timer 1).
pub(super) fn tick() {
    let ms = aether_core::anim::scale_ms(state::OPEN_MS);
    if with(|s| s.tick(Instant::now(), ms)) {
        aether_core::anim::beat_end(PAN.get(), 1);
        boost_set(false);
    }
    slide(PAN.get());
}

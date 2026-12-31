//! The signs AetherRS draws itself: Start, Task View, the network and the battery.

use aether_shell_rt::drawing::{TF_XSC, stroke_rr, text};
use aether_shell_rt::prelude::*;

/// The widget being pressed or dragged; -1 = none.
use std::cell::RefCell;
use crate::sync::SyncCell;
use aether_shell_rt::icons::icon_free;
use aether_shell_rt::win::sf;
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;
use aether_shell_rt::drawing::{fill_rr, glyph, rgba, set_color};
use aether_shell_rt::icons::Icon;
use aether_shell_rt::theme::PALETTE;
use aether_shell_rt::network::WIFI_Q;
use aether_shell_rt::drawing::{BR, D2D, RT, TF_GLYPH};
use aether_shell_rt::battery::CHARGING;
use aether_shell_rt::theme::LIGHT;
use aether_shell_rt::network::{NET, NET_BOTH, NET_ETH, NET_WIFI};

/// The sign of Start: four panes, as people look for it, the logo of AetherRS, or a picture of the user
/// (`[shell] barstart`). The panes are a decision of the owner of the project: don't replace them.
pub fn draw_start_logo(cx: f32, cy: f32, s: f32) {
    match aether_shell_rt::prefs::BAR_START.get() {
        1 => draw_kite(cx, cy, s),
        2 if draw_own_start(cx, cy, s) => {}
        _ => draw_panes(cx, cy, s),
    }
}

/// The picture Settings made ready (`start_pic.rs`). It is read once, and again after another one was chosen.
/// False without a usable picture.
fn draw_own_start(cx: f32, cy: f32, s: f32) -> bool {
    static OWN: SyncCell<RefCell<(i32, Icon)>> = SyncCell::new(RefCell::new((-1, Icon::new())));
    let mut own = OWN.borrow_mut();
    let which = aether_shell_rt::prefs::BAR_START_PIC.get();
    if own.0 != which {
        icon_free(&mut own.1);
        own.0 = which;
        let file = crate::log::exe_dir().join("start-button.png");
        own.1.src = std::fs::read(file).ok().and_then(|b| aether_shell_rt::media::decode_art_bytes(&b, 128));
    }
    if own.1.src.is_none() {
        return false;
    }
    crate::features::look::icon_tile::draw_icon_tile(&mut own.1, cx, cy, s.round() as i32);
    true
}

/// Four panes on whole pixels, from light to deep blue.
fn draw_panes(cx: f32, cy: f32, s: f32) {
    let sz = (s * 0.88).round().max(12.0);
    let gap = (sz * 0.095).round().max(1.5);
    let pane = ((sz - gap) * 0.5).floor().max(4.0);
    let total = pane * 2.0 + gap;
    let (x0, y0) = ((cx - total * 0.5).round(), (cy - total * 0.5).round());
    let rad = (pane * 0.14).clamp(0.8, 2.0);
    for (i, c) in [rgba(76, 206, 255, 1.0), rgba(36, 178, 255, 1.0), rgba(18, 150, 245, 1.0), rgba(0, 120, 212, 1.0)].into_iter().enumerate() {
        let (x, y) = (x0 + (i % 2) as f32 * (pane + gap), y0 + (i / 2) as f32 * (pane + gap));
        fill_rr(x, y, x + pane, y + pane, rad, c, 1.0);
    }
}

/// The same four panes as the kite in the sky, each in one color, so that they stay clear at the size of a button.
fn draw_kite(cx: f32, cy: f32, s: f32) {
    use windows::Win32::Graphics::Direct2D::Common::{D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED};
    use windows::Win32::Graphics::Direct2D::{ID2D1Brush, ID2D1PathGeometry};
    /// Height of the panes in their own units, and the middle of them.
    const TALL: f32 = 186.3;
    const MIDDLE: f32 = -5.15;
    static SHAPES: SyncCell<RefCell<Vec<ID2D1PathGeometry>>> = SyncCell::new(RefCell::new(Vec::new()));
    let (Some(f), Some(rt), Some(br)) = (D2D.borrow().clone(), RT.borrow().clone(), BR.borrow().clone()) else { return };
    let mut shapes = SHAPES.borrow_mut();
    if shapes.is_empty() {
        for p in &crate::sky::PANES {
            // SAFETY: COM objects of this thread; the sink is closed before the shape is used.
            let g = unsafe {
                f.CreatePathGeometry().and_then(|g| {
                    let k = g.Open()?;
                    let at = |i: usize| windows_numerics::Vector2 { X: p.outline[i].0, Y: p.outline[i].1 };
                    k.BeginFigure(at(0), D2D1_FIGURE_BEGIN_FILLED);
                    for i in 1..p.outline.len() {
                        k.AddLine(at(i));
                    }
                    k.EndFigure(D2D1_FIGURE_END_CLOSED);
                    k.Close()?;
                    Ok(g)
                })
            };
            shapes.extend(g);
        }
    }
    let z = s.round() / TALL;
    // SAFETY: the target is drawing; the place it had comes back afterwards.
    unsafe {
        let mut old = Matrix3x2::default();
        rt.GetTransform(&mut old);
        let own = Matrix3x2 { M11: z, M12: 0.0, M21: 0.0, M22: z, M31: cx, M32: cy - MIDDLE * z };
        rt.SetTransform(&(own * old));
        for (g, p) in shapes.iter().zip(&crate::sky::PANES) {
            // The middle between the two ends of its gradient.
            let half = |shift: u32| (((p.colors.0 >> shift & 255) + (p.colors.1 >> shift & 255)) / 2) as i32;
            set_color(rgba(half(16), half(8), half(0), 1.0), 1.0);
            rt.FillGeometry(g, &br, None::<&ID2D1Brush>);
        }
        rt.SetTransform(&old);
    }
}

/// three windows side by side, in the color `PALETTE.glyph`.
pub fn draw_task_view(cx: f32, cy: f32, s: f32) {
    let sz = s.round();
    let x0 = (cx - s / 2.0).round();
    let y0 = (cy - s / 2.0).round();
    let rad = sz * 0.13;
    let sw = (sz * 0.16).round();
    let sr = rad.min(sw * 0.4);
    let mx = (sz * 0.24).round();
    let my = (sz * 0.20).round();
    let sy = (sz * 0.30).round();
    let c = PALETTE.borrow().glyph;
    fill_rr(x0, y0 + sy, x0 + sw, y0 + sz - sy, sr, c, 0.45);
    fill_rr(x0 + sz - sw, y0 + sy, x0 + sz, y0 + sz - sy, sr, c, 0.45);
    fill_rr(x0 + mx, y0 + my, x0 + sz - mx, y0 + sz - my, rad, c, 1.0);
}

/// network icon. LAN or both = the cable glyph; Wi-Fi = bars for `WIFI_Q`.
pub fn draw_net(cx: f32, cy: f32) {
    let net = NET.get();
    let tf = TF_GLYPH.borrow();
    let c = PALETTE.borrow().glyph;
    if net == NET_ETH || net == NET_BOTH {
        glyph(0xE839, tf.as_ref(), cx, cy, sf(16.0), c, 1.0);
    } else if net == NET_WIFI {
        let q = WIFI_Q.get();
        let bars: usize = if q >= 75 {
            4
        } else if q >= 50 {
            3
        } else if q >= 25 {
            2
        } else {
            1
        };
        const LV: [u16; 5] = [0, 0xE872, 0xE873, 0xE874, 0xE701];
        if bars < 4 {
            glyph(0xE701, tf.as_ref(), cx, cy, sf(16.0), c, 0.3);
        }
        glyph(LV[bars], tf.as_ref(), cx, cy, sf(16.0), c, 1.0);
    } else {
        glyph(0xF384, tf.as_ref(), cx, cy, sf(16.0), c, 1.0);
    }
}

/// Modern capsule battery style with bold percentage number directly inside the body (`BAT_STYLE = 1`).
pub fn draw_battery_number_inside(cx: f32, cy: f32, bw: f32, ink: D2D1_COLOR_F, pct_v: i32) {
    let bw = bw.round();
    let bh = sf(15.0).round();
    let nub = sf(2.0).max(2.0).round();
    let sw = sf(1.2).max(1.0);
    let l = (cx - (bw + nub + 1.0) * 0.5).round();
    let t = (cy - bh * 0.5).round();
    let r = l + bw;
    let b = t + bh;
    let rad = sf(4.0);
    let lv = pct_v.clamp(0, 100);
    let charging = CHARGING.get();
    let fill = if charging || lv >= 60 {
        rgba(34, 197, 94, 0.92)
    } else if lv <= 20 {
        rgba(239, 68, 68, 0.92)
    } else {
        rgba(245, 158, 11, 0.92)
    };
    // Subtle translucent base + semantic progress fill
    fill_rr(l, t, r, b, rad, ink, 0.16);
    let fw = ((r - l) * lv as f32 / 100.0).clamp(0.0, r - l);
    if fw > 1.5 {
        fill_rr(l, t, l + fw, b, rad, fill, 1.0);
    }
    stroke_rr(l + 0.5, t + 0.5, r - 0.5, b - 0.5, rad, ink, 0.72, sw);
    fill_rr(r + 1.0, cy - bh * 0.22, r + 1.0 + nub, cy + bh * 0.22, nub * 0.5, ink, 0.8);
    // Bold high-contrast number centered inside capsule
    let txt = if charging { format!("{lv}") } else { format!("{lv}") };
    let num_col = if lv >= 55 || charging {
        rgba(12, 16, 26, 0.96)
    } else if LIGHT.get() {
        rgba(22, 24, 34, 0.95)
    } else {
        rgba(250, 252, 255, 0.98)
    };
    text(&txt, TF_XSC.borrow().as_ref(), l, t - sf(0.5), r, b + sf(0.5), num_col, 1.0);
}

//! The Night Light page: how warm the screen is, and the hours. The light itself is in the runtime crate (`nightlight`).

use aether_shell_rt::drawing::{TF_BS, TF_GLYPH_SM, TF_SSC, TF_SUB, fill_rr, glyph, text};
use aether_shell_rt::theme::PALETTE;
use aether_shell_rt::win::sf;
use crate::features::panel_area::pan_hit;
use crate::features::panel_area::ids::PAN_HOV;
use crate::shell::nightlight;
use super::{repaint, with};
use super::pages::*;
use super::parts::*;

const STEP: i32 = 876; // minus and plus of the hours, 876..=879

/// The line below the title, and whether the light is on.
pub fn header() -> (String, bool) {
    let on = nightlight::is_on();
    let sub_s = if on {
        format!("On · {}K warm tint", nightlight::current_kelvin())
    } else {
        "Off".into()
    };
    (sub_s, on)
}

pub fn draw(l: f32, r: f32, y: &mut f32, t: f32, b: f32) {
    draw_warmth(l, r, y);
    draw_schedule(l, r, y, t, b);
}

fn draw_warmth(lx: f32, rx: f32, y: &mut f32) {
    let pal = *PALETTE.borrow();
    let on = nightlight::is_on();
    let kelvin = nightlight::chosen_kelvin().clamp(1500, 6500);
    // Warmth fraction: 0.0 = 6500K (cool), 1.0 = 1500K (warmest)
    let warmth = (6500.0 - kelvin as f32) / (6500.0 - 1500.0);

    let c1 = *y + sf(86.0);
    draw_card(lx, *y, rx, c1, sf(12.0), pal.chip, pal.line);
    text("Color temperature", TF_BS.borrow().as_ref(), lx + sf(14.0), *y + sf(12.0), rx - sf(70.0), *y + sf(32.0), pal.text, 1.0);
    text(&format!("{kelvin}K"), TF_BS.borrow().as_ref(), rx - sf(70.0), *y + sf(12.0), rx - sf(14.0), *y + sf(32.0), pal.accent_ink, 1.0);

    let bl = lx + sf(16.0);
    let br = rx - sf(16.0);
    with(|s| s.warmth_bar = (bl, br));
    let scy = *y + sf(52.0);
    pan_hit(bl - sf(8.0), scy - sf(14.0), br + sf(8.0), scy + sf(14.0), SUB_ID_NIGHT_SLIDER);
    draw_slider_track(bl, br, scy, warmth, !on, SUB_ID_NIGHT_SLIDER);

    text("Cool (6500K)", TF_SUB.borrow().as_ref(), bl, *y + sf(64.0), (bl + br) * 0.5, c1 - sf(4.0), pal.sub, 1.0);
    text("Warm (1500K)", TF_SUB.borrow().as_ref(), (bl + br) * 0.5, *y + sf(64.0), br, c1 - sf(4.0), pal.sub, 1.0);
    *y = c1 + sf(12.0);

}

/// Below the slider of the night light page.
fn draw_schedule(l: f32, r: f32, y: &mut f32, t: f32, b: f32) {
    let a = At { l, r, t, b };
    let pal = *PALETTE.borrow();
    let (on, from, to) = nightlight::schedule();
    row(&a, y, 0xE823, "On a schedule", "Switches on and off by itself", on, ROW);
    if !on {
        return;
    }
    let mid = (l + r) * 0.5;
    for (i, (what, h)) in [("From", from), ("To", to)].into_iter().enumerate() {
        let (x0, x1) = if i == 0 { (l, mid - sf(4.0)) } else { (mid + sf(4.0), r) };
        let e = *y + sf(38.0);
        draw_card(x0, *y, x1, e, sf(10.0), pal.chip, pal.line);
        text(what, TF_SUB.borrow().as_ref(), x0 + sf(12.0), *y, x0 + sf(56.0), e, pal.sub, 1.0);
        let id = STEP + i as i32 * 2;
        for (k, (g, x)) in [(0xE738u16, x1 - sf(106.0)), (0xE710, x1 - sf(20.0))].into_iter().enumerate() {
            let me = id + k as i32;
            if PAN_HOV.get() == me {
                fill_rr(x - sf(14.0), *y + sf(5.0), x + sf(14.0), e - sf(5.0), sf(7.0), pal.hover, 1.0);
            }
            hit(&a, x - sf(16.0), *y, x + sf(16.0), e, me);
            glyph(g, TF_GLYPH_SM.borrow().as_ref(), x, (*y + e) * 0.5, sf(8.0), pal.glyph, 1.0);
        }
        text(&format!("{h:02}:00"), TF_SSC.borrow().as_ref(), x1 - sf(90.0), *y, x1 - sf(36.0), e, pal.text, 1.0);
    }
    *y += sf(48.0);
}

/// The slider is dragged to `lx`.
pub fn drag(lx: f32) {
    let (l, r) = with(|s| s.warmth_bar);
    if r > l {
        let warmth = ((lx - l) / (r - l)).clamp(0.0, 1.0);
        let k = (6500.0 - warmth * (6500.0 - 1500.0)).round() as u32;
        nightlight::set_kelvin(k);
        with(|s| s.warmth_moved = true);
        repaint();
    }
}

/// A click on the switch or on the hours of the schedule.
pub fn activate(id: i32) {
    let (on, mut from, mut to) = nightlight::schedule();
    match id {
        ROW => nightlight::set_schedule(!on, from, to),
        STEP..=879 => {
            let n = id - STEP;
            let by = if n % 2 == 0 { -1 } else { 1 };
            if n < 2 { from += by } else { to += by }
            nightlight::set_schedule(on, from, to);
        }
        _ => {}
    }
}

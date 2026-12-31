//! The pages for the screens: refresh rate and orientation, which screens are used, and wireless ones.

use aether_shell_rt::drawing::{TF_BS, TF_GLYPH, TF_GLYPH_SM, TF_S, TF_SC, TF_SUB, fill_rr, glyph, text};
use aether_shell_rt::theme::PALETTE;
use aether_shell_rt::win::sf;
use crate::features::panel_area::pan_hover;
use crate::features::panel_area::ids::QS_ON_INK;
use aether_shell_core::quick::display::{DisplaySummary, ProjectMode};
use super::with;
use super::pages::*;
use super::parts::*;
use aether_shell_core::quick::display::{
    display_query, display_set_hz, display_set_orientation, project_apply, project_current_mode,
};

/// Asks Windows for the screen; not while the state is borrowed.
pub fn read() {
    let now = display_query();
    with(|s| s.screen = Some(now));
}

pub fn read_projecting() {
    let now = project_current_mode() as i32;
    with(|s| s.projecting = now);
}

/// The line below the title of the display page.
pub fn header() -> String {
    with(|s| s.screen.as_ref().map(|d| format!("{} × {} · {} Hz", d.width, d.height, d.hz))).unwrap_or_else(|| "Primary display".into())
}

pub fn draw_project(lx: f32, rx: f32, y: &mut f32) {
    let pal = *PALETTE.borrow();
    let cur = with(|s| s.projecting);
    let items: [(i32, u16, &str, &str); 4] = [
        (0, 0xE7F4, "PC screen only", "Show display on primary screen only"),
        (1, 0xE7F8, "Duplicate", "Mirror the same screen on both displays"),
        (2, 0xE7F7, "Extend", "Span your desktop across displays"),
        (3, 0xE7F3, "Second screen only", "Show display on external monitor only"),
    ];
    for (idx, ic, title, sub) in items {
        let id = SUB_ID_PROJ_BASE + idx;
        let r1 = *y + sf(58.0);
        let cy = (*y + r1) * 0.5;
        let active = cur == idx;
        draw_card(lx, *y, rx, r1, sf(12.0), pal.chip, if active { pal.accent } else { pal.line });
        if active {
            fill_rr(lx + sf(3.0), *y + sf(10.0), lx + sf(6.0), r1 - sf(10.0), sf(2.0), pal.accent, 1.0);
        }
        pan_hover(lx, *y, rx, r1, sf(12.0), id);
        glyph(ic, TF_GLYPH.borrow().as_ref(), lx + sf(26.0), cy, sf(12.0), if active { pal.accent_ink } else { pal.glyph }, 1.0);
        let fmt = if active { TF_BS.borrow() } else { TF_S.borrow() };
        text(title, fmt.as_ref(), lx + sf(50.0), *y + sf(9.0), rx - sf(28.0), *y + sf(29.0), pal.text, 1.0);
        text(sub, TF_SUB.borrow().as_ref(), lx + sf(50.0), *y + sf(29.0), rx - sf(28.0), r1 - sf(6.0), pal.sub, 1.0);
        if active {
            glyph(0xE73E, TF_GLYPH_SM.borrow().as_ref(), rx - sf(16.0), cy, sf(9.0), pal.accent_ink, 1.0);
        }
        *y = r1 + sf(8.0);
    }
    draw_cast(lx, rx, y);
}

/// Windows lets no other program see or connect wireless displays, so its own window does it.
fn draw_cast(lx: f32, rx: f32, y: &mut f32) {
    let pal = *PALETTE.borrow();
    text("Wireless displays", TF_SUB.borrow().as_ref(), lx + sf(2.0), *y, rx, *y + sf(16.0), pal.sub, 1.0);
    *y += sf(20.0);
    draw_pill_btn(lx, *y, rx, *y + sf(34.0), "Connect to a wireless display (Windows' window)", false, SUB_ID_CAST_CONNECT);
    *y += sf(42.0);
}

pub fn draw_display(lx: f32, rx: f32, y: &mut f32) {
    let pal = *PALETTE.borrow();
    let info = with(|s| s.screen.clone()).unwrap_or(DisplaySummary {
        width: 0,
        height: 0,
        hz: 60,
        orientation: 0,
        avail_hz: vec![60],
    });

    text("Refresh rate", TF_SUB.borrow().as_ref(), lx + sf(2.0), *y, rx, *y + sf(16.0), pal.sub, 1.0);
    *y += sf(20.0);

    let hz_list: Vec<u32> = info.avail_hz.iter().copied().take(8).collect();
    let cols = 3usize;
    let gap = sf(8.0);
    let cw = (rx - lx - gap * (cols as f32 - 1.0)) / cols as f32;
    let ch = sf(38.0);
    for (i, hz) in hz_list.iter().enumerate() {
        let col = i % cols;
        let row = i / cols;
        let x0 = lx + col as f32 * (cw + gap);
        let y0 = *y + row as f32 * (ch + gap);
        let active = *hz == info.hz;
        let id = SUB_ID_DISP_HZ_BASE + i as i32;
        if active {
            fill_rr(x0, y0, x0 + cw, y0 + ch, sf(10.0), pal.accent, 1.0);
            pan_hover(x0, y0, x0 + cw, y0 + ch, sf(10.0), id);
            text(&format!("{hz} Hz"), TF_SC.borrow().as_ref(), x0, y0, x0 + cw, y0 + ch, QS_ON_INK, 1.0);
        } else {
            draw_card(x0, y0, x0 + cw, y0 + ch, sf(10.0), pal.chip, pal.line);
            pan_hover(x0, y0, x0 + cw, y0 + ch, sf(10.0), id);
            text(&format!("{hz} Hz"), TF_SC.borrow().as_ref(), x0, y0, x0 + cw, y0 + ch, pal.text, 1.0);
        }
    }
    let rows = (hz_list.len().max(1) + cols - 1) / cols;
    *y += rows as f32 * (ch + gap) + sf(8.0);

    text("Display orientation", TF_SUB.borrow().as_ref(), lx + sf(2.0), *y, rx, *y + sf(16.0), pal.sub, 1.0);
    *y += sf(20.0);

    let oris = [(0u32, "Landscape"), (1, "Portrait"), (2, "Landscape (flipped)"), (3, "Portrait (flipped)")];
    for (o, label) in oris {
        let id = SUB_ID_DISP_ORI_BASE + o as i32;
        let r1 = *y + sf(40.0);
        let active = info.orientation == o;
        if active {
            draw_card(lx, *y, rx, r1, sf(10.0), pal.chip, pal.accent);
        } else {
            draw_card(lx, *y, rx, r1, sf(10.0), pal.chip, pal.line);
        }
        pan_hover(lx, *y, rx, r1, sf(10.0), id);
        let fmt = if active { TF_BS.borrow() } else { TF_S.borrow() };
        text(label, fmt.as_ref(), lx + sf(14.0), *y, rx - sf(28.0), r1, pal.text, 1.0);
        if active {
            glyph(0xE73E, TF_GLYPH_SM.borrow().as_ref(), rx - sf(16.0), (*y + r1) * 0.5, sf(9.0), pal.accent_ink, 1.0);
        }
        *y = r1 + sf(6.0);
    }
}

/// A click on something of these pages.
pub fn activate(id: i32) -> bool {
    match id {
        _ if (SUB_ID_PROJ_BASE..SUB_ID_PROJ_BASE + 4).contains(&id) => {
            let mode = match id - SUB_ID_PROJ_BASE {
                0 => ProjectMode::Internal,
                1 => ProjectMode::Clone,
                2 => ProjectMode::Extend,
                _ => ProjectMode::External,
            };
            if project_apply(mode) {
                with(|s| s.projecting = mode as i32);
            }
        }
        _ if (SUB_ID_DISP_HZ_BASE..SUB_ID_DISP_HZ_BASE + 8).contains(&id) => {
            let idx = (id - SUB_ID_DISP_HZ_BASE) as usize;
            if with(|s| s.screen.as_ref()?.avail_hz.get(idx).copied()).is_some_and(display_set_hz) {
                read();
            }
        }
        _ if (SUB_ID_DISP_ORI_BASE..SUB_ID_DISP_ORI_BASE + 4).contains(&id) => {
            if display_set_orientation((id - SUB_ID_DISP_ORI_BASE) as u32) {
                read();
            }
        }
        _ => return false,
    }
    true
}

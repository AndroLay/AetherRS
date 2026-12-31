//! One picture of Start: header, left column, footer.

use aether_shell_rt::drawing::{
    BR, DW, RT, TF_B, TF_GLYPH, TF_GLYPH_MD, TF_GLYPH_SM, TF_S, TF_SS, TF_SSC, TF_SUB, TF_XS, TF_XSC, fill_rr, glyph,
    rf, set_color, stroke_rr, text,
};
use aether_shell_rt::icons::draw_icon_at;
use aether_shell_rt::prelude::*;
use aether_shell_rt::programs::APPS;
use aether_shell_rt::theme::PALETTE;
use aether_shell_rt::win::{s, sf};
use crate::features::panel_area::{pan_hit, pan_hover};
use crate::features::panel_area::ids::{
    PAN_HOV, PAN_ID_START_ALL_APP, PAN_ID_START_ALL_MENU, PAN_ID_START_ALL_PIN, PAN_ID_START_ALPHA, PAN_ID_START_FILTER,
    PAN_ID_START_FOOT_DL, PAN_ID_START_FOOT_DOCS, PAN_ID_START_FOOT_EXP, PAN_ID_START_FOOT_PIC, PAN_ID_START_GEAR,
    PAN_ID_START_LOCK, PAN_ID_START_PIN, PAN_ID_START_PIN_ADD, PAN_ID_START_PIN_EXPAND, PAN_ID_START_POWER,
    PAN_ID_START_Q, PAN_ID_START_REC, PAN_ID_START_SIDE_COLLAPSE, PAN_ID_START_USER, PAN_ID_START_VIEW_MODE, PAN_MARGIN,
};
use super::all_apps::{
    ALPHA_LABELS, StAllAppRef, app_category_name, filtered_all_indices, is_all_row_pinned, st_all_app_with_name,
    st_all_apps_ensure,
};
use super::draw_results::{st_preview, st_res_row, start_query_draw};
use super::folders::{PinFolder, start_folder_cell, start_folder_popup_draw};
use super::home::start_build_lists;
use super::home_keys::{HOME_REC_MAX, home_focus_ring};
use super::hub::{side_hub_hidden_by_ini, start_right_hub};
use super::icons::{draw_all_app_icon, start_icon_want};
use super::index::ST_IDX_BUSY;
use super::power::start_power_menu;
use super::scroll::unified_max_scroll;
use super::state::{START, ST_Q_LEN};

pub(super) fn pt2(x: f32, y: f32) -> Vector2 {
    Vector2 { X: x, Y: y }
}

fn st_layout(text_s: &str, f: Option<&IDWriteTextFormat>, l: f32, t: f32, r: f32, b: f32, c: D2D1_COLOR_F, center: bool, clip: bool) {
    let Some(f) = f else { return };
    let Some(dw) = DW.borrow().as_ref().cloned() else { return };
    let Some(rt) = RT.borrow().as_ref().cloned() else { return };
    let said = crate::lang::tr(text_s);
    aether_shell_rt::drawing::note_text(&said, l, t, r, b);
    let wide = to_wide(&said);
    let Ok(lay) = (unsafe { dw.CreateTextLayout(&wide, f, (r - l).max(1.0), (b - t).max(1.0)) }) else { return };
    unsafe {
        let _ = lay.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP);
        let _ = lay.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR);
        let align = if center { DWRITE_TEXT_ALIGNMENT_CENTER } else { DWRITE_TEXT_ALIGNMENT_LEADING };
        let _ = lay.SetTextAlignment(align);
    }
    set_color(aether_shell_rt::drawing::ink(c, [l, t, r, b]), 1.0);
    let opts = if clip { D2D1_DRAW_TEXT_OPTIONS_CLIP } else { D2D1_DRAW_TEXT_OPTIONS_NONE };
    if let Some(br) = BR.borrow().as_ref() {
        unsafe { rt.DrawTextLayout(pt2(l, t), &lay, br, opts) };
    }
}

pub(super) fn st_text_wrap(text_s: &str, f: &RefCell<Option<IDWriteTextFormat>>, l: f32, t: f32, r: f32, b: f32, c: D2D1_COLOR_F) {
    st_layout(text_s, f.borrow().as_ref(), l, t, r, b, c, false, true);
}

pub(super) fn st_text_wrap_c(text_s: &str, f: &RefCell<Option<IDWriteTextFormat>>, l: f32, t: f32, r: f32, b: f32, c: D2D1_COLOR_F) {
    st_layout(text_s, f.borrow().as_ref(), l, t, r, b, c, true, true);
}

/// Borderless pinned app tile at rest; subtle frosted hover fill only on pointer hover (Part D).
fn start_pin_cell(ai: i32, x0: f32, y0: f32, x1: f32, y1: f32, clip_t: f32, clip_b: f32) {
    if y1 <= clip_t || y0 >= clip_b {
        return;
    }
    let p = PALETTE.borrow();
    let dragging_this = START.drag.on.get() && START.drag.app.get() == ai;
    let drop_target = START.drag.on.get() && START.drag.over.get() == ai;
    pan_hover(x0, y0.max(clip_t), x1, y1.min(clip_b), sf(12.0), PAN_ID_START_PIN + ai);
    if drop_target {
        fill_rr(x0, y0, x1, y1, sf(12.0), p.accent_soft, 1.0);
        fill_rr(x0 + sf(1.0), y0 + sf(8.0), x0 + sf(4.5), y1 - sf(8.0), sf(2.0), p.accent, 1.0);
    } else if dragging_this {
        stroke_rr(x0 + sf(1.0), y0 + sf(1.0), x1 - sf(1.0), y1 - sf(1.0), sf(12.0), p.accent, 0.45, sf(1.2));
    }
    let icon_sz = sf(34.0);
    let t = y0 + sf(10.0);
    let cx = (x0 + x1) * 0.5;
    let mut apps = APPS.borrow_mut();
    let app = &mut apps[ai as usize];
    draw_icon_at(&mut app.icon, cx - icon_sz * 0.5, t, icon_sz, if dragging_this { 0.35 } else { 1.0 });
    if !app.wins.is_empty() {
        fill_rr(cx - sf(3.0), t + icon_sz + sf(3.0), cx + sf(3.0), t + icon_sz + sf(6.0), sf(1.5), p.accent, 1.0);
    }
    text(
        &app.name,
        TF_XSC.borrow().as_ref(),
        x0 + sf(3.0),
        t + icon_sz + sf(8.0),
        x1 - sf(3.0),
        y1 - sf(4.0),
        p.text,
        if dragging_this { 0.4 } else { 1.0 },
    );
}

/// A recommended program row with icon, name and status.
fn start_row(ai: i32, id: i32, x0: f32, y0: f32, x1: f32, y1: f32, clip_t: f32, clip_b: f32) {
    if y1 <= clip_t || y0 >= clip_b {
        return;
    }
    let p = PALETTE.borrow();
    pan_hover(x0, y0.max(clip_t), x1, y1.min(clip_b), sf(10.0), id);
    let mut apps = APPS.borrow_mut();
    let app = &mut apps[ai as usize];
    draw_icon_at(&mut app.icon, x0 + sf(10.0), y0 + (y1 - y0 - sf(28.0)) * 0.5, sf(28.0), 1.0);
    let nw = app.wins.len() as i32;
    let sub = if nw > 1 {
        format!("{nw} windows")
    } else if nw == 1 {
        "Running".to_string()
    } else if app.pin >= 0 || app.spin != 0 {
        "Pinned".to_string()
    } else {
        "Recently used".to_string()
    };
    text(&app.name, TF_S.borrow().as_ref(), x0 + sf(46.0), y0 + sf(7.0), x1 - sf(8.0), y0 + sf(25.0), p.text, 1.0);
    text(&sub, TF_SUB.borrow().as_ref(), x0 + sf(46.0), y0 + sf(25.0), x1 - sf(8.0), y1 - sf(5.0), p.sub, 1.0);
}

fn start_footer(w: f32, m: f32, foot_t: f32) {
    let p = PALETTE.borrow();
    let fy = foot_t + sf(29.0);
    fill_rr(m, foot_t, w - m, foot_t + sf(1.0), 0.0, p.sep, 1.0);

    // Left: User circular avatar + bold name + subtitle
    let user_w = sf(190.0);
    pan_hover(m - sf(6.0), fy - sf(22.0), m + user_w, fy + sf(22.0), sf(10.0), PAN_ID_START_USER);
    fill_rr(m, fy - sf(17.0), m + sf(34.0), fy + sf(17.0), sf(17.0), p.accent_soft, 1.0);
    stroke_rr(m, fy - sf(17.0), m + sf(34.0), fy + sf(17.0), sf(17.0), p.accent, 0.5, sf(1.0));
    let user_ok = START.user_known.get();
    let user_buf: [u16; 128] = *START.user.borrow();
    let ini: String = if user_ok && user_buf[0] != 0 {
        let mut c0 = user_buf[0];
        if (b'a' as u16..=b'z' as u16).contains(&c0) {
            c0 -= 32;
        }
        String::from_utf16_lossy(&[c0])
    } else {
        "?".to_string()
    };
    text(&ini, TF_SSC.borrow().as_ref(), m, fy - sf(17.0), m + sf(34.0), fy + sf(17.0), p.accent, 1.0);
    let name = if user_ok { from_wide(&user_buf) } else { "Account".to_string() };
    text(&name, TF_B.borrow().as_ref(), m + sf(44.0), fy - sf(17.0), m + user_w, fy + sf(1.0), p.text, 1.0);
    text("Local account", TF_XS.borrow().as_ref(), m + sf(44.0), fy + sf(1.0), m + user_w, fy + sf(17.0), p.sub, 1.0);

    // Right: Settings, Lock, Power icon buttons
    let btn_sz = sf(34.0);
    let btn_gap = sf(4.0);
    let pwr_x1 = w - m;
    let pwr_x0 = pwr_x1 - btn_sz;
    let lock_x1 = pwr_x0 - btn_gap;
    let lock_x0 = lock_x1 - btn_sz;
    let gear_x1 = lock_x0 - btn_gap;
    let gear_x0 = gear_x1 - btn_sz;
    let by0 = fy - btn_sz * 0.5;
    let by1 = fy + btn_sz * 0.5;

    if START.power.menu.get() != 0 {
        fill_rr(pwr_x0, by0, pwr_x1, by1, sf(9.0), p.active, 1.0);
    }
    pan_hover(pwr_x0, by0, pwr_x1, by1, sf(9.0), PAN_ID_START_POWER);
    glyph(0xE7E8, TF_GLYPH_MD.borrow().as_ref(), (pwr_x0 + pwr_x1) * 0.5, fy, sf(9.0), p.glyph, 1.0);

    pan_hover(lock_x0, by0, lock_x1, by1, sf(9.0), PAN_ID_START_LOCK);
    glyph(0xE72E, TF_GLYPH_MD.borrow().as_ref(), (lock_x0 + lock_x1) * 0.5, fy, sf(9.0), p.glyph, 1.0);

    pan_hover(gear_x0, by0, gear_x1, by1, sf(9.0), PAN_ID_START_GEAR);
    glyph(0xE713, TF_GLYPH_MD.borrow().as_ref(), (gear_x0 + gear_x1) * 0.5, fy, sf(9.0), p.glyph, 1.0);

    // Vertical separator before Quick-Folder Pills
    let sep_x = gear_x0 - sf(10.0);
    fill_rr(sep_x, fy - sf(11.0), sep_x + sf(1.0), fy + sf(11.0), 0.0, p.sep, 1.0);

    // 4 Crisp Bordered Quick-Folder Pills (Explorer, Docs, Downloads, Pictures) when width allows
    let pills: [(i32, u16, &str, f32); 4] = [
        (PAN_ID_START_FOOT_PIC, 0xEB9F, "Pictures", 80.0),
        (PAN_ID_START_FOOT_DL, 0xE896, "Downloads", 92.0),
        (PAN_ID_START_FOOT_DOCS, 0xE8B7, "Docs", 66.0),
        (PAN_ID_START_FOOT_EXP, 0xEC50, "Explorer", 82.0),
    ];
    let mut rx = sep_x - sf(10.0);
    let ph = sf(28.0);
    let py0 = fy - ph * 0.5;
    let py1 = fy + ph * 0.5;
    for (pid, gl, lbl, pw_dip) in pills {
        let pw = sf(pw_dip);
        let px0 = rx - pw;
        if px0 < m + user_w + sf(8.0) {
            break;
        }
        fill_rr(px0, py0, rx, py1, sf(9.0), p.chip, 0.9);
        stroke_rr(px0, py0, rx, py1, sf(9.0), p.sep, 0.95, sf(1.0));
        pan_hover(px0, py0, rx, py1, sf(9.0), pid);
        glyph(gl, TF_GLYPH_SM.borrow().as_ref(), px0 + sf(14.0), fy, sf(7.5), p.sub, 1.0);
        text(lbl, TF_XS.borrow().as_ref(), px0 + sf(25.0), py0, rx - sf(6.0), py1, p.text, 1.0);
        rx = px0 - sf(6.0);
    }
}

fn draw_all_list_row(
    orig_i: i32,
    rf: StAllAppRef,
    group_label: Option<&'static str>,
    m: f32,
    list_right: f32,
    y: f32,
    row_h: f32,
    clip_t: f32,
    clip_b: f32,
    decode_px: i32,
) {
    if y + row_h <= clip_t || y >= clip_b {
        return;
    }
    let p = PALETTE.borrow();
    let x0 = if group_label.is_some() || START.view.get() == 2 { m + sf(30.0) } else { m };
    let x1 = list_right;
    if let Some(gl) = group_label {
        fill_rr(m, y + sf(7.0), m + sf(24.0), y + sf(31.0), sf(8.0), p.accent_soft, 1.0);
        text(gl, TF_SSC.borrow().as_ref(), m, y + sf(7.0), m + sf(24.0), y + sf(31.0), p.accent, 1.0);
    }
    let row_id = PAN_ID_START_ALL_APP + orig_i;
    let pin_id = PAN_ID_START_ALL_PIN + orig_i;
    let menu_id = PAN_ID_START_ALL_MENU + orig_i;
    let hov = PAN_HOV.get();
    let row_hovered = hov == row_id || hov == pin_id || hov == menu_id;

    let menu_w = sf(28.0);
    let pin_w = sf(50.0);
    let text_right = if row_hovered { x1 - menu_w - pin_w - sf(10.0) } else { x1 - sf(10.0) };

    if row_hovered {
        fill_rr(x0, y, x1, y + row_h, sf(9.0), p.hover, 1.0);
    }
    pan_hit(x0, y.max(clip_t), if row_hovered { text_right } else { x1 }, (y + row_h).min(clip_b), row_id);

    draw_all_app_icon(rf, x0 + sf(8.0), y + (row_h - sf(22.0)) * 0.5, sf(22.0), decode_px);
    st_all_app_with_name(rf, |name| {
        text(crate::lang::keep(name), TF_S.borrow().as_ref(), x0 + sf(38.0), y, text_right, y + row_h, p.text, 1.0);
    });

    // Inline hover quick actions: Pin star pill + '...' context menu button
    if row_hovered {
        let pinned = is_all_row_pinned(orig_i);
        let px1 = x1 - menu_w - sf(6.0);
        let px0 = px1 - pin_w;
        let py0 = y + sf(6.0);
        let py1 = y + row_h - sf(6.0);
        fill_rr(px0, py0, px1, py1, sf(8.0), if pinned { p.accent_soft } else { p.chip }, 1.0);
        stroke_rr(px0, py0, px1, py1, sf(8.0), if pinned { p.accent } else { p.sep }, 0.85, sf(1.0));
        pan_hover(px0, py0.max(clip_t), px1, py1.min(clip_b), sf(8.0), pin_id);
        text(if pinned { "Pinned" } else { "Pin" }, TF_XSC.borrow().as_ref(), px0, py0, px1, py1, if pinned { p.accent } else { p.text }, 1.0);

        let mx0 = x1 - menu_w - sf(2.0);
        let mx1 = x1 - sf(2.0);
        fill_rr(mx0, py0, mx1, py1, sf(8.0), p.chip, 1.0);
        pan_hover(mx0, py0.max(clip_t), mx1, py1.min(clip_b), sf(8.0), menu_id);
        glyph(0xE712, TF_GLYPH_SM.borrow().as_ref(), (mx0 + mx1) * 0.5, (py0 + py1) * 0.5, sf(7.5), p.sub, 1.0);
    }
}

fn start_unified_left_draw(m: f32, lx1: f32, list_top: f32, list_bottom: f32) {
    st_all_apps_ensure();
    let p = PALETTE.borrow();
    let view_h = (list_bottom - list_top).max(sf(120.0));
    START.view_height.set(view_h);
    let scroll_f = START.scroll.at.get().clamp(0.0, unified_max_scroll());
    let view_mode = START.view.get();
    let filter_mode = START.filter.get();
    let show_az_rail = view_mode == 2;
    let rail_w = if show_az_rail { sf(20.0) } else { sf(8.0) };
    let content_r = lx1 - rail_w - sf(4.0);
    let col_w = content_r - m;

    let clip = windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F {
        left: (m - sf(2.0)).floor(),
        top: list_top.floor(),
        right: (content_r + sf(2.0)).ceil(),
        bottom: list_bottom.ceil(),
    };
    if let Some(rt) = RT.borrow().as_ref() {
        unsafe {
            rt.PushAxisAlignedClip(&clip, windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_ALIASED)
        };
    }

    let mut cy: f32 = 0.0; // content-space cursor

    // ------------------------------------------------------------------ 1. PINNED
    let hdr_h = sf(28.0);
    let py = list_top + cy - scroll_f;
    let pins: Vec<i32> = START.lists.pinned.borrow().clone();
    let folders: Vec<PinFolder> = START.folders.list.borrow().clone();
    let total_pinned_tiles = folders.len() + pins.len();

    if py + hdr_h > list_top && py < list_bottom {
        text("Pinned", TF_B.borrow().as_ref(), m, py, m + sf(80.0), py + hdr_h, p.text, 1.0);
        if total_pinned_tiles > 0 {
            let cx0 = m + sf(64.0);
            fill_rr(cx0, py + sf(5.0), cx0 + sf(28.0), py + sf(23.0), sf(9.0), p.chip, 1.0);
            text(&total_pinned_tiles.to_string(), TF_XSC.borrow().as_ref(), cx0, py + sf(5.0), cx0 + sf(28.0), py + sf(23.0), p.sub, 1.0);
        }
        // Right buttons: "+ Folder" & "Show all >" / "Show less"
        let show_lbl = if START.pinned_open.get() { "Show less" } else { "Show all \u{203A}" };
        let show_w = sf(78.0);
        let add_w = sf(74.0);
        let sx0 = content_r - show_w;
        let ax0 = sx0 - sf(6.0) - add_w;
        fill_rr(ax0, py + sf(2.0), sx0 - sf(6.0), py + hdr_h - sf(2.0), sf(11.0), p.chip, 0.9);
        stroke_rr(ax0, py + sf(2.0), sx0 - sf(6.0), py + hdr_h - sf(2.0), sf(11.0), p.sep, 0.9, sf(1.0));
        pan_hover(ax0, (py + sf(2.0)).max(list_top), sx0 - sf(6.0), (py + hdr_h - sf(2.0)).min(list_bottom), sf(11.0), PAN_ID_START_PIN_ADD);
        text("+ Folder", TF_XSC.borrow().as_ref(), ax0, py + sf(2.0), sx0 - sf(6.0), py + hdr_h - sf(2.0), p.text, 1.0);

        fill_rr(sx0, py + sf(2.0), content_r, py + hdr_h - sf(2.0), sf(11.0), p.chip_hover, 0.9);
        pan_hover(sx0, (py + sf(2.0)).max(list_top), content_r, (py + hdr_h - sf(2.0)).min(list_bottom), sf(11.0), PAN_ID_START_PIN_EXPAND);
        text(show_lbl, TF_XSC.borrow().as_ref(), sx0, py + sf(2.0), content_r, py + hdr_h - sf(2.0), p.text, 1.0);
    }
    cy += hdr_h + sf(6.0);

    let pin_cols: usize = if col_w >= sf(500.0) { 6 } else { 5 };
    let pin_gap = sf(6.0);
    let cell_w = (col_w - (pin_cols as f32 - 1.0) * pin_gap) / pin_cols as f32;
    let cell_h = sf(76.0);
    let max_tiles = if START.pinned_open.get() { total_pinned_tiles } else { total_pinned_tiles.min(pin_cols * 2) };
    if total_pinned_tiles == 0 {
        let ey = list_top + cy - scroll_f;
        if ey + sf(24.0) > list_top && ey < list_bottom {
            text("No pinned apps yet — hover any app in All below to Pin.", TF_S.borrow().as_ref(), m, ey, content_r, ey + sf(24.0), p.sub, 1.0);
        }
        cy += sf(30.0);
    } else {
        for slot in 0..max_tiles {
            let col = slot % pin_cols;
            let row = slot / pin_cols;
            let x0 = m + col as f32 * (cell_w + pin_gap);
            let y0 = list_top + cy + row as f32 * (cell_h + pin_gap) - scroll_f;
            if slot < folders.len() {
                start_folder_cell(slot, &folders[slot], x0, y0, x0 + cell_w, y0 + cell_h, list_top, list_bottom);
            } else {
                let pi = slot - folders.len();
                let ai = pins[pi];
                start_pin_cell(ai, x0, y0, x0 + cell_w, y0 + cell_h, list_top, list_bottom);
                if START.home_selected.get() == pi as i32 && y0 + cell_h > list_top && y0 < list_bottom {
                    home_focus_ring(x0, y0, x0 + cell_w, y0 + cell_h, p.accent);
                }
            }
        }
        let pin_rows = (max_tiles + pin_cols - 1) / pin_cols;
        cy += pin_rows as f32 * (cell_h + pin_gap) + sf(8.0);
    }
    // Floating translucent ghost tile while dragging a Pinned app to reorder.
    if START.drag.on.get() {
        let drag_ai = START.drag.app.get();
        let cur = START.drag.at.get();
        let pm = sf(PAN_MARGIN as f32);
        let gx = cur.x as f32 - pm - cell_w * 0.5;
        let gy = cur.y as f32 - pm - cell_h * 0.5;
        let gr = rf(gx, gy, gx + cell_w, gy + cell_h);
        fill_rr(gr.left, gr.top, gr.right, gr.bottom, sf(12.0), p.chip_hover, 0.92);
        stroke_rr(gr.left, gr.top, gr.right, gr.bottom, sf(12.0), p.accent, 0.95, sf(1.6));
        let mut apps = APPS.borrow_mut();
        if let Some(app) = apps.get_mut(drag_ai as usize) {
            let icon_sz = sf(34.0);
            let cx = (gr.left + gr.right) * 0.5;
            draw_icon_at(&mut app.icon, cx - icon_sz * 0.5, gr.top + sf(10.0), icon_sz, 1.0);
            text(&app.name, TF_XSC.borrow().as_ref(), gr.left + sf(3.0), gr.top + sf(52.0), gr.right - sf(3.0), gr.bottom - sf(4.0), p.text, 1.0);
        }
    }

    // ------------------------------------------------------------------ 2. RECOMMENDED
    let sep1_y = list_top + cy - scroll_f;
    if sep1_y > list_top && sep1_y < list_bottom {
        fill_rr(m, sep1_y, content_r, sep1_y + sf(1.0), 0.0, p.sep, 0.8);
    }
    cy += sf(10.0);
    let rec_hdr_y = list_top + cy - scroll_f;
    if rec_hdr_y + sf(24.0) > list_top && rec_hdr_y < list_bottom {
        text("Recommended", TF_B.borrow().as_ref(), m, rec_hdr_y, content_r, rec_hdr_y + sf(24.0), p.text, 1.0);
    }
    cy += sf(28.0);

    let recs: Vec<i32> = START.lists.recent.borrow().clone();
    if recs.is_empty() {
        let ey = list_top + cy - scroll_f;
        if ey + sf(24.0) > list_top && ey < list_bottom {
            text("Recent and running apps will appear here.", TF_S.borrow().as_ref(), m, ey, content_r, ey + sf(24.0), p.sub, 1.0);
        }
        cy += sf(32.0);
    } else {
        let rec_show = recs.len().min(HOME_REC_MAX as usize);
        let rw = (col_w - sf(8.0)) * 0.5;
        let rh = sf(48.0);
        let rgap = sf(4.0);
        for (i, &ai) in recs.iter().take(rec_show).enumerate() {
            let x0 = m + (i % 2) as f32 * (rw + sf(8.0));
            let y0 = list_top + cy + (i / 2) as f32 * (rh + rgap) - scroll_f;
            start_row(ai, PAN_ID_START_REC + ai, x0, y0, x0 + rw, y0 + rh, list_top, list_bottom);
            if START.home_selected.get() == (pins.len() + i) as i32 && y0 + rh > list_top && y0 < list_bottom {
                home_focus_ring(x0, y0, x0 + rw, y0 + rh, p.accent);
            }
        }
        let rec_rows = (rec_show + 1) / 2;
        cy += rec_rows as f32 * (rh + rgap) + sf(10.0);
    }

    // ------------------------------------------------------------------ 3. ALL APPS (UNIFIED)
    let sep2_y = list_top + cy - scroll_f;
    if sep2_y > list_top && sep2_y < list_bottom {
        fill_rr(m, sep2_y, content_r, sep2_y + sf(1.0), 0.0, p.sep, 0.8);
    }
    cy += sf(10.0);

    let filtered = filtered_all_indices();
    let all_hdr_y = list_top + cy - scroll_f;
    if all_hdr_y + sf(30.0) > list_top && all_hdr_y < list_bottom {
        text("All", TF_B.borrow().as_ref(), m, all_hdr_y, m + sf(40.0), all_hdr_y + sf(28.0), p.text, 1.0);
        let cx0 = m + sf(32.0);
        fill_rr(cx0, all_hdr_y + sf(5.0), cx0 + sf(34.0), all_hdr_y + sf(23.0), sf(9.0), p.chip, 1.0);
        text(&filtered.len().to_string(), TF_XSC.borrow().as_ref(), cx0, all_hdr_y + sf(5.0), cx0 + sf(34.0), all_hdr_y + sf(23.0), p.sub, 1.0);

        // Segmented pill switcher: Category | Grid | List A-Z
        let seg_w = sf(204.0);
        let seg_x0 = content_r - seg_w;
        let seg_y0 = all_hdr_y + sf(1.0);
        let seg_y1 = all_hdr_y + sf(27.0);
        fill_rr(seg_x0, seg_y0, content_r, seg_y1, sf(10.0), p.chip, 0.9);
        stroke_rr(seg_x0, seg_y0, content_r, seg_y1, sf(10.0), p.sep, 0.85, sf(1.0));
        let sw = (seg_w - sf(6.0)) / 3.0;
        for (mi, lbl) in ["Category", "Grid", "List A-Z"].iter().enumerate() {
            let bx0 = seg_x0 + sf(3.0) + mi as f32 * sw;
            let bx1 = bx0 + sw;
            let active = view_mode == mi as i32;
            if active {
                fill_rr(bx0, seg_y0 + sf(2.0), bx1, seg_y1 - sf(2.0), sf(8.0), p.chip_hover, 1.0);
                stroke_rr(bx0, seg_y0 + sf(2.0), bx1, seg_y1 - sf(2.0), sf(8.0), p.accent, 0.55, sf(1.0));
            }
            pan_hover(bx0, (seg_y0 + sf(2.0)).max(list_top), bx1, (seg_y1 - sf(2.0)).min(list_bottom), sf(8.0), PAN_ID_START_VIEW_MODE + mi as i32);
            text(lbl, TF_XSC.borrow().as_ref(), bx0, seg_y0 + sf(2.0), bx1, seg_y1 - sf(2.0), if active { p.text } else { p.sub }, 1.0);
        }
    }
    cy += sf(34.0);

    // Filter chips: All | AetherRS | Apps | Tools
    let chip_y = list_top + cy - scroll_f;
    if chip_y + sf(26.0) > list_top && chip_y < list_bottom {
        let mut fx = m;
        for (fi, (lbl, w_dip)) in [("All", 46.0), ("AetherRS", 76.0), ("Apps", 56.0), ("Tools", 58.0)].iter().enumerate() {
            let fw = sf(*w_dip);
            let active = filter_mode == fi as i32;
            if active {
                fill_rr(fx, chip_y, fx + fw, chip_y + sf(24.0), sf(12.0), p.accent, 0.92);
            } else {
                fill_rr(fx, chip_y, fx + fw, chip_y + sf(24.0), sf(12.0), p.chip, 0.85);
                stroke_rr(fx, chip_y, fx + fw, chip_y + sf(24.0), sf(12.0), p.sep, 0.85, sf(1.0));
            }
            pan_hover(fx, chip_y.max(list_top), fx + fw, (chip_y + sf(24.0)).min(list_bottom), sf(12.0), PAN_ID_START_FILTER + fi as i32);
            text(
                lbl,
                TF_XSC.borrow().as_ref(),
                fx,
                chip_y,
                fx + fw,
                chip_y + sf(24.0),
                if active { crate::shell::widgets::on_accent(p.accent) } else { p.sub },
                1.0,
            );
            fx += fw + sf(6.0);
        }
    }
    cy += sf(32.0);
    START.all_top.set(cy);

    let decode_px = s(28.0);
    let all_refs = START.all.borrow();
    let all_meta = START.all_rows.borrow();

    if filtered.is_empty() {
        let ey = list_top + cy - scroll_f;
        if ey + sf(24.0) > list_top && ey < list_bottom {
            let busy = ST_IDX_BUSY.load(std::sync::atomic::Ordering::SeqCst) && START.index.borrow().is_empty();
            let note = if busy { "Loading app list\u{2026}" } else { "No apps match this filter." };
            text(note, TF_S.borrow().as_ref(), m, ey, content_r, ey + sf(24.0), p.sub, 1.0);
        }
        cy += sf(36.0);
    } else if view_mode == 1 {
        // GRID VIEW
        let gcols: usize = if col_w >= sf(500.0) { 5 } else { 4 };
        let ggap = sf(6.0);
        let gw = (col_w - (gcols as f32 - 1.0) * ggap) / gcols as f32;
        let gh = sf(74.0);
        let row_step = gh + ggap;
        let total_rows = (filtered.len() + gcols - 1) / gcols;
        let first_row = (((scroll_f - cy) / row_step).floor().max(0.0) as usize).min(total_rows);
        let last_row = ((((scroll_f + view_h - cy) / row_step).ceil().max(0.0) as usize) + 1).min(total_rows);
        for r_idx in first_row..last_row {
            for c_idx in 0..gcols {
                let idx_f = r_idx * gcols + c_idx;
                let Some(&orig_i) = filtered.get(idx_f) else { break };
                let Some(&rf) = all_refs.get(orig_i as usize) else { continue };
                let x0 = m + c_idx as f32 * (gw + ggap);
                let y0 = list_top + cy + r_idx as f32 * row_step - scroll_f;
                let x1 = x0 + gw;
                let y1 = y0 + gh;
                if y1 <= list_top || y0 >= list_bottom {
                    continue;
                }
                pan_hover(x0, y0.max(list_top), x1, y1.min(list_bottom), sf(11.0), PAN_ID_START_ALL_APP + orig_i);
                draw_all_app_icon(rf, (x0 + x1) * 0.5 - sf(16.0), y0 + sf(10.0), sf(32.0), s(36.0));
                st_all_app_with_name(rf, |name| {
                    text(crate::lang::keep(name), TF_XSC.borrow().as_ref(), x0 + sf(3.0), y0 + sf(48.0), x1 - sf(3.0), y1 - sf(4.0), p.text, 1.0);
                });
            }
        }
        cy += total_rows as f32 * row_step + sf(12.0);
    } else if view_mode == 0 {
        // CATEGORY VIEW
        let cats: [&str; 6] = [
            "AetherRS Apps",
            "System & Admin Tools",
            "Development",
            "Internet & Communication",
            "Media & Graphics",
            "Apps & Utilities",
        ];
        let mut buckets: [Vec<i32>; 6] = Default::default();
        for &orig_i in &filtered {
            if let Some(&rf) = all_refs.get(orig_i as usize) {
                let cname = st_all_app_with_name(rf, app_category_name);
                let bi = cats.iter().position(|&c| c == cname).unwrap_or(5);
                buckets[bi].push(orig_i);
            }
        }
        let row_h = sf(36.0);
        let row_step = sf(38.0);
        for (bi, list) in buckets.iter().enumerate() {
            if list.is_empty() {
                continue;
            }
            let hy = list_top + cy - scroll_f;
            if hy + sf(24.0) > list_top && hy < list_bottom {
                text(cats[bi], TF_SS.borrow().as_ref(), m, hy, content_r, hy + sf(22.0), p.accent, 1.0);
            }
            cy += sf(24.0);
            for &orig_i in list {
                let y = list_top + cy - scroll_f;
                if y + row_h > list_top && y < list_bottom {
                    if let Some(&rf) = all_refs.get(orig_i as usize) {
                        draw_all_list_row(orig_i, rf, None, m, content_r, y, row_h, list_top, list_bottom, decode_px);
                    }
                }
                cy += row_step;
            }
            cy += sf(8.0);
        }
    } else {
        // LIST A-Z VIEW (Virtualized for 60-240 FPS with hundreds of apps)
        let row_h = sf(38.0);
        let row_step = sf(40.0);
        let n = filtered.len();
        let first = (((scroll_f - cy) / row_step).floor().max(0.0) as usize).min(n);
        let last = ((((scroll_f + view_h - cy) / row_step).ceil().max(0.0) as usize) + 1).min(n);
        let mut prev_ch = if first > 0 {
            filtered
                .get(first - 1)
                .and_then(|&oi| all_meta.get(oi as usize))
                .map(|m| m.group_ch)
                .unwrap_or('\0')
        } else {
            '\0'
        };
        for idx_f in first..last {
            let orig_i = filtered[idx_f];
            let (Some(&rf), Some(&meta)) = (all_refs.get(orig_i as usize), all_meta.get(orig_i as usize)) else {
                continue;
            };
            let starts = meta.group_ch != prev_ch;
            prev_ch = meta.group_ch;
            let y = list_top + cy + idx_f as f32 * row_step - scroll_f;
            draw_all_list_row(
                orig_i,
                rf,
                if starts { Some(meta.group) } else { None },
                m,
                content_r,
                y,
                row_h,
                list_top,
                list_bottom,
                decode_px,
            );
        }
        // Prefetch 2 icons just below the viewport fold
        for idx_f in last..(last + 2).min(n) {
            let orig_i = filtered[idx_f];
            if let Some(&rf) = all_refs.get(orig_i as usize) {
                if rf.kind == 0 {
                    start_icon_want(rf.reference, decode_px);
                }
            }
        }
        cy += n as f32 * row_step + sf(14.0);
    }

    drop(all_meta);
    drop(all_refs);
    START.content_height.set(cy);

    if let Some(rt) = RT.borrow().as_ref() {
        unsafe { rt.PopAxisAlignedClip() };
    }

    // Sticky A-Z Vertical Jump Rail on right edge of left column (List A-Z mode)
    if show_az_rail {
        let letter_h = (list_bottom - list_top) / 26.0;
        let letter_x = lx1 - rail_w;
        let tf_xsc = TF_XSC.borrow();
        for (i, &letter) in ALPHA_LABELS.iter().enumerate() {
            let y = list_top + i as f32 * letter_h;
            pan_hover(letter_x, y, lx1, y + letter_h, sf(4.0), PAN_ID_START_ALPHA + i as i32);
            text(letter, tf_xsc.as_ref(), letter_x, y, lx1, y + letter_h, p.sub2, 1.0);
        }
    } else if cy > view_h {
        // Thin vertical scroll thumb in Grid/Category mode
        let track_h = list_bottom - list_top;
        let thumb_h = (track_h * (view_h / cy)).clamp(sf(28.0), track_h);
        let frac = (scroll_f / (cy - view_h).max(1.0)).clamp(0.0, 1.0);
        let ty = list_top + frac * (track_h - thumb_h);
        fill_rr(lx1 - sf(4.0), ty, lx1, ty + thumb_h, sf(2.0), p.sub2, 0.55);
    }
}

pub fn start_draw(w: f32, h: f32) {
    crate::log::timed("lists", start_build_lists);
    let m = sf(20.0);
    let top = sf(18.0);
    let col_gap = sf(18.0);
    let collapsed = START.hub.collapsed.get() || side_hub_hidden_by_ini();
    let show_side = !collapsed || ST_Q_LEN.get() != 0;
    let hub_w = if show_side { sf(254.0).min((w - m * 2.0) * 0.34) } else { 0.0 };
    let lx1 = if show_side { w - m - hub_w - col_gap } else { w - m };
    let px0 = w - m - hub_w;
    let px1 = w - m;
    let body_bot = h - sf(66.0);
    let foot_t = h - sf(58.0);
    let p = PALETTE.borrow();

    // Top search pill (plus expand Hub pill when collapsed)
    let search_r = if collapsed && ST_Q_LEN.get() == 0 && !side_hub_hidden_by_ini() {
        lx1 - sf(72.0)
    } else {
        lx1
    };
    let search_h = sf(42.0);
    fill_rr(m, top, search_r, top + search_h, sf(21.0), p.chip, 1.0);
    stroke_rr(
        m,
        top,
        search_r,
        top + search_h,
        sf(21.0),
        if ST_Q_LEN.get() > 0 { p.accent } else { p.sep },
        if ST_Q_LEN.get() > 0 { 0.75 } else { 0.95 },
        sf(1.1),
    );
    pan_hover(m, top, search_r, top + search_h, sf(21.0), PAN_ID_START_Q);
    glyph(0xE721, TF_GLYPH.borrow().as_ref(), m + sf(21.0), top + search_h * 0.5, sf(9.5), p.sub, 1.0);
    start_query_draw(m, top, search_r);

    if collapsed && ST_Q_LEN.get() == 0 && !side_hub_hidden_by_ini() {
        let ex0 = search_r + sf(8.0);
        fill_rr(ex0, top + sf(4.0), lx1, top + search_h - sf(4.0), sf(17.0), p.chip, 1.0);
        stroke_rr(ex0, top + sf(4.0), lx1, top + search_h - sf(4.0), sf(17.0), p.sep, 0.9, sf(1.0));
        pan_hover(ex0, top + sf(4.0), lx1, top + search_h - sf(4.0), sf(17.0), PAN_ID_START_SIDE_COLLAPSE);
        text("\u{00AB} Hub", TF_XSC.borrow().as_ref(), ex0, top + sf(4.0), lx1, top + search_h - sf(4.0), p.text, 1.0);
    }

    if ST_Q_LEN.get() != 0 {
        let sec_y = top + sf(56.0);
        let mut y = sec_y;
        let list_bot = body_bot;
        let n_hits = START.found.count.get();
        if n_hits != 0 {
            text("Best match", TF_SS.borrow().as_ref(), m, y, lx1, y + sf(18.0), p.sub, 1.0);
            y += sf(24.0);
            st_res_row(0, m, y, lx1, y + sf(64.0), true);
            y += sf(64.0) + sf(12.0);
            if n_hits > 1 {
                text("Apps & Results", TF_SS.borrow().as_ref(), m, y, lx1, y + sf(18.0), p.sub, 1.0);
                y += sf(24.0);
            }
            let rh = sf(40.0);
            let fit = ((list_bot - sf(52.0) - y) / (rh + sf(2.0))) as i32;
            let sel = START.found.selected.get();
            let mut first = 1;
            if fit > 0 && sel < n_hits && sel >= first + fit {
                first = sel - fit + 1;
            }
            for k in first..n_hits.min(first + fit) {
                st_res_row(k, m, y, lx1, y + rh, false);
                y += rh + sf(2.0);
            }
        } else {
            let busy = ST_IDX_BUSY.load(std::sync::atomic::Ordering::SeqCst) && START.index.borrow().is_empty();
            let note = if busy { "Loading app list\u{2026}" } else { "No matching apps" };
            text(note, TF_S.borrow().as_ref(), m, y, lx1, y + sf(20.0), p.sub, 1.0);
            y += sf(30.0);
        }
        y += sf(6.0);
        fill_rr(m + sf(10.0), y, lx1 - sf(10.0), y + 1.0, 0.0, p.sep, 1.0);
        y += sf(8.0);
        st_res_row(n_hits, m, y, lx1, y + sf(40.0), false);
        crate::log::timed("preview", || st_preview(px0, top, px1, body_bot));
        start_footer(w, m, foot_t);
        if START.power.menu.get() != 0 {
            start_power_menu(w, h, m, foot_t);
        }
        return;
    }

    // Unified Scrollable Left Column (Pinned + Pin Folders -> Recommended -> All)
    let list_top = top + search_h + sf(12.0);
    crate::log::timed("apps", || start_unified_left_draw(m, lx1, list_top, body_bot));

    // Sticky Collapsible Right Hub
    if show_side {
        crate::log::timed("hub", || start_right_hub(px0, top, px1, body_bot));
    }

    // Bottom Footer Bar
    start_footer(w, m, foot_t);

    // Floating Inline Pin Folder Popup (above everything except power menu)
    if START.folders.open.get() >= 0 {
        start_folder_popup_draw(w, h, m, lx1);
    }

    // Power Menu Popup
    if START.power.menu.get() != 0 {
        start_power_menu(w, h, m, foot_t);
    }
}

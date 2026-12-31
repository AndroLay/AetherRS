//! The picture of the search results and the preview beside them.

use aether_shell_rt::drawing::{
    BR, DW, RT, TF_B, TF_GLYPH_LG, TF_GLYPH_MD, TF_GLYPH_SM, TF_MEDC, TF_S, TF_SC, TF_SSC, TF_SUB, TF_XSC, fill_rr,
    glyph, set_color, stroke_rr, text,
};
use aether_shell_rt::prelude::*;
use aether_shell_rt::programs::APPS;
use aether_shell_rt::theme::PALETTE;
use aether_shell_rt::win::sf;
use crate::features::panel_area::pan_hover;
use crate::features::panel_area::ids::{PAN_ID_START_FILES, PAN_ID_START_OPEN, PAN_ID_START_Q_CLEAR, PAN_ID_START_RES};
use super::query::{W12Q_FILES, W12Q_NORMAL, w12_query_classify};
use super::draw::{pt2, st_text_wrap_c};
use super::file_rows::FileKind;
use super::file_search;
use super::icons::st_hit_icon_draw;
use super::keys::st_query_text;
use super::results::{
    START_MAXQ, ST_HIT_APP_LIST, ST_HIT_CALC, ST_HIT_CMD, ST_HIT_FILE, ST_HIT_SETTING, StHit, st_hit_name,
};
use super::settings_pages::st_setting_is_app;
use super::state::{START, ST_Q_LEN};

fn st_text_hl(s: &str, f: Option<&IDWriteTextFormat>, l: f32, t: f32, r: f32, b: f32, c: D2D1_COLOR_F, mpos: i32, mlen: i32) {
    let wide = to_wide(s);
    let n = wide.len() as i32;
    if mpos < 0 || mlen <= 0 || mpos >= n {
        text(s, f, l, t, r, b, c, 1.0);
        return;
    }
    let Some(f) = f else { return };
    let Some(dw) = DW.borrow().as_ref().cloned() else { return };
    let Some(rt) = RT.borrow().as_ref().cloned() else { return };
    let Ok(lay) = (unsafe { dw.CreateTextLayout(&wide, f, (r - l).max(1.0), (b - t).max(1.0)) }) else {
        text(s, Some(f), l, t, r, b, c, 1.0);
        return;
    };
    aether_shell_rt::drawing::note_text(s, l, t, r, b);
    let rg = DWRITE_TEXT_RANGE { startPosition: mpos as u32, length: mlen as u32 };
    unsafe {
        let _ = lay.SetFontWeight(DWRITE_FONT_WEIGHT_BOLD, rg);
    }
    set_color(c, 1.0);
    if let Some(br) = BR.borrow().as_ref() {
        unsafe { rt.DrawTextLayout(pt2(l, t), &lay, br, D2D1_DRAW_TEXT_OPTIONS_CLIP) };
    }
}

fn st_append_parent(dst: &mut String, path: &str) {
    let Some(end) = path.rfind('\\') else { return };
    let start = path[..end].rfind('\\').map_or(0, |i| i + 1);
    if end <= start {
        return;
    }
    let seg: Vec<u16> = path[start..end].encode_utf16().take(259).collect();
    dst.push_str(" \u{00B7} ");
    dst.push_str(&String::from_utf16_lossy(&seg));
}

fn st_web_indexing() -> bool {
    let q = from_wide(&START.found.query.borrow()[..]);
    let mut rest: &str = "";
    let mode = w12_query_classify(&q, Some(&mut rest));
    if (mode != W12Q_NORMAL && mode != W12Q_FILES) || rest.is_empty() || !file_search::indexing() {
        return false;
    }
    let n = START.found.count.get().max(0) as usize;
    let hits = START.found.hits.borrow();
    !hits.iter().take(n).any(|h| h.kind == ST_HIT_FILE)
}

fn st_hit_kind(hh: &StHit) -> String {
    if hh.kind == ST_HIT_SETTING {
        return if st_setting_is_app(hh.reference.max(0) as usize) {
            "App".to_string()
        } else {
            "Windows Settings".to_string()
        };
    }
    if hh.kind == ST_HIT_CALC {
        return "Calculator \u{00B7} Enter to copy".to_string();
    }
    if hh.kind == ST_HIT_CMD {
        return "Command \u{00B7} Ctrl+Shift+Enter as admin".to_string();
    }
    if hh.kind == ST_HIT_FILE {
        if let Some(r) = file_search::row(hh.reference) {
            let mut out = String::from(match r.kind {
                FileKind::Folder => "Folder",
                FileKind::Recent => "Recent",
                FileKind::File => "File",
            });
            st_append_parent(&mut out, &r.path);
            return out;
        }
    }
    if hh.kind == ST_HIT_APP_LIST {
        let apps = APPS.borrow();
        if let Some(a) = apps.get(hh.reference as usize) {
            if !a.wins.is_empty() {
                return "App \u{2022} Running".to_string();
            }
            if a.pin >= 0 || a.spin != 0 {
                return "App \u{2022} Pinned".to_string();
            }
        }
    }
    "App".to_string()
}

pub(super) fn st_res_row(k: i32, x0: f32, y0: f32, x1: f32, y1: f32, big: bool) {
    let p = PALETTE.borrow();
    let sel = k == START.found.selected.get();
    if sel {
        fill_rr(x0, y0, x1, y1, sf(10.0), p.chip_hover, 1.0);
        let cy = (y0 + y1) * 0.5;
        let half = sf(if big { 10.0 } else { 8.0 });
        fill_rr(x0, cy - half, x0 + sf(3.0), cy + half, sf(1.5), p.accent, 1.0);
    }
    let n_hits = START.found.count.get();
    let id = if k == n_hits { PAN_ID_START_FILES } else { PAN_ID_START_RES + k };
    pan_hover(x0, y0, x1, y1, sf(10.0), id);
    if k == n_hits {
        let q = from_wide(&START.found.query.borrow()[..]);
        let mut rest: &str = "";
        w12_query_classify(&q, Some(&mut rest));
        let full_label = format!("Search the web: \u{201C}{}\u{201D}", rest);
        let wide: Vec<u16> = full_label.encode_utf16().take(START_MAXQ as usize + 39).collect();
        let label = String::from_utf16_lossy(&wide);
        glyph(0xE774, TF_GLYPH_MD.borrow().as_ref(), x0 + sf(26.0), (y0 + y1) * 0.5, sf(10.0), p.glyph, 1.0);
        if st_web_indexing() {
            text(&label, TF_S.borrow().as_ref(), x0 + sf(48.0), y0 + sf(3.0), x1 - sf(30.0), y0 + sf(21.0), p.text, 1.0);
            text("Indexing files\u{2026}", TF_SUB.borrow().as_ref(), x0 + sf(48.0), y0 + sf(21.0), x1 - sf(30.0), y1 - sf(1.0), p.sub, 1.0);
        } else {
            text(&label, TF_S.borrow().as_ref(), x0 + sf(48.0), y0, x1 - sf(10.0), y1, p.text, 1.0);
        }
        glyph(0xE76C, TF_GLYPH_SM.borrow().as_ref(), x1 - sf(18.0), (y0 + y1) * 0.5, sf(8.0), p.sub, 1.0);
        return;
    }
    let hh: StHit = {
        let hits = START.found.hits.borrow();
        match hits.get(k as usize) {
            Some(h) => *h,
            None => return,
        }
    };
    if big {
        st_hit_icon_draw(&hh, x0 + sf(14.0), y0 + (y1 - y0 - sf(36.0)) * 0.5, sf(36.0));
        let name = st_hit_name(&hh);
        st_text_hl(&name, TF_B.borrow().as_ref(), x0 + sf(62.0), y0 + sf(12.0), x1 - sf(12.0), y0 + sf(34.0), p.text, hh.match_pos, hh.match_len);
        let ket = st_hit_kind(&hh);
        text(&ket, TF_SUB.borrow().as_ref(), x0 + sf(62.0), y0 + sf(34.0), x1 - sf(12.0), y0 + sf(52.0), p.sub, 1.0);
    } else {
        st_hit_icon_draw(&hh, x0 + sf(14.0), y0 + (y1 - y0 - sf(24.0)) * 0.5, sf(24.0));
        let name = st_hit_name(&hh);
        st_text_hl(&name, TF_S.borrow().as_ref(), x0 + sf(48.0), y0, x1 - sf(10.0), y1, p.text, hh.match_pos, hh.match_len);
    }
}

fn st_query_quoted_label(rest: &str) -> String {
    let quoted = format!("\u{201C}{}\u{201D}", rest);
    let wide: Vec<u16> = quoted.encode_utf16().take(START_MAXQ as usize + 39).collect();
    String::from_utf16_lossy(&wide)
}

pub(super) fn st_preview(l: f32, t: f32, r: f32, b: f32) {
    let p = PALETTE.borrow();
    fill_rr(l, t, r, b, sf(16.0), p.chip, 1.0);
    stroke_rr(l, t, r, b, sf(16.0), p.sep, 1.0, sf(1.0));
    let cx = (l + r) * 0.5;
    let inn = sf(18.0);
    let sel = START.found.selected.get();
    let files = sel >= START.found.count.get();
    let hit: Option<StHit> = if files { None } else { START.found.hits.borrow().get(sel as usize).copied() };
    let more = super::more::unfolded();
    let n = more.unwrap_or(0);
    // Without room for the unfolded options the picture gives way.
    let small = n > 0 && t + sf(290.0 + 34.0 * n as f32) > b;
    let mut y = t + sf(if small { 18.0 } else { 36.0 });
    if small {
        y -= sf(72.0);
    } else if files {
        glyph(0xE774, TF_GLYPH_LG.borrow().as_ref(), cx, y + sf(28.0), sf(28.0), p.glyph, 1.0);
    } else if let Some(hh) = hit.as_ref() {
        st_hit_icon_draw(hh, cx - sf(28.0), y, sf(56.0));
    }
    y += sf(72.0);
    let title = if files {
        let q = from_wide(&START.found.query.borrow()[..]);
        let mut rest: &str = "";
        w12_query_classify(&q, Some(&mut rest));
        st_query_quoted_label(rest)
    } else {
        hit.as_ref().map(st_hit_name).unwrap_or_default()
    };
    st_text_wrap_c(&title, &TF_MEDC, l + inn, y, r - inn, y + sf(44.0), p.text);
    y += sf(46.0);
    let ket = if files {
        "Open in browser".to_string()
    } else {
        hit.as_ref().map(st_hit_kind).unwrap_or_default()
    };
    text(&ket, TF_SC.borrow().as_ref(), l + inn, y, r - inn, y + sf(18.0), p.sub, 1.0);
    y += sf(34.0);
    fill_rr(l + inn, y, r - inn, y + 1.0, 0.0, p.sep, 1.0);
    y += sf(14.0);
    let bh = sf(40.0);
    fill_rr(l + inn, y, r - inn, y + bh, sf(20.0), p.accent_soft, 1.0);
    stroke_rr(l + inn, y, r - inn, y + bh, sf(20.0), p.accent, 0.85, sf(1.4));
    pan_hover(l + inn, y, r - inn, y + bh, sf(20.0), PAN_ID_START_OPEN);
    let icon: u16 = if files { 0xE721 } else { 0xE8A7 };
    glyph(icon, TF_GLYPH_SM.borrow().as_ref(), l + inn + sf(22.0), y + bh * 0.5, sf(8.0), p.accent, 1.0);
    let aksi = if files { "Search" } else { "Open" };
    text(aksi, TF_SSC.borrow().as_ref(), l + inn, y, r - inn, y + bh, p.text, 1.0);
    if more.is_some() {
        super::more::draw(l + inn, y + bh + sf(6.0), r - inn, b - sf(10.0), n);
    }
    if n > 0 {
        return;
    }
    text("\u{2191} \u{2193} select  \u{2022}  Enter open", TF_XSC.borrow().as_ref(), l + inn, b - sf(34.0), r - inn, b - sf(14.0), p.sub2, 1.0);
}

pub(super) fn start_query_draw(m: f32, top: f32, lx1: f32) {
    let p = PALETTE.borrow();
    let q_len = ST_Q_LEN.get();
    let h = sf(42.0);
    if q_len == 0 {
        aether_core::ime::here(m + sf(42.0), top + sf(12.0), top + sf(30.0));
        text(
            "Search apps, files, settings, or =math...",
            TF_B.borrow().as_ref(),
            m + sf(42.0),
            top,
            lx1 - sf(16.0),
            top + h,
            p.sub,
            1.0,
        );
        return;
    }
    let x = m + sf(42.0);
    let right = lx1 - sf(38.0);
    let q = st_query_text();
    let (caret, sel) = crate::text_edit::view("start", &q);
    let x_of = |at: usize| (x + aether_shell_rt::drawing::measure_text(&q[..at], TF_B.borrow().as_ref())).min(right);
    if !sel.is_empty() {
        fill_rr(x_of(sel.start) - sf(1.0), top + sf(9.0), x_of(sel.end) + sf(1.0), top + sf(33.0), sf(4.0), p.accent, 0.45);
    }
    text(&q, TF_B.borrow().as_ref(), x, top, right, top + h, p.text, 1.0);
    aether_core::ime::here(x_of(caret), top + sf(12.0), top + sf(30.0));
    if sel.is_empty() {
        let cx = x_of(caret) + sf(1.0);
        fill_rr(cx, top + sf(12.0), cx + sf(1.5), top + sf(30.0), 0.0, p.accent, 1.0);
    }
    // Clear button
    let clr_x0 = lx1 - sf(34.0);
    pan_hover(clr_x0, top + sf(7.0), lx1 - sf(6.0), top + h - sf(7.0), sf(14.0), PAN_ID_START_Q_CLEAR);
    text("\u{00D7}", TF_SC.borrow().as_ref(), clr_x0, top + sf(7.0), lx1 - sf(6.0), top + h - sf(7.0), p.sub, 1.0);
}

//! Arranging pages and cards, and changing the look, in the notch itself.

use crate::drawing::{
    TF_BS, TF_GLYPH_SM, TF_S, TF_XS, bt_card, dashed_rr, fill_rr, glyph, measure_text, text, wf_text_c,
};
use crate::notch::state::{NTT_HOME, NT_OPEN};
use crate::prefs::{NOTCH_ON, ini_write};
use crate::prelude::*;
use crate::theme::{LIGHT, PALETTE};
use crate::win::sf;
use aether_schema::notch_look as look;
use super::choices::{nt_choice, nt_colors, nt_shapes, nt_slider, nt_stepper};
use super::ids::{
    NI_EDIT, NI_EDIT_ALL_SET, NI_EDIT_CARD, NI_EDIT_CUSTOM_ADD, NI_EDIT_DONE, NI_EDIT_HIDE_CARD, NI_EDIT_MAIN,
    NI_EDIT_NOTE, NI_EDIT_PAGE, NI_EDIT_RENAME, NI_EDIT_RESET, NI_EDIT_TAB, NI_TAB, NTT_CUSTOM,
};
use super::open::{nt_close, nt_open};
use super::pages::{CARDS, PAGES, nt_cards, nt_main_tab, nt_pages, nt_refit, pages_load};
use super::parts::{nt_button, nt_chip, nt_hover, nt_inval, nt_local};
use super::state::{NOTCH, NT_STATE, NT_WND, nt_alive};
use super::window::notch_create;

pub(super) const NT_EDIT_GAP: f32 = 12.0;
pub(super) const NT_EDIT_STUDIO_H: f32 = 312.0;
/// Above each card while arranging: the grip and the button that hides it, clear of the card's own title.
pub(super) const NT_EDIT_LANE: f32 = 22.0;
/// Arranging, dragging and renaming.
pub(super) struct EditState {
    /// Direct Notch Edit Mode: floating 4-tab Notch Edit Studio card below live Notch + smooth drag-and-drop.
    pub(super) on: Cell<bool>,
    pub(super) tab: Cell<i32>,
    /// Drag-and-drop state in Edit Mode: kind (0=none, 1=tab, 2=card), item index in PAGES/CARDS, start x, cur x, active.
    pub(super) drag_kind: Cell<i32>,
    pub(super) drag_x: Cell<f32>,
    pub(super) dragging: Cell<bool>,
    /// Rendered tab positions (PAGES index, (left, right)) in logical notch coords for drag-and-drop.
    pub(super) tab_rects: RefCell<Vec<(usize, (f32, f32))>>,
    /// Inline page rename state: PAGES index being renamed (-1 = none) + typed text.
    pub(super) rename: Cell<i32>,
    pub(super) rename_text: RefCell<String>,
}

impl EditState {
    pub(super) const fn new() -> Self {
        Self {
            on: Cell::new(false),
            tab: Cell::new(1),
            drag_kind: Cell::new(0),
            drag_x: Cell::new(0.0),
            dragging: Cell::new(false),
            tab_rects: RefCell::new(Vec::new()),
            rename: Cell::new(-1),
            rename_text: RefCell::new(String::new()),
        }
    }
}

/// Floating 4-tab Notch Edit Studio rendered cleanly below the live Notch (Part C).
pub(super) fn nt_draw_edit_bar(l: f32, t: f32, r: f32, b: f32) {
    let p = *PALETTE.borrow();
    // Floating frosted Studio container
    bt_card(l, t, r, b, sf(16.0), &p.panel, &p.accent_line, 1.2);
    let pad = sf(12.0);
    let ix0 = l + pad;
    let ix1 = r - pad;

    // Header row: "Notch Edit Studio" | 4 Tabs | "All Settings"
    let h0 = t + sf(10.0);
    let h1 = h0 + sf(28.0);
    text("Notch Edit Studio", TF_BS.borrow().as_ref(), ix0, h0, ix0 + sf(138.0), h1, p.text, 1.0);
    let all_w = sf(84.0);
    nt_button(ix1 - all_w, h0, ix1, h1, "All Settings", NI_EDIT_ALL_SET, false);

    const TABS: [&str; 3] = ["Layout & Cards", "Appearance", "Type & Motion"];
    let cur_tab = NOTCH.edit.tab.get().clamp(0, 2);
    let mut tx = ix0 + sf(142.0);
    let tab_max_r = ix1 - all_w - sf(10.0);
    for (ti, lbl) in TABS.iter().enumerate() {
        let tw = measure_text(lbl, TF_XS.borrow().as_ref()) + sf(18.0);
        if tx + tw > tab_max_r {
            break;
        }
        let on = cur_tab == ti as i32;
        nt_chip(tx, h0 + sf(2.0), tx + tw, h1 - sf(2.0), lbl, NI_EDIT_TAB + ti as i32, on);
        tx += tw + sf(6.0);
    }
    fill_rr(ix0, h1 + sf(6.0), ix1, h1 + sf(7.0), 0.0, p.line, 1.0);

    // Body area between header and footer
    let body_t = h1 + sf(12.0);
    let foot_t = b - sf(38.0);
    let r1_t = body_t;
    let r1_b = r1_t + sf(26.0);
    let r2_t = r1_b + sf(10.0);
    let r2_b = r2_t + sf(26.0);
    let r3_t = r2_b + sf(10.0);
    let r3_b = (r3_t + sf(26.0)).min(foot_t - sf(6.0));

    match cur_tab {
        0 => {
            // Tab 0: Layout & Cards
            let mut x = ix0;
            nt_choice(x, r1_t, x + sf(186.0), r1_b, &look::SHAPE, crate::prefs::NOTCH_SHAPE.get());
            x += sf(196.0);
            nt_choice(x, r1_t, x + sf(156.0), r1_b, &look::ALIGN, crate::prefs::NOTCH_ALIGN.get());
            x += sf(166.0);
            if x + sf(92.0) <= ix1 {
                nt_stepper(&mut x, r1_t, r1_b, "Size", &look::SIZE, crate::prefs::NOTCH_SIZE.get());
            }
            if x + sf(82.0) <= ix1 {
                nt_stepper(&mut x, r1_t, r1_b, "W", &look::WIDTH, crate::prefs::NOTCH_WIDTH.get());
            }
            if x + sf(82.0) <= ix1 {
                nt_stepper(&mut x, r1_t, r1_b, "H", &look::HEIGHT, crate::prefs::NOTCH_HEIGHT.get());
            }

            // Row 2: Gap, Pad, Cards toggle pills
            let mut x2 = ix0;
            nt_stepper(&mut x2, r2_t, r2_b, "Spacing", &look::GAP, crate::prefs::NOTCH_GAP.get());
            nt_stepper(&mut x2, r2_t, r2_b, "Padding", &look::PAD, crate::prefs::NOTCH_PAD.get());
            let shown_cards = if NOTCH.tab.get() == NTT_CUSTOM {
                crate::prefs::NOTCH_CUSTOM_CARDS.borrow().clone()
            } else {
                nt_cards()
            };
            const CLBL: [&str; 4] = ["Clock", "Media", "Timer", "System"];
            for (ci, lbl) in CLBL.iter().enumerate() {
                let on = shown_cards.contains(&ci);
                let txt = if on { format!("\u{2713} {lbl}") } else { format!("+ {lbl}") };
                let cw = measure_text(&txt, TF_XS.borrow().as_ref()) + sf(16.0);
                if x2 + cw > ix1 {
                    break;
                }
                nt_button(x2, r2_t, x2 + cw, r2_b, &txt, NI_EDIT_CARD + ci as i32, on);
                x2 += cw + sf(5.0);
            }

            // Row 3: Pages enable/disable + inline Rename & Set Main
            if NOTCH.edit.rename.get() >= 0 {
                let buf = NOTCH.edit.rename_text.borrow().clone();
                let prompt = format!("Rename page: {}_", buf);
                bt_card(ix0, r3_t, ix1 - sf(136.0), r3_b, sf(8.0), &p.chip, &p.accent, 1.0);
                text(&prompt, TF_XS.borrow().as_ref(), ix0 + sf(8.0), r3_t, ix1 - sf(142.0), r3_b, p.text, 1.0);
                nt_button(ix1 - sf(130.0), r3_t, ix1 - sf(68.0), r3_b, "Save", NI_EDIT_RENAME, true);
                nt_button(ix1 - sf(64.0), r3_t, ix1, r3_b, "Cancel", NI_EDIT_MAIN, false);
            } else {
                let ren_w = sf(62.0);
                let main_w = sf(74.0);
                let cur_key = PAGES.iter().find(|(_, id)| *id == NOTCH.tab.get()).map(|(k, _)| *k).unwrap_or("home");
                let main_name = crate::prefs::NOTCH_MAIN_PAGE.borrow().clone();
                let is_main = main_name.eq_ignore_ascii_case(cur_key) || (main_name.is_empty() && cur_key == "home");
                nt_button(ix1 - ren_w, r3_t, ix1, r3_b, "Rename", NI_EDIT_RENAME, false);
                nt_button(ix1 - ren_w - sf(6.0) - main_w, r3_t, ix1 - ren_w - sf(6.0), r3_b, if is_main { "Main \u{2605}" } else { "Set main" }, NI_EDIT_MAIN, is_main);
                let max_px = ix1 - ren_w - main_w - sf(14.0);
                let active_pages = crate::prefs::NOTCH_PAGES.borrow().clone();
                let mut px = ix0;
                const PLBL: [&str; 8] = ["Home", "Dl", "Shelf", "Timer", "Notes", "Notif", "Cal", "+ Custom"];
                for (pi, lbl) in PLBL.iter().enumerate() {
                    let on = active_pages.contains(&pi);
                    let txt = if pi == 7 && on { "Custom \u{2713}" } else { lbl };
                    let pw = measure_text(txt, TF_XS.borrow().as_ref()) + sf(14.0);
                    if px + pw > max_px {
                        break;
                    }
                    let id = if pi == 7 { NI_EDIT_CUSTOM_ADD } else { NI_EDIT_PAGE + pi as i32 };
                    nt_button(px, r3_t, px + pw, r3_b, txt, id, on);
                    px += pw + sf(4.0);
                }
            }
        }
        1 => {
            // Tab 1: Appearance — 2-Column Visual Studio matching contoh edit notch.jpeg
            let col_gap = sf(18.0);
            let col_w = (ix1 - ix0 - col_gap) * 0.5;
            let l0 = ix0;
            let l1 = l0 + col_w;
            let r0 = l1 + col_gap;
            let r1 = ix1;
            let div_x = l1 + col_gap * 0.5;
            fill_rr(div_x, body_t, div_x + sf(1.0), foot_t - sf(8.0), 0.0, p.line, 0.85);

            let mut ly = body_t;
            text("Shape", TF_XS.borrow().as_ref(), l0, ly, l1, ly + sf(15.0), p.sub, 1.0);
            ly += sf(18.0);
            let h = nt_shapes(l0, ly, l1, crate::prefs::NOTCH_SHAPE.get());
            ly += h + sf(9.0);

            // LEFT COLUMN: 2. Background Style segmented pill
            text("Background Style", TF_XS.borrow().as_ref(), l0, ly, l1, ly + sf(15.0), p.sub, 1.0);
            ly += sf(16.0);
            nt_choice(l0, ly, l1, ly + sf(25.0), &look::STYLE, crate::prefs::NOTCH_STYLE.get());
            ly += sf(33.0);

            // LEFT COLUMN: 3. Custom Background swatches + #RRGGBB hex box
            text("Custom Background", TF_XS.borrow().as_ref(), l0, ly, l1, ly + sf(15.0), p.sub, 1.0);
            ly += sf(16.0);
            let cur_c = crate::prefs::NOTCH_COLOR.get();
            nt_colors(l0, ly, l1 - sf(74.0), sf(20.0), &look::BACKS, cur_c, "");
            let hex_s = format!("#{:06X}", cur_c & 0x00FF_FFFF);
            bt_card(l1 - sf(68.0), ly, l1, ly + sf(20.0), sf(6.0), &p.chip, &p.line, 1.0);
            wf_text_c(&hex_s, TF_XS.borrow().as_ref(), l1 - sf(34.0), ly, ly + sf(20.0), &p.text);
            ly += sf(28.0);

            // LEFT COLUMN: 4. Custom Accent swatches
            text("Custom Accent", TF_XS.borrow().as_ref(), l0, ly, l1, ly + sf(15.0), p.sub, 1.0);
            ly += sf(16.0);
            nt_colors(l0, ly, l1, sf(18.0), &look::ACCENTS, crate::prefs::NOTCH_ACCENT.get(), "Auto");

            // RIGHT COLUMN: 5 Interactive Sliders + Border control
            let mut ry = body_t;
            for (n, now) in [
                (&look::OPACITY, crate::prefs::NOTCH_OPACITY.get()),
                (&look::CORNERS, crate::prefs::NOTCH_CORNERS.get()),
                (&look::PAD, crate::prefs::NOTCH_PAD.get()),
                (&look::GAP, crate::prefs::NOTCH_GAP.get()),
                (&look::SHADOW, crate::prefs::NOTCH_SHADOW.get()),
            ] {
                nt_slider(r0, ry, r1, n, now);
                ry += sf(31.0);
            }

            // Border selector cleanly at bottom-right
            if ry + sf(24.0) <= foot_t - sf(4.0) {
                nt_choice(r0, ry, r1, ry + sf(24.0), &look::BORDER, crate::prefs::NOTCH_BORDER.get());
            }
        }
        _ => {
            // Tab 2: Type & Motion
            let row = |name: &str, t: f32| text(name, TF_XS.borrow().as_ref(), ix0, t, ix0 + sf(86.0), t + sf(26.0), p.sub, 1.0);
            row("Animation", r1_t);
            nt_choice(ix0 + sf(90.0), r1_t, ix0 + sf(346.0), r1_b, &look::MOTION, crate::prefs::NOTCH_ANIM.get());
            row("Icon size", r2_t);
            nt_choice(ix0 + sf(90.0), r2_t, ix0 + sf(346.0), r2_b, &look::ICONS, crate::prefs::NOTCH_ICON_STYLE.get());
            nt_slider(ix0, r3_t, ix0 + sf(346.0), &look::TEXT, crate::prefs::NOTCH_FONT_SCALE.get());
        }
    }

    // Footer bar: Reset | Hint | Done
    fill_rr(ix0, foot_t - sf(2.0), ix1, foot_t - sf(1.0), 0.0, p.line, 1.0);
    let fb_t = foot_t + sf(4.0);
    let fb_b = b - sf(8.0);
    let rst_w = sf(66.0);
    let done_w = sf(74.0);
    nt_button(ix0, fb_t, ix0 + rst_w, fb_b, "Reset", NI_EDIT_RESET, false);
    nt_button(ix1 - done_w, fb_t, ix1, fb_b, "Done", NI_EDIT_DONE, true);
    wf_text_c(
        "Drag tabs or Home cards above to reorder  \u{00B7}  Esc to exit",
        TF_XS.borrow().as_ref(),
        (ix0 + rst_w + ix1 - done_w) * 0.5,
        fb_t,
        fb_b,
        &p.sub,
    );
}

/// The strip above a card while arranging.
pub(super) fn nt_draw_lane(card: usize, l: f32, t: f32, r: f32, can_hide: bool) {
    let p = *PALETTE.borrow();
    let cy = t + sf(NT_EDIT_LANE) * 0.5;
    for i in 0..6 {
        let x = l + sf(12.0) + (i % 3) as f32 * sf(3.5);
        let y = cy - sf(2.6) + (i / 3) as f32 * sf(3.5);
        fill_rr(x, y, x + sf(1.8), y + sf(1.8), sf(0.9), p.sub, 0.85);
    }
    if can_hide {
        nt_draw_off(r - sf(15.0), cy, NI_EDIT_HIDE_CARD + card as i32);
    }
}

/// A small button that puts something away.
fn nt_draw_off(cx: f32, cy: f32, id: i32) {
    let p = *PALETTE.borrow();
    let r = sf(9.0);
    bt_card(cx - r, cy - r, cx + r, cy + r, r, &p.panel, &p.line, 1.0);
    nt_hover(cx - r, cy - r, cx + r, cy + r, r, id);
    wf_text_c("\u{00D7}", TF_XS.borrow().as_ref(), cx, cy - r, cy + r, &p.text);
}

/// The line for a quick note while arranging: in a dashed frame, to put away or to bring back.
pub(super) fn nt_draw_note_edit(l: f32, t: f32, r: f32, b: f32) {
    let p = *PALETTE.borrow();
    let on = crate::prefs::NOTCH_NOTE_ROW.get();
    let cy = (t + b) * 0.5;
    dashed_rr(l, t, r, b, sf(12.0), if on { p.accent_line } else { p.line }, 1.2);
    glyph(if on { 0xE70F } else { 0xE710 }, TF_GLYPH_SM.borrow().as_ref(), l + sf(18.0), cy, sf(8.0), p.sub, 1.0);
    text("Quick note", TF_S.borrow().as_ref(), l + sf(34.0), t, r - sf(40.0), b, if on { p.text } else { p.sub }, 1.0);
    if on {
        nt_draw_off(r - sf(18.0), cy, NI_EDIT_NOTE);
    } else {
        nt_hover(l, t, r, b, sf(12.0), NI_EDIT_NOTE);
    }
}

/// Right mouse button on a page or a card: move it, or put it away. true = there was one.
pub(super) fn nt_arrange_menu(hit: i32, x: i32) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{AppendMenuW, CreatePopupMenu, DestroyMenu, TrackPopupMenu, MF_GRAYED, MF_SEPARATOR, MF_STRING, TPM_RETURNCMD, TPM_RIGHTBUTTON};
    if NT_STATE.get() != NT_OPEN || NOTCH.settings_open.get() {
        return false;
    }
    let page = (NI_TAB..NI_TAB + 8).contains(&hit).then(|| PAGES.iter().position(|p| p.1 == hit - NI_TAB)).flatten();
    let lx = nt_local(x as f32);
    let card = || (NOTCH.tab.get() == NTT_HOME).then(|| NOTCH.columns.borrow().iter().find(|(_, (l, r))| lx >= *l && lx < *r).map(|c| c.0)).flatten();
    let (is_page, what) = match page {
        Some(p) => (true, p),
        None => match card() {
            Some(c) => (false, c),
            None => return false,
        },
    };
    let mut v = if is_page { crate::prefs::NOTCH_PAGES.borrow().clone() } else { nt_cards() };
    let Some(at) = v.iter().position(|i| *i == what) else { return false };
    let mut pt = POINT::default();
    // SAFETY: a menu of our own that is taken away again; the notch stays the window in front.
    let cmd = unsafe {
        let _ = GetCursorPos(&mut pt);
        let Ok(m) = CreatePopupMenu() else { return false };
        crate::app_frame::menu_theme(!LIGHT.get());
        let add = |id: usize, t: &str, can: bool| {
            let w = crate::wide::to_wide_z(&crate::lang::tr(t));
            let _ = AppendMenuW(m, if can { MF_STRING } else { MF_STRING | MF_GRAYED }, id, windows::core::PCWSTR(w.as_ptr()));
        };
        add(1, "Move to the left", at > 0);
        add(2, "Move to the right", at + 1 < v.len());
        add(3, if is_page { "Hide this page" } else { "Hide this card" }, v.len() > 1);
        let _ = AppendMenuW(m, MF_SEPARATOR, 0, windows::core::PCWSTR::null());
        add(5, "Edit Notch", true);
        add(4, "Choose what is shown", true);
        let cmd = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON, pt.x, pt.y, Some(0), NT_WND.get(), None).0;
        let _ = DestroyMenu(m);
        cmd
    };
    let (order, first) = if is_page { ("notchpages", "npage_") } else { ("notchcards", "ncard_") };
    let name = |i: usize| if is_page { PAGES[i].0 } else { CARDS[i].0 };
    match cmd {
        1 | 2 => {
            v.swap(at, if cmd == 1 { at - 1 } else { at + 1 });
            let all: Vec<&str> = v.iter().map(|i| name(*i)).collect();
            let _ = ini_write("shell", order, &all.join(","));
        }
        3 => {
            let _ = ini_write("shell", &format!("{first}{}", name(what)), "0");
        }
        4 => {
            nt_close(false);
            crate::hooks::open_aether_settings(Some("--page=notch"));
            return true;
        }
        5 => {
            NOTCH.settings_open.set(false);
            NOTCH.edit.on.set(true);
            nt_refit();
            nt_inval();
            return true;
        }
        _ => return true,
    }
    pages_load();
    let pages = nt_pages();
    if cmd == 3 && is_page && NOTCH.tab.get() == PAGES[what].1 {
        NOTCH.tab.set(pages[0]);
    }
    nt_refit();
    nt_inval();
    true
}

/// Open the Notch directly in inline Edit Mode (no desktop zoom-out; triggered from Settings or shortcut).
pub fn notch_enter_edit() {
    if NOTCH_ON.get() && !nt_alive() {
        notch_create();
    }
    if !nt_alive() || !NOTCH.shown.get() {
        return;
    }
    NOTCH.settings_open.set(false);
    NOTCH.edit.on.set(true);
    nt_open(nt_main_tab());
    nt_refit();
    nt_inval();
}

/// A click while arranging. False: it was something else.
pub(super) fn act(id: i32) -> bool {
    if id == NI_EDIT || id == NI_EDIT_DONE {
        let on = if id == NI_EDIT_DONE { false } else { !NOTCH.edit.on.get() };
        NOTCH.edit.on.set(on);
        if on {
            NOTCH.settings_open.set(false);
        } else {
            NOTCH.edit.rename.set(-1);
            NOTCH.edit.drag_kind.set(0);
            NOTCH.edit.dragging.set(false);
        }
        nt_refit();
        nt_inval();
        return true;
    }
    if id == NI_EDIT_RESET {
        for (k, v) in [
            ("notchsize", "90"),
            ("notchwidth", "100"),
            ("notchheight", "100"),
            ("notchgap", "10"),
            ("notchpad", "12"),
            ("notchalign", "0"),
            ("notchmain", "home"),
            ("notchpages", "home,downloads,shelf,timer,notes,notifications,calendar"),
            ("notchcards", "clock,media,timer,system"),
            ("notchcustom_cards", "clock,system"),
            ("notchpage_names", ""),
            ("npage_home", "1"),
            ("npage_downloads", "1"),
            ("npage_shelf", "1"),
            ("npage_timer", "1"),
            ("npage_notes", "1"),
            ("npage_notifications", "1"),
            ("npage_calendar", "1"),
            ("npage_custom", "0"),
            ("ncard_clock", "1"),
            ("ncard_media", "1"),
            ("ncard_timer", "1"),
            ("ncard_system", "1"),
        ] {
            let _ = ini_write("shell", k, v);
        }
        crate::prefs::NOTCH_SIZE.set(90);
        crate::prefs::NOTCH_WIDTH.set(100);
        crate::prefs::NOTCH_HEIGHT.set(100);
        crate::prefs::NOTCH_GAP.set(10);
        crate::prefs::NOTCH_PAD.set(12);
        crate::prefs::NOTCH_ALIGN.set(0);
        *crate::prefs::NOTCH_MAIN_PAGE.borrow_mut() = "home".into();
        crate::prefs::NOTCH_PAGE_NAMES.borrow_mut().clear();
        pages_load();
        NOTCH.tab.set(NTT_HOME);
        NOTCH.edit.rename.set(-1);
        nt_refit();
        nt_inval();
        return true;
    }
    if (NI_EDIT_TAB..NI_EDIT_TAB + 3).contains(&id) {
        NOTCH.edit.tab.set(id - NI_EDIT_TAB);
        nt_inval();
        return true;
    }
    if id == NI_EDIT_ALL_SET {
        nt_close(false);
        crate::hooks::open_aether_settings(Some("--page=notch"));
        return true;
    }
    if id == NI_EDIT_MAIN {
        if NOTCH.edit.rename.get() >= 0 {
            NOTCH.edit.rename.set(-1);
            nt_inval();
            return true;
        }
        if let Some((key, _)) = PAGES.iter().find(|(_, tid)| *tid == NOTCH.tab.get()) {
            *crate::prefs::NOTCH_MAIN_PAGE.borrow_mut() = (*key).to_string();
            let _ = ini_write("shell", "notchmain", key);
        }
        nt_inval();
        return true;
    }
    if id == NI_EDIT_RENAME {
        if NOTCH.edit.rename.get() >= 0 {
            let pidx = NOTCH.edit.rename.get() as usize;
            let txt = NOTCH.edit.rename_text.borrow().trim().replace(['|', '='], " ");
            if pidx < PAGES.len() {
                let key = PAGES[pidx].0.to_string();
                let mut names = crate::prefs::NOTCH_PAGE_NAMES.borrow_mut();
                if txt.is_empty() {
                    names.remove(&key);
                } else {
                    names.insert(key, txt);
                }
                let ser = names.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("|");
                let _ = ini_write("shell", "notchpage_names", &ser);
            }
            NOTCH.edit.rename.set(-1);
        } else if let Some(pidx) = PAGES.iter().position(|(_, tid)| *tid == NOTCH.tab.get()) {
            let cur = crate::prefs::NOTCH_PAGE_NAMES
                .borrow()
                .get(PAGES[pidx].0)
                .cloned()
                .unwrap_or_default();
            *NOTCH.edit.rename_text.borrow_mut() = cur;
            NOTCH.edit.rename.set(pidx as i32);
        }
        nt_inval();
        return true;
    }
    if id == NI_EDIT_CUSTOM_ADD || (NI_EDIT_PAGE..NI_EDIT_PAGE + 8).contains(&id) {
        let pidx = if id == NI_EDIT_CUSTOM_ADD { 7 } else { (id - NI_EDIT_PAGE) as usize };
        if pidx < PAGES.len() {
            let active = crate::prefs::NOTCH_PAGES.borrow().clone();
            let is_on = active.contains(&pidx);
            if !is_on || active.len() > 1 {
                let next_on = !is_on;
                let _ = ini_write("shell", &format!("npage_{}", PAGES[pidx].0), if next_on { "1" } else { "0" });
                pages_load();
                if next_on && pidx == 7 {
                    NOTCH.tab.set(NTT_CUSTOM);
                } else if !next_on && NOTCH.tab.get() == PAGES[pidx].1 {
                    NOTCH.tab.set(nt_main_tab());
                }
                nt_refit();
            }
        }
        nt_inval();
        return true;
    }
    if id == NI_EDIT_NOTE {
        let on = !crate::prefs::NOTCH_NOTE_ROW.get();
        crate::prefs::NOTCH_NOTE_ROW.set(on);
        let _ = ini_write("shell", "notchnote", if on { "1" } else { "0" });
        nt_inval();
        return true;
    }
    if (NI_EDIT_CARD..NI_EDIT_CARD + 4).contains(&id) || (NI_EDIT_HIDE_CARD..NI_EDIT_HIDE_CARD + 4).contains(&id) {
        let hide_only = id >= NI_EDIT_HIDE_CARD;
        let ci = (if hide_only { id - NI_EDIT_HIDE_CARD } else { id - NI_EDIT_CARD }) as usize;
        if ci < CARDS.len() {
            if NOTCH.tab.get() == NTT_CUSTOM && !hide_only {
                let mut cc = crate::prefs::NOTCH_CUSTOM_CARDS.borrow().clone();
                if let Some(pos) = cc.iter().position(|&x| x == ci) {
                    if cc.len() > 1 {
                        cc.remove(pos);
                    }
                } else {
                    cc.push(ci);
                }
                let s = cc.iter().map(|&i| CARDS[i].0).collect::<Vec<_>>().join(",");
                let _ = ini_write("shell", "notchcustom_cards", &s);
                *crate::prefs::NOTCH_CUSTOM_CARDS.borrow_mut() = cc;
            } else {
                let active = nt_cards();
                let is_on = active.contains(&ci);
                let next_on = if hide_only { false } else { !is_on };
                if next_on || active.len() > 1 {
                    let _ = ini_write("shell", &format!("ncard_{}", CARDS[ci].0), if next_on { "1" } else { "0" });
                    pages_load();
                }
            }
            nt_refit();
        }
        nt_inval();
        return true;
    }
    false
}

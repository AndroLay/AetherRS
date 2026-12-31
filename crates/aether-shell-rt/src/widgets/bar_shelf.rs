//! The page of the shelf with the parts of the taskbar and its settings.

use crate::bar_fields::Look;
use crate::bar::{MODE_CLASSIC, MODE_SEGMENTED, MODE_SPLIT};
use crate::bar_plan::{self, Part, Setup};
use crate::battery::HAS_BAT;
use crate::clock::{DATE_SHORT, TIME};
use crate::drawing::{BR, TF_GLYPH, TF_GLYPH_SM, TF_SS, TF_XS, fill_rr, glyph, rf, rgba, set_color, text};
use crate::prefs::{BAR2, MODE};
use crate::prelude::*;
use crate::session::USB_COUNT;
use crate::theme::{LIGHT, Palette};
use crate::win::sf;
use super::backdrop::wg_rrect;
use super::bar::{bar_here, bar_widget_draw};
use super::bar_edit::{bar_fits, bar_note, bar_remove, bar_setup, bar_use};
use super::calls::{app_bar_set_pos, bar_on, bar_part, bar_side, draw_net, draw_task_view, second_edge};
use super::history::wg_remember;
use super::kit::{Al, GREEN, ORANGE, REG, SEMI, col, disc, fade, wf};
use super::nodes::in_rf;
use super::shelf_draw::on_accent;
use super::shelf_layout::{SH_ART, SH_GAP, gallery_view};
use super::state::WG;

/// Its section on the shelf.
pub(super) const SEC_BAR: usize = 2;
const BAR_PANEL: f32 = 900.0;
pub(super) const BAR_ROWS: usize = 10;
const BAR_CARD: f32 = 96.0;
pub(super) const T_BAR_STEP: i32 = 400;
pub(super) const T_BAR_END: i32 = T_BAR_STEP + 2 * BAR_ROWS as i32;

/// Add a part, or take it off when it is there already.
pub(super) fn bar_card_click(p: Part) {
    let mut b = bar_setup();
    if !p.spacer() && b.on & p.bit() != 0 {
        if let Some(at) = b.order.iter().position(|o| *o == p) {
            bar_remove(at);
        }
        return;
    }
    if p.spacer() {
        if !bar_plan::room_for_spacer(&b.order) {
            return bar_note("There are enough spaces and lines already");
        }
        // Right after the apps: the place where one is missed most often.
        let at = b.order.iter().position(|o| *o == Part::Apps).map_or(0, |a| a + 1);
        b.order.insert(at, p);
    }
    b.on |= p.bit();
    let was = bar_setup();
    wg_remember();
    bar_use(&b);
    if !bar_fits() {
        bar_use(&was);
        return bar_note("No room left on the taskbar");
    }
    bar_note(match p {
        Part::Battery if !HAS_BAT.get() => "Added. It appears when the PC has a battery",
        Part::Usb if USB_COUNT.get() <= 0 => "Added. It appears when a USB drive is connected",
        Part::Printer => "Added. It appears while something is printed",
        Part::Keyboard if !crate::hooks::kbd_shown() => "Added. It appears when there is more than one keyboard language",
        Part::Desks if bar_part(p, false).is_none() => "Added. It appears when AetherRS is the desktop",
        Part::Music | Part::Event => "Added. It is hidden while there is nothing to show",
        _ => "Added. Drag it on the taskbar to move it",
    });
}

/// Parts on the shelf that fit what is typed.
pub(super) fn bar_cards() -> Vec<Part> {
    const ALL: [Part; 23] = [
        Part::Title, Part::Gap, Part::Line, Part::Music, Part::Event, Part::Timer, Part::Speed, Part::Stat, Part::Weather, Part::Bin, Part::Desktop, Part::Desks, Part::Search, Part::Tasks,
        Part::Hidden, Part::Net, Part::Sound, Part::Battery, Part::Usb, Part::Printer, Part::Keyboard, Part::Bell, Part::Clock,
    ];
    let find = WG.shelf.find.borrow().trim().to_lowercase();
    ALL.into_iter()
        .filter(|p| *p != Part::Title || MODE.get() == MODE_SPLIT)
        .filter(|p| {
            let t = p.info().title;
            find.is_empty() || t.to_lowercase().contains(&find) || crate::lang::tr(t).to_lowercase().contains(&find)
        })
        .collect()
}

/// The panel with size and shape, the cards, and how far the row can be scrolled.
pub(super) fn bar_shelf_layout(fw: f32) -> (Option<D2D_RECT_F>, Vec<D2D_RECT_F>, f32) {
    let v = gallery_view(fw);
    let (x0, top) = (v.left - WG.shelf.scroll.get().0, v.top + sf(8.0));
    let mut x = x0;
    // Somebody who searches wants the parts.
    let panel = WG.shelf.find.borrow().is_empty().then(|| rf(x, top, x + sf(BAR_PANEL), top + sf(126.0)));
    if panel.is_some() {
        x += sf(BAR_PANEL + SH_GAP);
    }
    let rects: Vec<D2D_RECT_F> = bar_cards()
        .iter()
        .map(|_| {
            let r = rf(x, top, x + sf(BAR_CARD), top + sf(SH_ART));
            x += sf(BAR_CARD + SH_GAP);
            r
        })
        .collect();
    let all = x - sf(SH_GAP) - x0;
    (panel, rects, (all - (v.right - v.left)).max(0.0))
}

/// The edge that can be chosen: that of the taskbar, or of the dock below an upper bar.
fn edge_shown(b: &Setup) -> usize {
    match (b.mode, b.looks.get(Look::DockSide)) {
        (MODE_SPLIT, 0) => 0,
        (MODE_SPLIT, side) => side.clamp(1, 2) as usize + 1,
        _ => b.edge.clamp(0, 3) as usize,
    }
}

/// Rows of the panel: name and value. The value is empty when it makes no difference in this style.
fn bar_rows() -> [(&'static str, String); BAR_ROWS] {
    let b = bar_setup();
    let classic = b.mode == MODE_CLASSIC;
    let own = |n: i32| crate::lang::keep(&format!("{n}%")).to_string();
    [
        ("Style", ["Segmented", "Dock", "Classic", "Top bar and dock"][b.mode.clamp(0, 3) as usize].into()),
        ("Edge", ["Bottom", "Top", "Left", "Right"][edge_shown(&b)].into()),
        ("Side", match (if classic { b.icons_left as i32 } else { b.align }, bar_side() != 0) {
            (1, false) => "Left",
            (1, true) => "Top",
            (2, false) => "Right",
            (2, true) => "Bottom",
            _ => "Middle",
        }
        .into()),
        ("Thickness", own(b.size)),
        ("Length", if classic { String::new() } else if b.len == 0 { "As needed".into() } else { own(b.len) }),
        ("Second taskbar", match second_edge() {
            Some(e) => ["Bottom", "Top", "Left", "Right"][e.clamp(0, 3) as usize],
            None => "Off",
        }
        .into()),
        ("Corners", if classic { String::new() } else if b.round == 0 { "Square".into() } else { own(b.round) }),
        ("Hide", ["Never", "Always", "When covered"][b.hide.clamp(0, 2) as usize].into()),
        ("Magnification", ["Off", "Subtle", "Wave"][b.zoom.clamp(0, 2) as usize].into()),
        // The last place: what matters most in this style.
        match b.mode {
            MODE_SPLIT => ("Top bar", own(b.top)),
            MODE_SEGMENTED => ("Between groups", crate::lang::keep(&b.spread.0.to_string()).to_string()),
            _ => ("Space", crate::lang::keep(&b.spread.1.to_string()).to_string()),
        },
    ]
}

/// What the thing under the mouse does, in place of the general hint.
pub(super) fn bar_help(hov: i32) -> Option<&'static str> {
    if (T_BAR_STEP..T_BAR_END).contains(&hov) {
        return [
            "The shape: groups, a dock, a full bar, or a bar above and a dock below",
            "Which edge of the screen the taskbar is on",
            "Where the taskbar or its icons stand along the edge",
            "Thicker also makes the icons larger",
            "How much of the edge the taskbar fills",
            "One more taskbar on another edge, for the things you drag there",
            "From square to fully round",
            "It comes back when the mouse touches the edge",
            "Height of the bar at the top",
        ]
        .get((hov - T_BAR_STEP) as usize / 2)
        .copied();
    }
    let p = *bar_cards().get(usize::try_from(hov).ok()?)?;
    Some(if p.spacer() {
        "Click to add one, or drag it between two things"
    } else if bar_setup().on & p.bit() != 0 {
        "It is on the taskbar. Click to take it off"
    } else {
        "Click to add it, or drag it where you want it"
    })
}

/// Row `i` of the panel: the whole row, and its two arrows.
pub(super) fn bar_row_rect(panel: &D2D_RECT_F, i: usize) -> (D2D_RECT_F, [D2D_RECT_F; 2]) {
    let wide = (panel.right - panel.left) / BAR_ROWS.div_ceil(3) as f32;
    let l = panel.left + (i / 3) as f32 * wide + sf(14.0);
    let r = l + wide - sf(28.0);
    let t = panel.top + sf(9.0) + (i % 3) as f32 * sf(36.0);
    let (b, w) = (t + sf(32.0), sf(26.0));
    let x = l + (r - l) * 0.40;
    (rf(l, t, r, b), [rf(x, t + sf(3.0), x + w, b - sf(3.0)), rf(r - w, t + sf(3.0), r, b - sf(3.0))])
}

pub(super) fn bar_shelf_hit(fw: f32, x: i32, y: i32) -> i32 {
    let (panel, cards, _) = bar_shelf_layout(fw);
    if let Some(p) = panel.filter(|p| in_rf(p, x, y)) {
        for i in 0..BAR_ROWS {
            if let Some(k) = bar_row_rect(&p, i).1.iter().position(|r| in_rf(r, x, y)) {
                return T_BAR_STEP + (i * 2 + k) as i32;
            }
        }
        return -1;
    }
    cards.iter().position(|r| in_rf(&rf(r.left, r.top, r.right, r.bottom + sf(40.0)), x, y)).map_or(-1, |i| i as i32)
}

/// One of the arrows was clicked.
pub(super) fn bar_step(hit: i32) {
    let was = bar_setup();
    let mut b = was.clone();
    let d = if (hit - T_BAR_STEP) % 2 == 0 { -1 } else { 1 };
    match (hit - T_BAR_STEP) / 2 {
        0 => b.mode = (b.mode + d).rem_euclid(4),
        // Around the screen: bottom, left, top, right.
        1 if b.mode == MODE_SPLIT => {
            // Around the screen without the top: left, bottom, right.
            let at = [1, 0, 2][b.looks.get(Look::DockSide).clamp(0, 2) as usize];
            b.looks.set(Look::DockSide, [1, 0, 2][(at + d).rem_euclid(3) as usize]);
        }
        1 => {
            const ROUND: [i32; 4] = [0, 2, 1, 3];
            let at = ROUND.iter().position(|e| *e == b.edge).unwrap_or(0) as i32;
            b.edge = ROUND[(at + d).rem_euclid(4) as usize];
        }
        2 if b.mode == MODE_CLASSIC => b.icons_left = !b.icons_left,
        // On the screen from left to right: left, middle, right.
        2 => b.align = [1, 0, 2][([1, 0, 2][b.align.clamp(0, 2) as usize] + d).clamp(0, 2) as usize],
        3 => b.size = (b.size + d * 10).clamp(bar_plan::SIZES.0, bar_plan::SIZES.1),
        // From "as needed" straight to a length that is longer than most taskbars.
        4 if b.mode != MODE_CLASSIC => {
            b.len = match (b.len, d) {
                (0, 1) => 50,
                (50, -1) | (0, _) => 0,
                (n, _) => (n + d * 10).clamp(50, 100),
            }
        }
        5 => {
            // Off, then every edge the first taskbar leaves free. `bar2` counts top, left, right, bottom.
            let main = [4, 1, 2, 3][edge_shown(&b)];
            let taken = [main, if b.mode == MODE_SPLIT { 1 } else { main }];
            let free: Vec<i32> = [0, 1, 2, 4, 3].into_iter().filter(|e| !taken.contains(e)).collect();
            let now = second_edge().map_or(0, |e| [4, 1, 2, 3][e.clamp(0, 3) as usize]);
            let at = free.iter().position(|e| *e == now).unwrap_or(0) as i32;
            b.second = free[(at + d).rem_euclid(free.len() as i32) as usize];
        }
        6 if b.mode != MODE_CLASSIC => b.round = ((b.round + d * 10).div_euclid(10) * 10).clamp(0, 100),
        7 => b.hide = (b.hide + d).rem_euclid(3),
        8 => b.zoom = (b.zoom + d).rem_euclid(3),
        9 if b.mode == MODE_SEGMENTED => b.spread.0 = (b.spread.0 + d * 4).clamp(0, bar_plan::SPACES.0),
        9 if b.mode != MODE_SPLIT => b.spread.1 = (b.spread.1 + d * 2).clamp(0, bar_plan::SPACES.1),
        9 if b.mode == MODE_SPLIT => b.top = (b.top + d * 10).clamp(bar_plan::SIZES.0, bar_plan::SIZES.1),
        _ => return,
    }
    if b == was {
        return;
    }
    wg_remember();
    bar_use(&b);
    // Thicker also means wider, and a screen is less high than wide.
    if b.second != was.second && b.second != 0 && !bar_on_second(&b.order) {
        return bar_note("Drag something onto it. Empty it is not shown later");
    }
    if (b.size > was.size || b.spread > was.spread || b.edge >= 2 && b.edge != was.edge) && !bar_fits() {
        bar_use(&was);
        WG.history.borrow_mut().forget();
        return bar_note("No room left on the taskbar");
    }
    bar_note("");
}

fn bar_on_second(order: &[Part]) -> bool {
    order.iter().skip_while(|p| **p != Part::Second).any(|p| *p != Part::Second && !p.spacer() && bar_on(*p))
}

pub(super) fn bar_reset() {
    // The kind of taskbar and its edge stay: they say where it is, not how it was changed.
    let now = bar_setup();
    let mut b = Setup { mode: now.mode, edge: now.edge, ..Setup::usual() };
    b.looks.set(Look::DockSide, now.looks.get(Look::DockSide));
    if b == bar_setup() {
        return;
    }
    wg_remember();
    bar_use(&b);
    bar_note("The taskbar is as it was at first. Undo brings yours back");
}

/// A small screen that shows what the choice in row `i` does.
fn bar_sketch(x: f32, y: f32, i: usize, pal: &Palette) {
    let b = bar_setup();
    let (w, h, bar) = (sf(38.0), sf(24.0), sf(4.0));
    let box_ = |l: f32, t: f32, r: f32, bt: f32, c: D2D1_COLOR_F, a: f32| fill_rr(x + l, y + t, x + r, y + bt, sf(1.5), c, a);
    box_(0.0, 0.0, w, h, pal.chip_hover, 1.0);
    let gap = if b.mode == MODE_CLASSIC { 0.0 } else { sf(2.0) };
    // A piece of taskbar at an edge, from `f` to `t` of its length.
    let at = |edge: i32, f: f32, t: f32, a: f32| match edge {
        1 => box_(w * f, gap, w * t, gap + bar, pal.accent, a),
        2 => box_(gap, h * f, gap + bar, h * t, pal.accent, a),
        3 => box_(w - gap - bar, h * f, w - gap, h * t, pal.accent, a),
        _ => box_(w * f, h - gap - bar, w * t, h - gap, pal.accent, a),
    };
    let (f, t) = match (b.mode, b.align) {
        (MODE_CLASSIC, _) => (0.0, 1.0),
        (_, 1) => (0.06, 0.6),
        (_, 2) => (0.4, 0.94),
        _ => (0.2, 0.8),
    };
    let split = b.mode == MODE_SPLIT;
    let edge = edge_shown(&b) as i32;
    let main = |a: f32| {
        if split {
            box_(0.0, 0.0, w, bar * 0.8, pal.accent, a);
        }
        if b.mode == MODE_SEGMENTED && i == 0 {
            at(edge, 0.05, 0.25, a);
            at(edge, 0.32, 0.68, a);
            at(edge, 0.75, 0.95, a);
        } else {
            at(edge, f, t, a);
        }
    };
    match i {
        5 => {
            main(0.35);
            if let Some(e) = second_edge() {
                at(e, 0.25, 0.75, 1.0);
            }
        }
        7 => {
            // Never: it stays below the window. Always: only its shadow. Covered: a window lies where it would be.
            let low = if b.hide == 2 { h - sf(1.0) } else { h - gap - bar - sf(2.0) };
            box_(sf(7.0), sf(6.0), w - sf(7.0), low, pal.sub, 0.55);
            main(if b.hide == 0 { 1.0 } else { 0.25 });
            if b.hide != 0 {
                glyph(0xE70D, TF_GLYPH_SM.borrow().as_ref(), x + w / 2.0, y + h - sf(4.0), sf(5.0), pal.text, 1.0);
            }
        }
        _ => main(1.0),
    }
}

/// Picture of a part for its card.
fn bar_part_picture(p: Part, x: f32, w: f32, h: f32, pal: &Palette) {
    let (cx, cy) = ((x + w / 2.0).round(), (h / 2.0).round());
    let mark = |g: u16| glyph(g, TF_GLYPH.borrow().as_ref(), cx, cy, sf(16.0), pal.glyph, 1.0);
    match p {
        Part::Gap => {
            fill_rr(cx - sf(16.0), cy - sf(11.0), cx + sf(16.0), cy + sf(11.0), sf(5.0), pal.accent_soft, 1.0);
        }
        Part::Line => fill_rr(cx, cy - sf(12.0), cx + 1.0, cy + sf(12.0), 0.0, pal.glyph, 0.8),
        Part::Search => mark(0xE721),
        Part::Tasks => draw_task_view(cx, cy, sf(19.0)),
        Part::Hidden => glyph(0xE70E, TF_GLYPH_SM.borrow().as_ref(), cx, cy, sf(12.0), pal.glyph, 1.0),
        Part::Net => draw_net(cx, cy),
        Part::Sound => mark(0xE767),
        Part::Battery => mark(0xE83F),
        Part::Usb => mark(0xE88E),
        Part::Printer => mark(0xE749),
        Part::Keyboard => mark(0xE765),
        Part::Bell => mark(0xEA8F),
        Part::Clock => {
            text(&TIME.borrow(), TF_SS.borrow().as_ref(), x + sf(12.0), cy - sf(17.0), x + w, cy + sf(1.0), pal.text, 1.0);
            text(&DATE_SHORT.borrow(), TF_XS.borrow().as_ref(), x + sf(12.0), cy, x + w, cy + sf(17.0), pal.sub, 1.0);
        }
        _ => {
            if let Some((ty, pw)) = bar_part(p, false) {
                let pw = pw.min(w - sf(4.0));
                // Only a mark: it stands in the middle.
                let shift = if matches!(p, Part::Bin | Part::Desktop | Part::Desks) { 0.0 } else { sf(2.0) };
                bar_widget_draw(ty, x + (w - pw) / 2.0 - shift, pw, h);
            }
        }
    }
}

/// The section "Taskbar" of the shelf.
pub(super) fn bar_shelf_draw(rt: &ID2D1DCRenderTarget, fw: f32, hov: i32, pal: &Palette) {
    let t = |s: &str, dip: f32, wt: i32, al: Al, r: D2D_RECT_F, c: D2D1_COLOR_F| {
        text(s, wf(dip, wt, al).as_ref(), r.left, r.top, r.right, r.bottom, c, 1.0);
    };
    let (panel, rects, _) = bar_shelf_layout(fw);
    let v = gallery_view(fw);
    let card = if LIGHT.get() { rgba(255, 255, 255, 1.0) } else { rgba(40, 42, 50, 1.0) };
    if let Some(p) = panel.filter(|p| p.right > v.left) {
        fill_rr(p.left, p.top, p.right, p.bottom, sf(14.0), card, 1.0);
        for (i, (name, value)) in bar_rows().iter().enumerate() {
            let (row, arrows) = bar_row_rect(&p, i);
            let off = value.is_empty();
            t(name, 12.0, REG, Al::L, rf(row.left, row.top, arrows[0].left - sf(4.0), row.bottom), fade(pal.text, if off { 0.4 } else { 1.0 }));
            for (k, a) in arrows.iter().enumerate() {
                let hot = hov == T_BAR_STEP + (i * 2 + k) as i32 && !off;
                fill_rr(a.left, a.top, a.right, a.bottom, sf(7.0), if hot { pal.chip_hover } else { pal.chip }, if off { 0.4 } else { 1.0 });
                // Numbers get less and more, words get the one before and after.
                let g = match (matches!(i, 3 | 4 | 6 | 8), k) { (true, 0) => 0xE738u16, (true, _) => 0xE710, (false, 0) => 0xE76B, _ => 0xE76C };
                glyph(g, TF_GLYPH_SM.borrow().as_ref(), (a.left + a.right) / 2.0, (a.top + a.bottom) / 2.0, sf(7.0), fade(pal.text, if off { 0.35 } else { 1.0 }), 1.0);
            }
            let mut mid = rf(arrows[0].right + sf(2.0), row.top, arrows[1].left - sf(2.0), row.bottom);
            if matches!(i, 0 | 1 | 2 | 5 | 7) && !off {
                bar_sketch(mid.left + sf(5.0), (row.top + row.bottom) / 2.0 - sf(12.0), i, pal);
                mid.left += sf(44.0);
            }
            t(if off { "\u{2013}" } else { value }, 11.5, SEMI, Al::C, mid, if off { fade(pal.text, 0.4) } else { pal.text });
        }
    }
    let on = bar_setup().on;
    let id = windows_numerics::Matrix3x2 { M11: 1.0, M12: 0.0, M21: 0.0, M22: 1.0, M31: 0.0, M32: 0.0 };
    let dragging = WG.bar.drag.borrow().is_some();
    for (i, (p, r)) in bar_cards().into_iter().zip(&rects).enumerate() {
        if r.right < v.left - sf(8.0) || r.left > v.right + sf(8.0) {
            continue;
        }
        let there = !p.spacer() && on & p.bit() != 0;
        let hot = hov == i as i32 && !dragging;
        fill_rr(r.left, r.top, r.right, r.bottom, sf(14.0), card, 1.0);
        if let Some(br) = BR.borrow().as_ref() {
            let (line, th) = if there { (pal.accent, sf(2.0)) } else { (if hot { pal.accent_line } else { pal.line }, 1.0) };
            set_color(line, 1.0);
            let q = th / 2.0;
            unsafe { rt.DrawRoundedRectangle(&wg_rrect(r.left + q, r.top + q, r.right - q, r.bottom - q, sf(14.0) - q), br, th, None::<&ID2D1StrokeStyle>) };
        }
        unsafe { rt.SetTransform(&windows_numerics::Matrix3x2 { M32: r.top, ..id }) };
        bar_part_picture(p, r.left, r.right - r.left, r.bottom - r.top, pal);
        unsafe { rt.SetTransform(&id) };
        if there || hot {
            let (bx, by) = (r.right - sf(5.0), r.top + sf(5.0));
            let (g, fill) = match (there, hot) {
                (true, true) => (0xE711u16, col(ORANGE)),
                (true, false) => (0xE73E, pal.accent),
                _ => (0xE710, col(GREEN)),
            };
            disc(bx, by, sf(10.0), fill);
            glyph(g, TF_GLYPH_SM.borrow().as_ref(), bx, by, sf(7.0), if there && !hot { on_accent(fill) } else { col(0xFFFFFF) }, 1.0);
        }
        t(p.info().title, 11.0, SEMI, Al::C, rf(r.left - sf(6.0), r.bottom + sf(5.0), r.right + sf(6.0), r.bottom + sf(22.0)), pal.text);
    }
}

/// An empty second taskbar is only there while arranging: the room for it comes and goes with edit mode.
pub(super) fn bar_room() {
    if bar_here() && BAR2.get() != 0 {
        app_bar_set_pos();
    }
}

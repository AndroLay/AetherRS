//! The panel below the notch while arranging: rows for its look, and Undo, Cancel and Reset for everything changed there.
//!
//! It is drawn into the window of the notch, but has a place of its own: always in the middle of the screen and always as
//! wide, whatever the notch does. The window reaches over both; what lies between them is empty, so clicks go through.

use aether_schema::notch_look as look;
use crate::drawing::{TF_BS, TF_SS, TF_XS, bt_card, fill_rr, measure_text, stroke_rr, text, wf_text_c};
use crate::lang::{keep, tr};
use crate::notch::state::{NTT_HOME, NT_OPEN};
use crate::prefs::{ini_delete, ini_store, ini_write};
use crate::prelude::*;
use crate::theme::PALETTE;
use crate::win::sf;
use super::choices::{flag_id, is_on, nt_choice, nt_colors, nt_slider};
use super::ids::{
    NI_EDIT_ALL_SET, NI_EDIT_CANCEL, NI_EDIT_CARD, NI_EDIT_DONE, NI_EDIT_FINE, NI_EDIT_MAIN, NI_EDIT_PAGE,
    NI_EDIT_PANEL, NI_EDIT_PRESET, NI_EDIT_RENAME, NI_EDIT_RESET, NI_EDIT_TAB, NI_EDIT_UNDO, NI_NOTHING, NTT_CUSTOM,
};
use super::open::nt_close;
use super::pages::{PAGES, nt_cards, nt_main_tab, nt_pages, nt_refit};
use super::parts::{nt_button, nt_chip, nt_hit, nt_inval};
use super::state::{NOTCH, NT_STATE};

const WIDTH: f32 = 660.0;
const PAD: f32 = 14.0;
/// Room between the notch and the panel, and between the panel and the lower edge of the screen.
const GAP: f32 = 12.0;
const BELOW: f32 = 8.0;
const HEAD: f32 = 52.0;
const FOOT: f32 = 46.0;
const ROW: f32 = 26.0;
const LABEL: f32 = 96.0;
/// The panel doesn't stand higher than below a notch of the usual height, so that it stays while the height is changed.
const USUAL: f32 = 310.0;
/// On a screen lower than this the rows stand closer, and the sliders take the place of the rows.
const LOW: f32 = 600.0;
const SHORT: f32 = 720.0;
/// Rows of each page, and the rows of sliders behind "Fine-tune".
const ROWS: [(i32, i32); 3] = [(7, 3), (4, 2), (3, 0)];
const TABS: [&str; 3] = ["Layout & Cards", "Appearance", "Type & Motion"];
/// So many steps back.
const MOST_STEPS: usize = 60;

/// What settings.ini says about each of `notch_look::KEYS`.
pub(super) type Kept = Vec<Option<String>>;

pub(super) fn open() -> bool {
    NT_STATE.get() == NT_OPEN && NOTCH.edit.on.get()
}

/// How high the screen is, in the measure of the design.
fn screen() -> f32 {
    let mon = crate::monitors::target_monitor().monitor;
    (mon.bottom - mon.top) as f32 / sf(1.0)
}

fn step() -> f32 {
    if screen() < LOW { 30.0 } else { 35.0 }
}

/// Only the sliders and the row with their button: there is no room for all.
fn only_fine() -> bool {
    NOTCH.edit.fine.get() && NOTCH.edit.tab.get() != 2 && screen() < SHORT
}

fn high() -> f32 {
    let (rows, fine) = ROWS[NOTCH.edit.tab.get().clamp(0, 2) as usize];
    let fine = if NOTCH.edit.fine.get() { fine } else { 0 };
    HEAD + (if only_fine() { 1 } else { rows } + fine) as f32 * step() + FOOT
}

/// What the notch has to leave free below itself.
pub(super) fn room() -> f32 {
    sf(GAP + high() + BELOW)
}

/// Where the panel stands on the screen `mon`, below a notch whose open place begins at `top` and ends at `bottom` (both from
/// the upper edge of the screen).
pub(super) fn place(mon: &RECT, top: f32, bottom: f32) -> D2D_RECT_F {
    let (mw, mh) = ((mon.right - mon.left) as f32, (mon.bottom - mon.top) as f32);
    let (w, h) = (sf(WIDTH).min(mw - sf(16.0)), sf(high()));
    let y = (bottom.max(top + sf(USUAL)) + sf(GAP)).min(mh - h - sf(BELOW)).max(0.0).round();
    let x = ((mw - w) * 0.5).round();
    D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + h }
}

// ---- drawing

/// Buttons in a line; when they are too wide together, all become narrower.
fn pills(l: f32, t: f32, r: f32, v: &[(String, i32, bool)]) {
    let gap = sf(5.0);
    let wide = |s: &str| measure_text(keep(s), TF_XS.borrow().as_ref()) + sf(18.0);
    let all: f32 = v.iter().map(|p| wide(&p.0)).sum();
    let k = ((r - l - gap * v.len().saturating_sub(1) as f32) / all.max(1.0)).min(1.0);
    let mut x = l;
    for (name, id, on) in v {
        let w = wide(name) * k;
        nt_chip(x, t, x + w, t + sf(ROW), keep(name), *id, *on);
        x += w + gap;
    }
}

/// `name` with a sign that says whether it is shown, so that this isn't only told by the color.
fn shown(name: &str, on: bool) -> String {
    format!("{} {}", if on { "\u{2713}" } else { "+" }, tr(name))
}

fn label(name: &str, t: f32) {
    let p = *PALETTE.borrow();
    text(name, TF_XS.borrow().as_ref(), sf(PAD), t, sf(PAD + LABEL - 6.0), t + sf(ROW), p.sub, 1.0);
}

/// The panel, `w` by `h` large, from its own corner on.
pub(super) fn draw(w: f32, h: f32) {
    let p = *PALETTE.borrow();
    for i in 1..=3 {
        let e = sf(i as f32 * 3.0);
        stroke_rr(-e * 0.5, -e * 0.5 + sf(2.0), w + e * 0.5, h + e * 0.5 + sf(2.0), sf(18.0) + e * 0.5, p.shadow, 0.10, e);
    }
    let mut back = p.panel;
    back.a = back.a.max(0.97);
    bt_card(0.0, 0.0, w, h, sf(18.0), &back, &p.line, 1.0);
    nt_hit(0.0, 0.0, w, h, NI_EDIT_PANEL);
    let (l, r) = (sf(PAD), w - sf(PAD));
    let tab = NOTCH.edit.tab.get().clamp(0, 2);

    let (t, b) = (sf(11.0), sf(11.0) + sf(28.0));
    text("Edit Notch", TF_BS.borrow().as_ref(), l, t, l + sf(LABEL), b, p.text, 1.0);
    let all = measure_text("All Settings", TF_SS.borrow().as_ref()) + sf(26.0);
    nt_button(r - all, t, r, b, "All Settings", NI_EDIT_ALL_SET, false);
    let tabs: Vec<_> = TABS.iter().enumerate().map(|(i, n)| (tr(n).into_owned(), NI_EDIT_TAB + i as i32, i as i32 == tab)).collect();
    pills(l + sf(LABEL), t + sf(1.0), r - all - sf(8.0), &tabs);
    fill_rr(l, sf(HEAD) - sf(6.0), r, sf(HEAD) - sf(5.0), 0.0, p.line, 1.0);

    let y = match tab {
        0 => layout(l + sf(LABEL), sf(HEAD), r),
        1 => appearance(l + sf(LABEL), sf(HEAD), r),
        _ => motion(l + sf(LABEL), sf(HEAD), r),
    };
    if NOTCH.edit.fine.get() {
        sliders(tab, l, y, r);
    }

    let (t, b) = (h - sf(FOOT) + sf(9.0), h - sf(11.0));
    fill_rr(l, h - sf(FOOT) + sf(1.0), r, h - sf(FOOT) + sf(2.0), 0.0, p.line, 1.0);
    let wide = |s: &str| measure_text(s, TF_SS.borrow().as_ref()) + sf(26.0);
    let (reset, undo, cancel, done) = (wide("Reset"), wide("Undo"), wide("Cancel"), wide("Done"));
    let gap = sf(6.0);
    let changed = !NOTCH.edit.steps.borrow().is_empty();
    nt_button(l, t, l + reset, b, "Reset", NI_EDIT_RESET, false);
    let mut x = l + reset + gap;
    if changed {
        nt_button(x, t, x + undo, b, "Undo", NI_EDIT_UNDO, false);
        x += undo + gap;
    }
    nt_button(r - done, t, r, b, "Done", NI_EDIT_DONE, true);
    let mut end = r - done - gap;
    if changed {
        nt_button(end - cancel, t, end, b, "Cancel", NI_EDIT_CANCEL, false);
        end -= cancel + gap;
    }
    let hint = "Drag pages and cards above to move them";
    if measure_text(hint, TF_XS.borrow().as_ref()) < end - x {
        wf_text_c(hint, TF_XS.borrow().as_ref(), (x + end) * 0.5, t, b, &p.sub);
    }
}

fn fine_button(t: f32, r: f32) {
    let on = NOTCH.edit.fine.get();
    let s = format!("{} {}", tr("Fine-tune"), if on { "\u{2212}" } else { "+" });
    let w = measure_text(keep(&s), TF_XS.borrow().as_ref()) + sf(22.0);
    nt_chip(r - w, t, r, t + sf(ROW), keep(&s), NI_EDIT_FINE, on);
}

fn layout(x: f32, t: f32, r: f32) -> f32 {
    let y = if only_fine() { t } else { layout_rows(x, t, r) };
    label("Preset", y);
    let now = NOTCH.edit.preset.get();
    let v: Vec<_> = look::PRESETS.iter().enumerate().map(|(i, s)| (tr(s.0).into_owned(), NI_EDIT_PRESET + i as i32, now == i as i32)).collect();
    pills(x, y, r - sf(130.0), &v);
    fine_button(y, r);
    y + sf(step())
}

fn layout_rows(x: f32, t: f32, r: f32) -> f32 {
    use crate::prefs::{NOTCH_ALIGN, NOTCH_CUSTOM_CARDS, NOTCH_MAIN_PAGE, NOTCH_PAGES, NOTCH_SHAPE};
    let p = *PALETTE.borrow();
    let (mut y, end) = (t, x + sf(330.0));
    label("Shape", y);
    nt_choice(x, y, end, y + sf(ROW), &look::SHAPE, NOTCH_SHAPE.get());
    if NOTCH_SHAPE.get() != 0 {
        let on = is_on(&look::CURVE);
        pills(end + sf(12.0), y, r, &[(shown(look::CURVE.name, on), flag_id(&look::CURVE), on)]);
    }
    y += sf(step());
    label(look::THICK.name, y);
    nt_choice(x, y, end, y + sf(ROW), &look::THICK, NOTCH.settings.thick.get());
    y += sf(step());
    label("Align", y);
    nt_choice(x, y, end, y + sf(ROW), &look::ALIGN, NOTCH_ALIGN.get());
    y += sf(step());

    let custom = NOTCH.tab.get() == NTT_CUSTOM;
    label(if custom { "Cards here" } else { "Home cards" }, y);
    let on = if custom { NOTCH_CUSTOM_CARDS.borrow().clone() } else { nt_cards() };
    let v: Vec<_> = look::CARDS.iter().enumerate().map(|(i, c)| (shown(c.1, on.contains(&i)), NI_EDIT_CARD + i as i32, on.contains(&i))).collect();
    pills(x, y, r, &v);
    y += sf(step());

    label("Pages", y);
    let on = NOTCH_PAGES.borrow().clone();
    // The page for messages has a long name; there is room for a short one here.
    let name = |i: usize| if look::PAGES[i].0 == "notifications" { "Alerts" } else { look::PAGES[i].1 };
    let v: Vec<_> = (0..look::PAGES.len()).map(|i| (tr(name(i)).into_owned(), NI_EDIT_PAGE + i as i32, on.contains(&i))).collect();
    pills(x, y, r, &v);
    y += sf(step());

    label("This page", y);
    if NOTCH.edit.rename.get() >= 0 {
        let typed = format!("{}\u{2502}", NOTCH.edit.rename_text.borrow());
        let w = |s: &str| measure_text(s, TF_SS.borrow().as_ref()) + sf(26.0);
        let (save, cancel) = (w("Save"), w("Cancel"));
        let to = r - save - cancel - sf(12.0);
        bt_card(x, y, to, y + sf(ROW), sf(8.0), &p.chip, &p.accent, 1.0);
        aether_core::ime::here(x + sf(10.0) + measure_text(&typed, TF_XS.borrow().as_ref()), y, y + sf(ROW));
        text(keep(&typed), TF_XS.borrow().as_ref(), x + sf(10.0), y, to - sf(6.0), y + sf(ROW), p.text, 1.0);
        nt_button(r - save - cancel - sf(6.0), y, r - cancel - sf(6.0), y + sf(ROW), "Save", NI_EDIT_RENAME, true);
        nt_button(r - cancel, y, r, y + sf(ROW), "Cancel", NI_EDIT_MAIN, false);
    } else {
        let key = PAGES.iter().find(|(_, id)| *id == NOTCH.tab.get()).map_or("home", |(k, _)| *k);
        let first = NOTCH_MAIN_PAGE.borrow();
        let first = first.eq_ignore_ascii_case(key) || first.is_empty() && key == "home";
        let v = [(shown("Opens first", first), NI_EDIT_MAIN, first), (tr("Rename").into_owned(), NI_EDIT_RENAME, false)];
        pills(x, y, r, &v);
    }
    y + sf(step())
}

fn appearance(x: f32, t: f32, r: f32) -> f32 {
    use crate::prefs::{NOTCH_ACCENT, NOTCH_BORDER, NOTCH_COLOR, NOTCH_STYLE};
    let p = *PALETTE.borrow();
    let (mut y, d) = (t, sf(20.0));
    if !only_fine() {
        label(look::STYLE.name, y);
        nt_choice(x, y, x + sf(440.0), y + sf(ROW), &look::STYLE, NOTCH_STYLE.get());
        y += sf(step());
        label(look::BACKS.name, y);
        let c = NOTCH_COLOR.get();
        nt_colors(x, y + sf(3.0), x + sf(200.0), d, &look::BACKS, c, "");
        let hex = format!("#{c:06X}");
        text(keep(&hex), TF_XS.borrow().as_ref(), x + sf(150.0), y, x + sf(230.0), y + sf(ROW), p.sub, 1.0);
        y += sf(step());
        label(look::ACCENTS.name, y);
        nt_colors(x, y + sf(3.0), r, d, &look::ACCENTS, NOTCH_ACCENT.get(), "Automatic");
        y += sf(step());
    }
    label(look::BORDER.name, y);
    nt_choice(x, y, x + sf(264.0), y + sf(ROW), &look::BORDER, NOTCH_BORDER.get());
    fine_button(y, r);
    y + sf(step())
}

fn motion(x: f32, t: f32, _r: f32) -> f32 {
    use crate::prefs::{NOTCH_ANIM, NOTCH_FONT_SCALE, NOTCH_ICON_STYLE};
    let (mut y, end) = (t, x + sf(352.0));
    label("Animation", y);
    nt_choice(x, y, end, y + sf(ROW), &look::MOTION, NOTCH_ANIM.get());
    y += sf(step());
    label(look::ICONS.name, y);
    nt_choice(x, y, end, y + sf(ROW), &look::ICONS, NOTCH_ICON_STYLE.get());
    y += sf(step());
    nt_slider(sf(PAD), y, end, &look::TEXT, NOTCH_FONT_SCALE.get());
    y + sf(step())
}

fn sliders(tab: i32, l: f32, t: f32, r: f32) {
    use crate::prefs::{
        NOTCH_CORNERS, NOTCH_GAP, NOTCH_HEIGHT, NOTCH_OPACITY, NOTCH_PAD, NOTCH_SHADOW, NOTCH_SIZE, NOTCH_TOP_OFFSET, NOTCH_WIDTH,
    };
    let all: &[(&'static look::Num, i32)] = match tab {
        0 => &[
            (&look::SIZE, NOTCH_SIZE.get()),
            (&look::TOP, NOTCH_TOP_OFFSET.get()),
            (&look::WIDTH, NOTCH_WIDTH.get()),
            (&look::PAD, NOTCH_PAD.get()),
            (&look::HEIGHT, NOTCH_HEIGHT.get()),
            (&look::GAP, NOTCH_GAP.get()),
        ],
        1 => &[
            (&look::OPACITY, NOTCH_OPACITY.get()),
            (&look::CORNERS, NOTCH_CORNERS.get()),
            (&look::SHADOW, NOTCH_SHADOW.get()),
        ],
        _ => &[],
    };
    let gap = sf(26.0);
    let w = (r - l - gap) * 0.5;
    for (i, (n, now)) in all.iter().enumerate() {
        let x = l + (i % 2) as f32 * (w + gap);
        nt_slider(x, t + (i / 2) as f32 * sf(step()), x + w, n, *now);
    }
}

// ---- going back

fn kept() -> Kept {
    look::KEYS.iter().map(|k| ini_store().get("shell", k)).collect()
}

/// Makes the settings as they were in `to`.
fn put(to: &Kept) {
    for ((key, was), now) in look::KEYS.iter().zip(to).zip(kept()) {
        if *was != now {
            let _ = match was {
                Some(v) => ini_write("shell", key, v),
                None => ini_delete("shell", key),
            };
        }
    }
    crate::settings::notch_load();
    if !nt_pages().contains(&NOTCH.tab.get()) {
        NOTCH.tab.set(nt_main_tab());
    }
    NOTCH.edit.rename.set(-1);
}

/// Which preset the settings are like. Asked again after every change, not for every picture.
pub(super) fn preset_load() {
    if !NOTCH.edit.on.get() {
        return;
    }
    let is = |(_, all): &(&str, &[(&str, &str)])| {
        all.iter().all(|(k, v)| ini_store().get("shell", k).as_deref().map_or_else(|| look::usual(k).as_deref() == Some(*v), |now| now.trim() == *v))
    };
    NOTCH.edit.preset.set(look::PRESETS.iter().position(is).map_or(-1, |i| i as i32));
}

pub(super) fn enter() {
    NOTCH.settings_open.set(false);
    NOTCH.edit.on.set(true);
    NOTCH.edit.card.set(-1);
    NOTCH.edit.steps.borrow_mut().clear();
    preset_load();
}

/// Everything is saved already; only the way back is forgotten.
pub(super) fn leave() {
    NOTCH.edit.on.set(false);
    NOTCH.edit.rename.set(-1);
    NOTCH.edit.drag_kind.set(0);
    NOTCH.edit.dragging.set(false);
    NOTCH.edit.steps.borrow_mut().clear();
}

/// Remembers how it is now, before something is changed.
pub(super) fn step_begin() {
    if !NOTCH.edit.on.get() {
        return;
    }
    let now = kept();
    let mut steps = NOTCH.edit.steps.borrow_mut();
    if steps.len() >= MOST_STEPS {
        steps.remove(1); // not the first one: Cancel goes back to it
    }
    steps.push(now);
}

/// Forgets it again when nothing was changed. A changed look is the user's own from now on; `Reset` makes it nobody's.
pub(super) fn step_end() {
    if !NOTCH.edit.on.get() {
        return;
    }
    let now = kept();
    let Some(was) = NOTCH.edit.steps.borrow().last().cloned() else { return };
    if was == now {
        NOTCH.edit.steps.borrow_mut().pop();
        return;
    }
    let own = |((k, was), now): ((&&str, &Option<String>), &Option<String>)| now.is_some() && was != now && look::usual(k).is_some();
    if look::KEYS.iter().zip(&was).zip(&now).any(own) && ini_store().get("shell", look::OWN).as_deref() != Some("1") {
        let _ = ini_write("shell", look::OWN, "1");
    }
}

/// Does `f`, and while arranging it can be undone.
pub(super) fn undoable<T>(f: impl FnOnce() -> T) -> T {
    step_begin();
    let done = f();
    step_end();
    done
}

pub(super) fn undo() {
    let last = NOTCH.edit.steps.borrow_mut().pop();
    if let Some(last) = last {
        put(&last);
        nt_refit();
        nt_inval();
    }
}

/// A click in the panel that is not about one choice. False: it was something else.
pub(super) fn act(id: i32) -> bool {
    match id {
        NI_EDIT_DONE => leave(),
        NI_EDIT_CANCEL => {
            let first = NOTCH.edit.steps.borrow_mut().drain(..).next();
            if let Some(first) = first {
                put(&first);
            }
            leave();
        }
        NI_EDIT_RESET => undoable(|| {
            put(&vec![None; look::KEYS.len()]);
            NOTCH.tab.set(NTT_HOME);
        }),
        NI_EDIT_FINE => NOTCH.edit.fine.set(!NOTCH.edit.fine.get()),
        NI_EDIT_ALL_SET => {
            nt_close(false);
            crate::hooks::open_aether_settings(Some("--page=notch_edit"));
            return true;
        }
        NI_EDIT_UNDO => undo(),
        NI_EDIT_PANEL | NI_NOTHING => return true,
        _ if (NI_EDIT_TAB..NI_EDIT_TAB + 3).contains(&id) => NOTCH.edit.tab.set(id - NI_EDIT_TAB),
        _ => {
            let Some((_, all)) = usize::try_from(id - NI_EDIT_PRESET).ok().and_then(|i| look::PRESETS.get(i)) else { return false };
            undoable(|| {
                for (k, v) in *all {
                    let _ = ini_write("shell", k, v);
                }
                crate::settings::notch_load();
            });
        }
    }
    nt_refit();
    nt_inval();
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_panel_stays_until_the_notch_reaches_it() {
        let mon = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };
        let of = |bottom: f32| place(&mon, 40.0, bottom);
        assert_eq!(of(200.0).top, of(330.0).top, "a lower notch doesn't move it");
        assert!(of(400.0).top > of(330.0).top);
        assert_eq!(of(400.0).left + of(400.0).right, 1920.0, "in the middle");
        let small = RECT { left: 0, top: 0, right: 1024, bottom: 600 };
        assert!(place(&small, 40.0, 420.0).bottom <= 600.0);
    }
}

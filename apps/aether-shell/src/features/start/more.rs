//! "More options" below Open in the preview of a search result: what else can be done with it, as buttons.

use aether_shell_rt::bar::{PANEL_OPEN, PN_START};
use aether_shell_rt::drawing::{TF_GLYPH_SM, TF_S, TF_SC, glyph, text};
use aether_shell_rt::theme::PALETTE;
use aether_shell_rt::win::sf;
use crate::features::panel_area::ids::{PAN_ID_START_ACT, PAN_ID_START_MORE, PAN_ID_START_RES};
use crate::features::panel_area::pan_hover;
use super::app_menu::{BUTTON_VERBS, CtxApp, buttons, ctx_app, menu_run};
use super::context_menu::{start_context_is_file, start_context_parsing_name};
use super::state::START;

pub(super) struct More {
    parsing: String,
    app: CtxApp,
    rows: Vec<(u32, u16, &'static str)>,
}

/// The selected result, when it is a program or file.
fn selected() -> Option<(String, bool)> {
    let k = START.found.selected.get();
    if k < 0 || k >= START.found.count.get() {
        return None;
    }
    let hit = PAN_ID_START_RES + k;
    Some((start_context_parsing_name(hit)?, start_context_is_file(hit)))
}

/// How many buttons are unfolded. None: this result has no further options.
pub(super) fn unfolded() -> Option<usize> {
    let (parsing, _) = selected()?;
    Some(START.found.more.borrow().as_ref().filter(|m| m.parsing == parsing).map_or(0, |m| m.rows.len()))
}

/// The button "More options" from `y`, and below it the `n` unfolded ones down to `b`.
pub(super) fn draw(l: f32, mut y: f32, r: f32, b: f32, n: usize) {
    let p = PALETTE.borrow();
    let (mid, ink) = (sf(17.0), 1.0);
    pan_hover(l, y, r, y + sf(34.0), mid, PAN_ID_START_MORE);
    text("More options", TF_SC.borrow().as_ref(), l, y, r, y + sf(34.0), p.text, ink);
    glyph(if n > 0 { 0xE70E } else { 0xE70D }, TF_GLYPH_SM.borrow().as_ref(), r - sf(20.0), y + mid, sf(8.0), p.sub, ink);
    y += sf(38.0);
    let more = START.found.more.borrow();
    let Some(m) = more.as_ref().filter(|_| n > 0) else { return };
    let h = ((b - y) / n as f32).clamp(sf(22.0), sf(34.0));
    for (i, (_, sign, label)) in (0..).zip(&m.rows) {
        if y + h > b + 1.0 {
            break;
        }
        pan_hover(l, y, r, y + h, sf(8.0), PAN_ID_START_ACT + i);
        glyph(*sign, TF_GLYPH_SM.borrow().as_ref(), l + sf(20.0), y + h * 0.5, sf(8.0), p.glyph, ink);
        text(label, TF_S.borrow().as_ref(), l + sf(40.0), y, r - sf(8.0), y + h, p.text, ink);
        y += h;
    }
}

fn unfold() {
    let Some((parsing, file)) = selected() else { return };
    let app = ctx_app(&parsing, file);
    let rows = buttons(&app);
    START.found.more.replace(Some(More { parsing, app, rows }));
}

pub(super) fn toggle() {
    if unfolded().unwrap_or(0) > 0 {
        START.found.more.take();
    } else {
        unfold();
    }
}

pub(super) fn run(i: usize) {
    // Taken out: the command may close Start, which lets go of this too.
    let Some(m) = START.found.more.take() else { return };
    let Some(&(command, ..)) = m.rows.get(i) else { return };
    menu_run(command, &m.app, &m.parsing, &BUTTON_VERBS, &mut |_| {});
    if PANEL_OPEN.get() == PN_START {
        // Pinned or not has another text now.
        unfold();
    }
}

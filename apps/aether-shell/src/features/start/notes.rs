//! The notes in the right column.

use aether_shell_rt::bar::PAN;
use aether_shell_rt::drawing::{TF_S, TF_SC, TF_SSC, fill_rr, stroke_rr, text};
use aether_shell_rt::hooks::panel_close;
use aether_shell_rt::prelude::*;
use aether_shell_rt::session::DIR;
use aether_shell_rt::theme::PALETTE;
use aether_shell_rt::win::sf;
use crate::features::panel_area::pan_hover;
use crate::features::panel_area::ids::{PAN_ID_START_NOTE_NEW, PAN_ID_START_NOTE_OPEN};
use super::draw::st_text_wrap;
use super::folders::list_not_saved;

static ST_NOTES_CACHE: SyncCell<RefCell<Vec<String>>> = SyncCell::new(RefCell::new(Vec::new()));

pub(super) fn notes_path() -> String {
    format!("{}\\notch-notes.txt", DIR.borrow())
}

pub(super) fn load_notes_cache() {
    let mut notes = Vec::new();
    if let Ok(raw) = std::fs::read_to_string(notes_path()) {
        for line in raw.lines() {
            let t = line.trim();
            if !t.is_empty() {
                notes.push(t.to_string());
                if notes.len() >= 12 {
                    break;
                }
            }
        }
    }
    *ST_NOTES_CACHE.borrow_mut() = notes;
}

pub(super) fn add_note_interactive() {
    let owner = PAN.get();
    panel_close();
    let Some(note) = crate::app_frame::prompt_text(owner, "New Quick Note", "Type your note:", "") else {
        return;
    };
    let note = note.trim().replace(['\r', '\n'], " ");
    if note.is_empty() {
        return;
    }
    if let Err(e) = aether_core::proc::note_append(std::path::Path::new(&notes_path()), &note) {
        list_not_saved(&format!("note: {e}"));
    }
    load_notes_cache();
}

pub(super) fn start_hub_notes_body(l: f32, t: f32, r: f32, b: f32, inn: f32) {
    let p = PALETTE.borrow();
    let cx0 = l + inn;
    let cx1 = r - inn;
    let b2b = b - sf(12.0);
    let b2t = b2b - sf(30.0);
    let b1b = b2t - sf(6.0);
    let b1t = b1b - sf(36.0);

    let notes = ST_NOTES_CACHE.borrow().clone();
    let mut y = t;
    if notes.is_empty() {
        fill_rr(cx0, y, cx1, y + sf(92.0), sf(12.0), p.panel, 0.5);
        stroke_rr(cx0, y, cx1, y + sf(92.0), sf(12.0), p.sep, 0.8, sf(1.0));
        st_text_wrap(
            "No quick notes yet.\nClick \"+ New Note\" below to jot down a reminder synced with Notch Notes.",
            &TF_S,
            cx0 + sf(12.0),
            y + sf(14.0),
            cx1 - sf(12.0),
            y + sf(82.0),
            p.sub,
        );
    } else {
        for note in notes.iter().take(8) {
            let nh = sf(44.0);
            if y + nh > b1t - sf(8.0) {
                break;
            }
            fill_rr(cx0, y, cx1, y + nh, sf(10.0), p.panel, 0.55);
            stroke_rr(cx0, y, cx1, y + nh, sf(10.0), p.sep, 0.8, sf(1.0));
            fill_rr(cx0 + sf(3.0), y + sf(10.0), cx0 + sf(6.0), y + nh - sf(10.0), sf(1.5), p.accent, 0.85);
            pan_hover(cx0, y, cx1, y + nh, sf(10.0), PAN_ID_START_NOTE_OPEN);
            text(crate::lang::keep(note), TF_S.borrow().as_ref(), cx0 + sf(14.0), y + sf(4.0), cx1 - sf(10.0), y + nh - sf(4.0), p.text, 1.0);
            y += nh + sf(6.0);
        }
    }

    fill_rr(cx0, b1t, cx1, b1b, sf(18.0), p.accent_soft, 1.0);
    stroke_rr(cx0, b1t, cx1, b1b, sf(18.0), p.accent, 0.85, sf(1.4));
    pan_hover(cx0, b1t, cx1, b1b, sf(18.0), PAN_ID_START_NOTE_NEW);
    text("+ New Note", TF_SSC.borrow().as_ref(), cx0, b1t, cx1, b1b, p.text, 1.0);

    pan_hover(cx0, b2t, cx1, b2b, sf(14.0), PAN_ID_START_NOTE_OPEN);
    text("Open in Notepad", TF_SC.borrow().as_ref(), cx0, b2t, cx1, b2b, p.sub, 1.0);
}

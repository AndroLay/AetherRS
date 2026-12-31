//! Typing in the notch: names, notes and times.

use crate::notch::state::{NTT_NOTES, NT_OPEN};
use crate::prelude::*;
use crate::volume::VOL;
use super::act::nt_act;
use super::focus::{focus_char, focus_typed_done};
use super::hud::nt_vol_set;
use super::ids::{NI_EDIT_DONE, NI_EDIT_RENAME, NTT_DOWN};
use super::notes::{NOTE_MAX, nt_note_edit, nt_note_save, nt_notes_load};
use super::open::nt_close;
use super::pages::{nt_pages, nt_refit};
use super::parts::nt_inval;
use super::state::{NOTCH, NT_STATE};

// Keys while the notch is open: Esc, arrows (volume), Enter (save), Backspace, Tab (tabs).
pub(super) fn nt_key(vk: VIRTUAL_KEY) {
    if NT_STATE.get() != NT_OPEN {
        return;
    }
    if NOTCH.focus.editing.get() >= 0 && matches!(vk, VK_ESCAPE | VK_RETURN | VK_TAB) {
        if vk == VK_ESCAPE {
            NOTCH.focus.editing.set(-1);
        }
        focus_typed_done();
        nt_inval();
        return;
    }
    if NOTCH.edit.rename.get() >= 0 {
        if vk == VK_ESCAPE {
            NOTCH.edit.rename.set(-1);
        } else if vk == VK_RETURN {
            nt_act(NI_EDIT_RENAME);
        } else if vk == VK_BACK {
            NOTCH.edit.rename_text.borrow_mut().pop();
        }
        nt_inval();
        return;
    }
    if NOTCH.edit.on.get() && super::edit::key(vk) {
        return;
    }
    if vk == VK_ESCAPE {
        if NOTCH.edit.on.get() {
            nt_act(NI_EDIT_DONE);
            return;
        }
        nt_close(true);
        return;
    }
    // SAFETY: a question about the keyboard.
    if NOTCH.edit.on.get() && vk == VK_Z && unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0 {
        super::studio::undo();
        return;
    }
    if vk == VK_UP || vk == VK_DOWN {
        if VOL.get() >= 0 {
            let step = if vk == VK_UP { 2 } else { -2 };
            nt_vol_set(VOL.get() + step);
        }
        return;
    }
    if vk == VK_RETURN {
        nt_note_save();
    } else if vk != VK_TAB && nt_note_edit(|n| crate::text_edit::key("note", n, vk.0, NOTE_MAX)) {
        // the text, the cursor or the selection changed
    } else if vk == VK_TAB {
        let order = nt_pages();
        let raw = unsafe { GetKeyState(VK_SHIFT.0 as i32) };
        let shift = ((raw as u16) & 0x8000) != 0;
        let cur = order.iter().position(|&t| t == NOTCH.tab.get()).unwrap_or(0);
        let next = if shift { (cur + order.len() - 1) % order.len() } else { (cur + 1) % order.len() };
        NOTCH.tab.set(order[next]);
        NOTCH.settings_open.set(false);
        nt_refit();
        if NOTCH.tab.get() == NTT_NOTES {
            nt_notes_load();
        }
        if NOTCH.tab.get() == NTT_DOWN {
            crate::shell_downloads::look_finished();
        }
    } else {
        return;
    }
    nt_inval();
}

// Note text characters; the shortcuts, such as Ctrl+V, arrive in nt_key.
pub(super) fn nt_char(c: u16) {
    if NT_STATE.get() == NT_OPEN && NOTCH.edit.rename.get() >= 0 {
        if c >= 0x20 && c != 0x7F {
            if let Some(ch) = char::from_u32(c as u32) {
                let mut buf = NOTCH.edit.rename_text.borrow_mut();
                if buf.chars().count() < 20 && ch != '|' && ch != '=' {
                    buf.push(ch);
                }
            }
            nt_inval();
        }
        return;
    }
    if NT_STATE.get() == NT_OPEN && focus_char(c) {
        nt_inval();
        return;
    }
    if NT_STATE.get() == NT_OPEN && nt_note_edit(|n| crate::text_edit::typed("note", n, c, NOTE_MAX)) {
        nt_inval();
    }
}

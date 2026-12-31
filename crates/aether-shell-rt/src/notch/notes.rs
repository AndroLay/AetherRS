//! Quick notes: `notes.txt` beside the settings, and the Notes page.

use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;
use crate::drawing::{
    RT, TF_GLYPH_SM, TF_S, TF_SS, TF_XS, bt_card, fill_rr, glyph, measure_text, rf, rgba, text, wf_text_c,
};
use crate::notch::state::{NTT_HOME, NTT_NOTES};
use crate::prelude::*;
use crate::session::DIR;
use crate::theme::PALETTE;
use crate::win::sf;
use super::ids::{NI_NOTE, NI_NOTECLEAR, NI_NOTECOPY, NI_NOTEDEL, NI_NOTEFILE, NI_NOTEROW};
use super::parts::{nt_card, nt_hit, nt_hover, nt_text_r, nt_wstr};
use super::state::{NOTCH, NT_WND, nt_local_time, nt_tick64};

/// Quick notes.
pub(super) struct NotesState {
    pub(super) typed: RefCell<[u16; 301]>,
    pub(super) typed_len: Cell<i32>,
    pub(super) copied: Cell<i32>,
    pub(super) saved_at: Cell<u64>,
    pub(super) copied_at: Cell<u64>,
    pub(super) lines: RefCell<[[u16; 160]; 5]>,
    pub(super) count: Cell<i32>,
    /// Index of note currently being edited in the Quick Note box (`-1` = adding a new note).
    pub(super) editing: Cell<i32>,
}

impl NotesState {
    pub(super) const fn new() -> Self {
        Self {
            typed: RefCell::new([0; 301]),
            typed_len: Cell::new(0),
            copied: Cell::new(-1),
            saved_at: Cell::new(0),
            copied_at: Cell::new(0),
            lines: RefCell::new([[0; 160]; 5]),
            count: Cell::new(0),
            editing: Cell::new(-1),
        }
    }
}

static NT_NOTE_T: SyncCell<RefCell<[[u16; 20]; 5]>> = SyncCell::new(RefCell::new([[0; 20]; 5]));

// ---------------------------------------------------------------- quick notes (notes.txt in the shell folder, UTF-8)
pub(super) fn nt_note_path() -> PathBuf {
    PathBuf::from(DIR.borrow().as_str()).join("notes.txt")
}

// Last 5 lines, newest first; only the file tail (max. 16 KB) is read.
pub(super) fn nt_notes_load() {
    NOTCH.notes.count.set(0);
    let Ok(mut f) = std::fs::File::open(nt_note_path()) else {
        return;
    };
    let size = f.metadata().map(|m| m.len()).unwrap_or(0);
    let want = size.min(16384);
    let truncated = size > want;
    if truncated && f.seek(SeekFrom::Start(size - want)).is_err() {
        return;
    }
    let mut buf = Vec::new();
    if (&mut f).take(want).read_to_end(&mut buf).is_err() {
        return;
    }
    let st = nt_local_time();
    let today: Vec<u16> = format!("{:04}-{:02}-{:02}", st.wYear, st.wMonth, st.wDay)
        .encode_utf16()
        .collect();
    let mut end = buf.len();
    while end > 0 && NOTCH.notes.count.get() < 5 {
        let mut e = end;
        while e > 0 && (buf[e - 1] == b'\n' || buf[e - 1] == b'\r') {
            e -= 1;
        }
        let mut s = e;
        while s > 0 && buf[s - 1] != b'\n' {
            s -= 1;
        }
        let mut a = s;
        if a + 3 <= e && buf[a] == 0xEF && buf[a + 1] == 0xBB && buf[a + 2] == 0xBF {
            a += 3; // BOM
        }
        // The first line of the tail chunk may be cut: skipped.
        if e > a && !(s == 0 && truncated) {
            let line: Vec<u16> = String::from_utf8_lossy(&buf[a..e])
                .encode_utf16()
                .take(399)
                .collect();
            let k = NOTCH.notes.count.get() as usize;
            let mut tm = [0u16; 20];
            let mut txt_from = 0usize;
            if line.len() >= 18
                && line[4] == '-' as u16
                && line[10] == ' ' as u16
                && line[16] == ' ' as u16
                && line[17] == ' ' as u16
            {
                if line[..10] == today[..] {
                    // Today: "18:30".
                    tm[..5].copy_from_slice(&line[11..16]);
                } else {
                    // Otherwise: "06/11".
                    tm[..5].copy_from_slice(&[line[8], line[9], '/' as u16, line[5], line[6]]);
                }
                txt_from = 18;
            }
            NT_NOTE_T.borrow_mut()[k] = tm;
            let txt = &line[txt_from..];
            if txt.first().copied().unwrap_or(0) != 0 {
                let m = txt.len().min(159);
                let mut row = [0u16; 160];
                row[..m].copy_from_slice(&txt[..m]);
                NOTCH.notes.lines.borrow_mut()[k] = row;
                NOTCH.notes.count.set(k as i32 + 1);
            }
        }
        end = s;
        if s == 0 {
            break;
        }
    }
}

pub(super) fn nt_note_save() -> bool {
    let note: [u16; 301] = *NOTCH.notes.typed.borrow();
    let mut b = 0usize;
    let mut e = NOTCH.notes.typed_len.get().clamp(0, 300) as usize;
    while b < e && note[b] == ' ' as u16 {
        b += 1;
    }
    while e > b && note[e - 1] == ' ' as u16 {
        e -= 1;
    }
    if e <= b {
        return false;
    }
    let text = String::from_utf16_lossy(&note[b..e]);
    let edit_idx = NOTCH.notes.editing.replace(-1);
    let ok = if edit_idx >= 0 {
        note_update_recent(&nt_note_path(), edit_idx as usize, &text).is_ok()
    } else {
        note_append(&nt_note_path(), &text).is_ok()
    };
    if !ok {
        // The text stays in the box, and saving again changes the same note.
        NOTCH.notes.editing.set(edit_idx);
        return false;
    }
    NOTCH.notes.typed.borrow_mut()[0] = 0;
    NOTCH.notes.typed_len.set(0);
    NOTCH.notes.saved_at.set(nt_tick64());
    nt_notes_load();
    true
}

/// The notes without empty lines, changed by `f`, as the whole file again.
fn change_notes(path: &std::path::Path, f: impl FnOnce(&mut Vec<String>)) -> Result<(), String> {
    aether_core::ini::change_text(path, |text| {
        let mut lines: Vec<String> = text.lines().filter(|l| !l.trim().is_empty()).map(str::to_string).collect();
        f(&mut lines);
        Some(lines.iter().fold(String::from("\u{FEFF}"), |out, l| out + l + "\r\n"))
    })
    .map_err(|e| e.to_string())
}

/// Delete the `recent_idx`-th newest non-empty line (0 = newest) from `notes.txt`.
pub(super) fn note_delete_recent(path: &std::path::Path, recent_idx: usize) -> Result<(), String> {
    change_notes(path, |lines| {
        if let Some(at) = lines.len().checked_sub(recent_idx + 1) {
            lines.remove(at);
        }
    })
}

/// Replace the `recent_idx`-th newest non-empty line in `notes.txt` with `new_text`.
fn note_update_recent(path: &std::path::Path, recent_idx: usize, new_text: &str) -> Result<(), String> {
    let st = nt_local_time();
    let fresh = format!("{:04}-{:02}-{:02} {:02}.{:02}  {}", st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, new_text);
    change_notes(path, |lines| match lines.len().checked_sub(recent_idx + 1) {
        Some(at) => lines[at] = fresh,
        None => lines.push(fresh),
    })
}

/// Clear all saved quick notes cleanly (keeps a valid UTF-8 BOM file).
pub(super) fn note_clear_all(path: &std::path::Path) -> Result<(), String> {
    std::fs::write(path, b"\xEF\xBB\xBF").map_err(|e| e.to_string())
}

/// Add one line with the time to the quick notes file (delegates to `aether_core::proc::note_append`).
pub fn note_append(path: &std::path::Path, text: &str) -> Result<(), String> {
    aether_core::proc::note_append(path, text)
}

pub(super) fn nt_copy(s: &str) {
    let _ = aether_core::clipboard::set_text(NT_WND.get(), s);
}

// Notes tab: full CRUD — click a note to edit it in the input bar, Copy button, Delete (×) per note, Clear all, and Open in Notepad.
pub(super) fn nt_notes_tab(l: f32, t: f32, r: f32, b: f32) {
    let p = *PALETTE.borrow();
    nt_card(l, t, r, b);
    let pad = sf(14.0);
    let n = NOTCH.notes.count.get();
    text("Quick notes", TF_SS.borrow().as_ref(), l + pad, t + sf(10.0), r - sf(190.0), t + sf(30.0), p.sub, 1.0);
    let lw = measure_text("Open file", TF_XS.borrow().as_ref());
    let open_l = r - pad - lw - sf(12.0);
    nt_hover(open_l, t + sf(8.0), r - pad + sf(4.0), t + sf(30.0), sf(10.0), NI_NOTEFILE);
    nt_text_r("Open file", TF_XS.borrow().as_ref(), r - pad - sf(2.0), t + sf(8.0), t + sf(30.0), p.accent_ink);
    if n > 0 {
        let cw = measure_text("Clear all", TF_XS.borrow().as_ref());
        let clr_r = open_l - sf(8.0);
        let clr_l = clr_r - cw - sf(12.0);
        nt_hover(clr_l, t + sf(8.0), clr_r, t + sf(30.0), sf(10.0), NI_NOTECLEAR);
        nt_text_r("Clear all", TF_XS.borrow().as_ref(), clr_r - sf(4.0), t + sf(8.0), t + sf(30.0), p.sub);
    }
    if n == 0 {
        wf_text_c("No notes yet. Type below and press Enter.", TF_S.borrow().as_ref(), (l + r) * 0.5, (t + b) * 0.5, (t + b) * 0.5 + sf(20.0), &p.sub);
        return;
    }
    let copied = NOTCH.notes.copied.get() >= 0 && nt_tick64().wrapping_sub(NOTCH.notes.copied_at.get()) < 1600;
    let edit_idx = NOTCH.notes.editing.get();
    for i in 0..n {
        let y0 = t + sf(36.0) + i as f32 * sf(24.0);
        let y1 = y0 + sf(23.0);
        let cy = (y0 + y1) * 0.5;
        let del_r = r - pad + sf(2.0);
        let del_l = del_r - sf(22.0);
        let cp_r = del_l - sf(4.0);
        let cp_l = cp_r - sf(22.0);
        let tm_r = cp_l - sf(6.0);
        // Click note text: load into input bar to edit & update.
        if edit_idx == i {
            fill_rr(l + sf(6.0), y0, tm_r, y1, sf(7.0), p.accent_soft, 0.9);
        }
        nt_hover(l + sf(6.0), y0, tm_r, y1, sf(7.0), NI_NOTEROW + i);
        let note = nt_wstr(&NOTCH.notes.lines.borrow()[i as usize]);
        text(&note, TF_S.borrow().as_ref(), l + pad, y0, tm_r - sf(48.0), y1, p.text, 1.0);
        if copied && NOTCH.notes.copied.get() == i {
            nt_text_r("Copied", TF_XS.borrow().as_ref(), tm_r - sf(4.0), y0, y1, p.accent_ink);
        } else if edit_idx == i {
            nt_text_r("Editing", TF_XS.borrow().as_ref(), tm_r - sf(4.0), y0, y1, p.accent_ink);
        } else {
            let tm = nt_wstr(&NT_NOTE_T.borrow()[i as usize]);
            nt_text_r(&tm, TF_XS.borrow().as_ref(), tm_r - sf(4.0), y0, y1, p.sub);
        }
        // Per-note Copy button
        nt_hover(cp_l, y0 + sf(1.0), cp_r, y1 - sf(1.0), sf(6.0), NI_NOTECOPY + i);
        glyph(0xE8C8, TF_GLYPH_SM.borrow().as_ref(), (cp_l + cp_r) * 0.5, cy, sf(6.5), p.sub, 1.0);
        // Per-note Delete (×) button
        nt_hover(del_l, y0 + sf(1.0), del_r, y1 - sf(1.0), sf(6.0), NI_NOTEDEL + i);
        glyph(0xE711, TF_GLYPH_SM.borrow().as_ref(), (del_l + del_r) * 0.5, cy, sf(6.5), rgba(235, 92, 98, 0.95), 1.0);
    }
}

// Quick note row: the text being typed, caret, and Enter hint.
pub(super) fn nt_note_row(l: f32, t: f32, r: f32, b: f32) {
    let p = *PALETTE.borrow();
    bt_card(l, t, r, b, sf(12.0), &p.chip, &p.line, 1.0);
    nt_hit(l, t, r, b, NI_NOTE);
    let cy = (t + b) * 0.5;
    let x0 = l + sf(34.0);
    let x1 = r - sf(72.0);
    glyph(0xE70F, TF_GLYPH_SM.borrow().as_ref(), l + sf(18.0), cy, sf(8.0), p.sub, 1.0);
    let active = unsafe { GetForegroundWindow() } == NT_WND.get();
    let mut caret = x0;
    if NOTCH.notes.typed_len.get() != 0 {
        let note = nt_wstr(&NOTCH.notes.typed.borrow()[..]);
        let mw = measure_text(&note, TF_S.borrow().as_ref());
        let (at, sel) = crate::text_edit::view("note", &note);
        let w_of = |i: usize| measure_text(&note[..i], TF_S.borrow().as_ref());
        // Long text: keep the cursor in view, with its tail as far right as it goes.
        let tx = if mw > x1 - x0 - sf(4.0) { (x1 - sf(4.0) - mw).max(x0 - (w_of(at) - sf(12.0)).max(0.0)) } else { x0 };
        let clip = rf(x0, t, x1, b);
        {
            let rt_g = RT.borrow();
            if let Some(rt) = rt_g.as_ref() {
                unsafe { rt.PushAxisAlignedClip(&clip, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE) };
            }
        }
        if !sel.is_empty() && active {
            fill_rr(tx + w_of(sel.start), cy - sf(9.0), tx + w_of(sel.end), cy + sf(9.0), sf(3.0), p.accent, 0.4);
        }
        text(&note, TF_S.borrow().as_ref(), tx, t, tx + mw + sf(4.0), b, p.text, 1.0);
        {
            let rt_g = RT.borrow();
            if let Some(rt) = rt_g.as_ref() {
                unsafe { rt.PopAxisAlignedClip() };
            }
        }
        caret = if sel.is_empty() { tx + w_of(at) + sf(1.0) } else { -1.0 };
    } else {
        let saved = nt_tick64().wrapping_sub(NOTCH.notes.saved_at.get()) < 1600;
        let (msg, mc) = if saved {
            ("Saved to notes.txt", p.accent_ink)
        } else {
            ("Quick note\u{2026}", p.sub2)
        };
        text(msg, TF_S.borrow().as_ref(), x0 + sf(3.0), t, x1, b, mc, 1.0);
    }
    if active && caret >= 0.0 {
        aether_core::ime::here(caret, cy - sf(8.0), cy + sf(8.0));
        fill_rr(caret, cy - sf(8.0), caret + sf(1.5), cy + sf(8.0), 0.0, p.accent_ink, 1.0);
    }
    bt_card(r - sf(60.0), cy - sf(10.0), r - sf(12.0), cy + sf(10.0), sf(6.0), &p.chip, &p.line, 1.0);
    let enter_lbl = if NOTCH.notes.editing.get() >= 0 { "Save" } else { "Enter" };
    wf_text_c(enter_lbl, TF_XS.borrow().as_ref(), r - sf(36.0), cy - sf(10.0), cy + sf(10.0), &p.sub);
}

/// The quick note field shows where notes belong, and anywhere else once something is typed.
pub(super) fn nt_note_visible() -> bool {
    !NOTCH.settings_open.get() && !NOTCH.edit.on.get() && (NOTCH.tab.get() == NTT_HOME && crate::prefs::NOTCH_NOTE_ROW.get() || NOTCH.tab.get() == NTT_NOTES) || NOTCH.notes.typed_len.get() > 0
}

/// Longest quick note.
pub(super) const NOTE_MAX: usize = 300;

/// Edit the quick note. True = the key was for the text.
pub(super) fn nt_note_edit(edit: impl FnOnce(&mut String) -> bool) -> bool {
    let old = nt_wstr(&NOTCH.notes.typed.borrow()[..]);
    let mut t = old.clone();
    let used = edit(&mut t);
    if t != old {
        let mut note = NOTCH.notes.typed.borrow_mut();
        note.fill(0);
        let mut n = 0;
        for ch in t.chars() {
            let mut u = [0u16; 2];
            let u = ch.encode_utf16(&mut u);
            if n + u.len() > NOTE_MAX {
                break;
            }
            note[n..n + u.len()].copy_from_slice(u);
            n += u.len();
        }
        NOTCH.notes.typed_len.set(n as i32);
    }
    used
}

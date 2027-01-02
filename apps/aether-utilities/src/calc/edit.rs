//! Typing into the number that is shown: where the caret stands, and what a key does there.

use super::act::copy_text_to_clipboard;
use super::engine::{self, Mode};
use super::AppState;

/// Map a character offset inside comma-formatted `fmt` back to byte offset inside raw `raw`.
pub(super) fn formatted_pos_to_raw(raw: &str, fmt: &str, fmt_char_idx: usize) -> usize {
    let mut raw_idx = 0usize;
    for (ci, ch) in fmt.chars().enumerate() {
        if ci >= fmt_char_idx {
            break;
        }
        if ch == ',' {
            continue;
        }
        if raw_idx < raw.len() {
            raw_idx += 1;
        }
    }
    raw_idx.min(raw.len())
}

/// Map a byte offset inside raw `raw` to char offset inside comma-formatted `fmt`.
pub(super) fn raw_pos_to_formatted(fmt: &str, raw_pos: usize) -> usize {
    let mut seen = 0usize;
    for (ci, ch) in fmt.chars().enumerate() {
        if seen == raw_pos {
            return ci;
        }
        if ch != ',' {
            seen += 1;
        }
    }
    fmt.chars().count()
}

impl AppState {
    pub(super) fn clear_edit(&mut self) {
        self.edit_caret = None;
        self.edit_select_all = false;
    }

    pub(super) fn editable_display_mode(&self) -> bool {
        matches!(self.eng.mode, Mode::Standard | Mode::Scientific | Mode::Converter)
            && self.eng.error.is_none()
            && !(self.eng.mode == Mode::Scientific && self.eng.sci_fe)
    }

    pub(super) fn edit_insert_char(&mut self, ch: char) -> bool {
        let Some(pos) = self.edit_caret else { return false };
        if !self.editable_display_mode() {
            self.clear_edit();
            return false;
        }
        if self.edit_select_all {
            self.edit_select_all = false;
            match ch {
                '0'..='9' => {
                    self.eng.set_display_raw(ch.to_string());
                    self.edit_caret = Some(1);
                    return true;
                }
                '.' | ',' => {
                    self.eng.set_display_raw("0.".into());
                    self.edit_caret = Some(2);
                    return true;
                }
                '-' => {
                    self.eng.set_display_raw("-0".into());
                    self.edit_caret = Some(1);
                    return true;
                }
                _ => return false,
            }
        }
        let mut s = self.eng.display.clone();
        let p = pos.min(s.len());
        match ch {
            '0'..='9' => {
                if s == "0" && p == 1 {
                    s = ch.to_string();
                    self.eng.set_display_raw(s);
                    self.edit_caret = Some(1);
                } else if s.len() < 18 {
                    s.insert(p, ch);
                    self.eng.set_display_raw(s);
                    self.edit_caret = Some(p + 1);
                }
                true
            }
            '.' | ',' => {
                if !s.contains('.') {
                    s.insert(p, '.');
                    self.eng.set_display_raw(s);
                    self.edit_caret = Some(p + 1);
                }
                true
            }
            _ => false,
        }
    }

    pub(super) fn edit_backspace(&mut self) -> bool {
        let Some(pos) = self.edit_caret else { return false };
        if self.edit_select_all {
            self.eng.clear_entry();
            self.edit_select_all = false;
            self.edit_caret = Some(1);
            return true;
        }
        if pos == 0 {
            return true;
        }
        let mut s = self.eng.display.clone();
        let p = pos.min(s.len());
        if p > 0 {
            s.remove(p - 1);
            let new_pos = p - 1;
            self.eng.set_display_raw(s);
            self.edit_caret = Some(new_pos.min(self.eng.display.len()));
        }
        true
    }

    pub(super) fn edit_delete(&mut self) -> bool {
        let Some(pos) = self.edit_caret else { return false };
        if self.edit_select_all {
            self.eng.clear_entry();
            self.edit_select_all = false;
            self.edit_caret = Some(1);
            return true;
        }
        let mut s = self.eng.display.clone();
        if pos < s.len() {
            s.remove(pos);
            self.eng.set_display_raw(s);
            self.edit_caret = Some(pos.min(self.eng.display.len()));
        }
        true
    }

    pub(super) fn click_display_at(&mut self, dip_x: f32) {
        if !self.editable_display_mode() {
            let v = self.eng.copy_value();
            copy_text_to_clipboard(self.hwnd, &v);
            self.show_toast("Copied");
            return;
        }
        let fmt = if self.eng.mode == Mode::Converter {
            engine::fmt_with_commas(&self.eng.display)
        } else {
            self.eng.display_formatted()
        };
        let char_count = fmt.chars().count();
        let rel = (dip_x - self.display_text_left).clamp(0.0, self.display_text_w.max(1.0));
        let frac = if self.display_text_w > 1.0 { rel / self.display_text_w } else { 1.0 };
        let fci = (frac * char_count as f32).round() as usize;
        let raw_pos = formatted_pos_to_raw(&self.eng.display, &fmt, fci);
        self.edit_caret = Some(raw_pos);
        self.edit_select_all = false;
    }
}

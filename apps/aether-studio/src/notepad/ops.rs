//! Edit commands: changes to the buffer, clipboard, Markdown formatting, and find/replace.

use windows::Win32::UI::WindowsAndMessaging::SetTimer;

use crate::notepad::files::{Encoding, Eol};
use crate::notepad::app::{App, Next, Tab, TIMER_AUTOSAVE};
use aether_text::buffer::Buffer;
use aether_text::buffer::Mark;
use crate::notepad::win;

impl App {
    /// Runs `f` on the active buffer. When the text changed it is marked as typed and autosave is planned. True when
    /// the text changed.
    pub fn apply(&mut self, f: impl FnOnce(&mut Buffer)) -> bool {
        let Some(d) = self.doc_mut() else { return false };
        let v = d.buf.ver;
        f(&mut d.buf);
        let changed = d.buf.ver != v;
        if changed {
            d.typed = true;
            self.find.mark_stale();
            if self.cfg.autosave_ms > 0 {
                unsafe { SetTimer(Some(self.hwnd), TIMER_AUTOSAVE, self.cfg.autosave_ms, None) };
            }
            self.relayout();
            self.slash_sync();
            if self.diff.is_some() {
                self.refresh_diff();
            }
        }
        self.caret_on = true;
        self.follow = true;
        self.inval();
        changed
    }

    /// Menu commands and shortcuts that don't open a dialog.
    pub fn cmd(&mut self, id: u32) -> Next {
        let pill = self.find.open && self.pill_focus;
        match id {
            1001 => self.new_untitled(),
            1006 => self.open_settings(),
            1008 => {
                self.apply(|b| {
                    b.undo();
                });
            }
            1018 => {
                self.apply(|b| {
                    b.redo();
                });
            }
            1009 if !pill => self.cut(),
            1010 if !pill => {
                self.copy();
            }
            1011 => self.paste(),
            1012 if !pill => {
                self.apply(|b| b.select_all());
            }
            1013 => self.toggle_preview(),
            1026 => self.toggle_numbers(),
            1027 => self.toggle_wrap(),
            1028 => {
                let t = crate::notepad::settings::next_theme(&self.cfg.theme);
                self.set_cfg("ui", "theme", crate::notepad::config::theme_key(t));
            }
            1029 => self.toggle_full_width(),
            1045 => self.open_overlay(crate::notepad::overlay::Kind::Theme),
            1055 => self.open_overlay(crate::notepad::overlay::Kind::Font),
            1056 => self.open_overlay(crate::notepad::overlay::Kind::UiFont),
            1046 if self.editing() => self.open_overlay(crate::notepad::overlay::Kind::Line),
            1047 => {
                // SAFETY: fills a local structure.
                let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
                let now = format!("{:02}:{:02} {:04}-{:02}-{:02}", t.wHour, t.wMinute, t.wYear, t.wMonth, t.wDay);
                self.apply(|b| b.insert(&now, false));
            }
            1048 => self.restyle(|d| d.eol = Eol::Crlf),
            1049 => self.restyle(|d| d.eol = Eol::Lf),
            1050 => self.restyle(|d| d.enc = Encoding::Utf8),
            1051 => self.restyle(|d| d.enc = Encoding::Utf8Bom),
            1052 => self.restyle(|d| d.enc = Encoding::Utf16Le),
            1030 => self.md_cmd(|b| b.link(false)),
            1031 => self.md_cmd(|b| b.link(true)),
            1032 => self.md_cmd(|b| b.table()),
            1033 => self.md_cmd(|b| b.rule()),
            1034 => self.md_cmd(|b| b.list(Mark::Bullet)),
            1035 => self.md_cmd(|b| b.list(Mark::Number)),
            1036 => self.md_cmd(|b| b.list(Mark::Task)),
            1037 => self.md_cmd(|b| b.list(Mark::Quote)),
            1038 => self.md_cmd(|b| b.heading(1)),
            1039 => self.md_cmd(|b| b.heading(2)),
            1040 => self.md_cmd(|b| b.heading(3)),
            1041 => self.md_cmd(|b| b.code_block()),
            1042 => self.md_cmd(|b| b.callout("NOTE")),
            1043 => self.md_cmd(|b| b.callout("TIP")),
            1044 => self.md_cmd(|b| b.wrap("~~", "~~")),
            1019 => self.toggle_focus(),
            1020 => self.open_overlay(crate::notepad::overlay::Kind::Palette),
            1021 => self.open_overlay(crate::notepad::overlay::Kind::Switch),
            1022 => self.open_overlay(crate::notepad::overlay::Kind::Export),
            1025 => self.toggle_diff(),
            1014 => self.step_tab(false),
            1016 => self.find_open(false),
            1017 => self.find_open(true),
            _ => {}
        }
        Next::None
    }

    fn copy(&mut self) -> bool {
        let Some(d) = self.doc() else { return false };
        if d.buf.sel().is_none() {
            return false;
        }
        let text = d.buf.sel_text().replace('\n', "\r\n");
        unsafe { win::clip_set(self.hwnd, &text) }
    }

    fn cut(&mut self) {
        if self.copy() {
            if let Some((a, b)) = self.doc().and_then(|d| d.buf.sel()) {
                self.apply(|buf| buf.replace_range(a, b, ""));
            }
        }
    }

    fn paste(&mut self) {
        let Some(text) = aether_core::clipboard::text(self.hwnd, usize::MAX) else { return };
        if self.find.open && self.pill_focus {
            let line = text.lines().next().unwrap_or("").to_string();
            if self.find.insert(&line) {
                self.find_live();
            }
            self.inval();
        } else if self.editing() || self.is_welcome() {
            let text = text.replace("\r\n", "\n").replace('\r', "\n");
            self.apply(|b| b.insert(&text, false));
        }
    }

    /// Markdown insert/format commands (Insert menu, palette): only while the editor is active.
    fn md_cmd(&mut self, f: impl FnOnce(&mut Buffer)) {
        if self.editing() {
            self.pill_focus = false;
            self.apply(f);
        }
    }

    /// Format buttons of the command bar and the selection bar: 0 bold, 1 italic, 2 heading, 3 code, 4 checklist, 5
    /// strikethrough, 6 bullets.
    pub fn fmt(&mut self, k: u8) {
        if !self.editing() {
            return;
        }
        self.pill_focus = false;
        match k {
            0 => self.apply(|b| b.wrap("**", "**")),
            1 => self.apply(|b| b.wrap("*", "*")),
            2 => self.apply(|b| b.toggle_heading()),
            3 => self.apply(|b| b.wrap("`", "`")),
            4 => self.apply(|b| b.list(Mark::Task)),
            5 => self.apply(|b| b.wrap("~~", "~~")),
            6 => self.apply(|b| b.list(Mark::Bullet)),
            _ => false,
        };
    }

    /// Click on interactive status bar items: 0 zoom, 1 encoding, 2 line ending, 3 syntax mode.
    pub fn status_click(&mut self, k: u8) {
        match k {
            0 => {
                let next = match self.zoom {
                    100 => 110,
                    110 => 125,
                    125 => 150,
                    150 => 90,
                    _ => 100,
                };
                self.zoom = next;
                self.fonts.clear();
                self.widths.clear();
                self.pics.clear();
                self.pcache = None;
                self.gen += 1;
                self.follow = true;
                self.inval();
            }
            1 => self.restyle(|d| {
                d.enc = match d.enc {
                    Encoding::Utf8 => Encoding::Utf8Bom,
                    Encoding::Utf8Bom => Encoding::Utf16Le,
                    _ => Encoding::Utf8,
                };
            }),
            2 => self.restyle(|d| {
                d.eol = match d.eol {
                    Eol::Crlf => Eol::Lf,
                    _ => Eol::Crlf,
                };
            }),
            3 => {
                if let Some(d) = self.doc_mut() {
                    d.md_override = Some(!d.is_markdown());
                }
                self.pcache = None;
                self.inval();
            }
            _ => {}
        }
    }

    /// A click on a task box in the preview: ticks or unticks item `n` through `apply` (can be undone).
    pub fn toggle_task(&mut self, n: usize) {
        if !self.editing() {
            return;
        }
        self.apply(|b| {
            if let Some((li, pos)) = aether_text::md::find_task(&b.lines, n) {
                let mark = if b.lines[li].as_bytes()[pos + 1] == b' ' { "x" } else { " " };
                b.replace_range(
                    aether_text::buffer::Pos::new(li, pos + 1),
                    aether_text::buffer::Pos::new(li, pos + 2),
                    mark,
                );
            }
        });
    }

    /// Change how the active document is stored; it takes effect at the next save.
    fn restyle(&mut self, f: impl FnOnce(&mut crate::notepad::doc::Doc)) {
        if let Some(d) = self.doc_mut() {
            let old = (d.enc, d.eol);
            f(d);
            d.restyled |= old != (d.enc, d.eol);
        }
        self.inval();
    }

    /// Ctrl+G and agents: put the cursor at the start of line `n` (from 1; too large means the last line).
    pub fn goto_line(&mut self, n: usize) -> usize {
        let Some(d) = self.doc_mut() else { return 0 };
        let li = n.max(1).min(d.buf.lines.len().max(1)) - 1;
        d.buf.move_to(aether_text::buffer::Pos::new(li, 0), false);
        self.follow = true;
        self.caret_on = true;
        self.inval();
        li + 1
    }

    /// Finds the matches in the active buffer again.
    pub fn refresh_find(&mut self) {
        if !self.find.open {
            return;
        }
        if let Some(Tab::Doc(d)) = self.tabs.get(self.active) {
            self.find.refresh(&d.buf.lines, d.buf.ver);
        }
    }

    /// Selects the current match in the editor.
    fn select_match(&mut self) {
        if let Some((a, b)) = self.find.current() {
            if let Some(d) = self.doc_mut() {
                d.buf.set_sel(a, b);
            }
            self.follow = true;
        }
        self.inval();
    }

    /// The query changed: jump to the first match after the caret.
    pub fn find_live(&mut self) {
        self.refresh_find();
        let caret = match self.doc() {
            Some(d) => d.buf.sel().map(|(a, _)| a).unwrap_or(d.buf.cur),
            None => return,
        };
        self.find.first_from(caret);
        self.select_match();
    }

    /// Ctrl+F and Ctrl+H. The query is filled from a selection on one line.
    pub fn find_open(&mut self, replace: bool) {
        if !self.editing() {
            return;
        }
        if let Some(d) = self.doc() {
            let s = d.buf.sel_text();
            if !s.is_empty() && !s.contains('\n') {
                self.find.query = s;
            }
        }
        if replace {
            self.find.open_replace();
        } else {
            self.find.open_find();
        }
        self.pill_focus = true;
        self.find_live();
    }

    /// Match case (1), whole word (2), and regex (4) are remembered.
    fn save_find_opts(&self) {
        let bits = self.find.case as u32 | ((self.find.word as u32) << 1) | ((self.find.regex as u32) << 2);
        let _ = crate::reg::set_our_dword("NotepadFind", bits);
    }

    pub fn find_close(&mut self) {
        self.find.close();
        self.pill_focus = false;
        self.inval();
    }

    pub fn find_step(&mut self, fwd: bool) {
        if !self.find.open {
            if self.find.query.is_empty() {
                return;
            }
            self.find.open_find();
        }
        self.refresh_find();
        self.find.step(fwd);
        self.select_match();
    }

    pub fn replace_one(&mut self) {
        self.refresh_find();
        let Some((a, b)) = self.find.current() else { return };
        let r = self.find.repl.clone();
        self.apply(|buf| buf.replace_range(a, b, &r));
        self.find_live();
    }

    pub fn replace_all(&mut self) {
        self.refresh_find();
        let list: Vec<_> = self.find.matches.iter().rev().copied().collect();
        if list.is_empty() {
            return;
        }
        let r = self.find.repl.clone();
        self.apply(|buf| {
            for (a, b) in list {
                buf.replace_range(a, b, &r);
            }
        });
        self.refresh_find();
        self.inval();
    }

    /// A click on the bar: 0 up, 1 down, 2 toggle replace, 3 close, 4 replace, 5 replace all, 6/7 the fields.
    pub fn find_click(&mut self, k: u8) {
        match k {
            0 => self.find_step(false),
            1 => self.find_step(true),
            2 => self.find.toggle_replace(),
            3 => return self.find_close(),
            4 => self.replace_one(),
            5 => self.replace_all(),
            6 => self.find.focus_repl = false,
            8 | 9 | 10 => {
                let o = match k {
                    8 => &mut self.find.case,
                    9 => &mut self.find.word,
                    _ => &mut self.find.regex,
                };
                *o = !*o;
                self.find.mark_stale();
                self.save_find_opts();
                self.find_live();
            }
            _ => self.find.focus_repl = true,
        }
        self.pill_focus = true;
        self.caret_on = true;
        self.inval();
    }
}

//! Keyboard and mouse. The functions give a `Next` for actions that open a dialog or menu.

use windows::Win32::Foundation::{POINT, RECT};
use windows::Win32::Graphics::Gdi::{GetDC, ReleaseDC};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetWindowRect, IsZoomed, KillTimer, SetTimer, SetWindowPos, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER,
};

use crate::notepad::app::{App, Drag, Next, TabDrag, TabDragPhase, TIMER_TAB_ANIM};
use aether_text::buffer::Pos;
use crate::notepad::config;
use crate::notepad::editor;
use crate::notepad::gfx::{hit_at, px, Canvas, Ctx, Hit};
use crate::notepad::settings::CTL_PAD;
use crate::notepad::win::key_down;

const SC_MINIMIZE: u32 = 0xF020;
const SC_MAXIMIZE: u32 = 0xF030;
const SC_RESTORE: u32 = 0xF120;
const SC_CLOSE: u32 = 0xF060;

impl App {
    /// WM_KEYDOWN.
    pub fn key(&mut self, vk: u32) -> Next {
        if self.modal {
            return Next::None;
        }
        if vk == 0x1B && self.drag == Drag::Tab {
            self.cancel_tab_drag();
            let _ = unsafe { ReleaseCapture() };
            return Next::None;
        }
        let ctrl = unsafe { key_down(0x11) };
        let shift = unsafe { key_down(0x10) };
        let alt = unsafe { key_down(0x12) };
        if self.overlay.is_some() {
            if let Some(n) = self.overlay_key(vk) {
                if !ctrl || !matches!(n, Next::None) || self.overlay.is_none() || vk == 0x11 || matches!(vk, 0x41 | 0x43 | 0x56 | 0x58 | 0x59 | 0x5A | 0x08 | 0x2E | 0x25 | 0x27) {
                    return n;
                }
            }
            if ctrl && vk != 0x11 {
                self.close_overlay();
            }
        }
        if self.diff.is_some() && vk == 0x1B && !ctrl {
            self.diff = None;
            self.inval();
            return Next::None;
        }
        // The find bar: the usual text keys work in both boxes; the rest are commands as always.
        if self.find.open && self.pill_focus && !self.settings_open && self.find_edit(|id, s| crate::text_edit::key(id, s, vk as u16, 400)) {
            return Next::None;
        }
        if ctrl && !alt {
            let id = match (vk, shift) {
                (0x4E, _) => 1001,         // N
                (0x4F, _) => 1002,         // O
                (0x53, false) => 1003,     // S
                (0x53, true) => 1004,      // Shift+S
                (0x57, _) => return Next::CloseTab(self.active), // W
                (0xBC, _) => 1006,         // ,
                (0x5A, false) => 1008,     // Z
                (0x5A, true) | (0x59, _) => 1018, // Shift+Z, Y
                (0x58, false) => 1009,     // X
                (0x58, true) => 1044,      // Shift+X: strikethrough
                (0x43, _) => 1010,         // C
                (0x56, _) => 1011,         // V
                (0x41, _) => 1012,         // A
                (0x4D, true) => 1013,      // Shift+M
                (0x46, true) => 1019,      // Shift+F: focus mode
                (0x45, true) => 1022,      // Shift+E: export
                (0x4B, _) => 1020,         // K: command palette
                (0x50, false) => 1021,     // P: quick switcher
                (0x50, true) => 1060,      // Shift+P: print
                (0x44, _) => 1025,         // D: compare with the file on disk
                (0x46, _) => 1016,         // F
                (0x48, _) => 1017,         // H
                (0x47, _) => 1046,         // G: go to line
                (0x09, _) => {
                    self.step_tab(shift);
                    return Next::None;
                }
                (0x42, false) => {
                    self.fmt(0); // B
                    return Next::None;
                }
                (0x49, false) => {
                    self.fmt(1); // I
                    return Next::None;
                }
                (0x45, false) => {
                    self.fmt(3); // E: code
                    return Next::None;
                }
                (0x4C, false) => 1030,     // L: link
                (0x4C, true) => 1036,      // Shift+L: checklist
                (0x54, false) => 1045,     // T: choose a theme
                // Zoom: Ctrl+= / Ctrl++ / numpad +, Ctrl+- / numpad -, Ctrl+0 / numpad 0.
                (0xBB | 0x6B, _) | (0xBD | 0x6D, _) | (0x30 | 0x60, _) if self.is_editor() => {
                    self.zoom_by(match vk {
                        0xBB | 0x6B => 1,
                        0xBD | 0x6D => -1,
                        _ => 0,
                    });
                    return Next::None;
                }
                _ => 0,
            };
            if id != 0 {
                return Next::Cmd(id);
            }
        }
        // Settings is open: normal keys (without Ctrl/Alt) belong to it, Esc included.
        if self.settings_open {
            if let Some(n) = self.settings_key(vk, ctrl, alt) {
                return n;
            }
        }
        if vk == 0x1B {
            if self.find.open {
                self.find_close();
            }
            return Next::None;
        }
        if vk == 0x74 && self.editing() {
            return Next::Cmd(1047); // F5: time and date
        }
        if vk == 0x72 {
            self.find_step(!shift); // F3
            return Next::None;
        }
        if self.find.open && self.pill_focus {
            match vk {
                0x0D if self.find.focus_repl => self.replace_one(),
                0x0D => self.find_step(!shift),
                0x09 => self.find.switch_field(),
                _ => return Next::None,
            }
            self.caret_on = true;
            self.inval();
            return Next::None;
        }
        if !self.editing() {
            if self.view == crate::notepad::app::View::Preview {
                let step = px(self.dpi, 48);
                let page = (self.geo.preview.h() - step).max(step);
                let max = self.pcache.as_ref().map_or(0, |c| (c.layout.h - self.geo.preview.h()).max(0));
                if let Some(d) = self.doc_mut() {
                    let next = match vk {
                        0x26 => (d.pscroll - step).clamp(0, max),
                        0x28 => (d.pscroll + step).clamp(0, max),
                        0x21 => (d.pscroll - page).clamp(0, max),
                        0x22 => (d.pscroll + page).clamp(0, max),
                        0x24 => 0,
                        0x23 => max,
                        _ => return Next::None,
                    };
                    if next != d.pscroll {
                        d.pscroll = next;
                        self.inval();
                    }
                }
            }
            return Next::None;
        }
        match vk {
            0x25 | 0x27 => {
                self.apply(|b| b.move_h(vk == 0x27, ctrl, shift));
            }
            0x26 | 0x28 => {
                self.step_lines(vk == 0x26, 1, shift);
            }
            0x21 | 0x22 => {
                let n = self.page_lines() as usize;
                self.step_lines(vk == 0x21, n, shift);
            }
            0x24 | 0x23 => {
                let end = vk == 0x23;
                self.apply(|b| if ctrl { b.doc_edge(end, shift) } else { b.line_edge(end, shift) });
            }
            0x08 => {
                self.apply(|b| if ctrl { b.delete_word(true) } else { b.backspace() });
            }
            0x2E => {
                self.apply(|b| if ctrl { b.delete_word(false) } else { b.delete() });
            }
            0x0D if !ctrl => {
                self.smart_newline();
            }
            0x09 if !ctrl => {
                let multi = self.doc().and_then(|d| d.buf.sel()).is_some_and(|(a, b)| a.line != b.line);
                self.apply(|b| if multi || shift { b.indent(shift) } else { b.insert("\t", true) });
            }
            _ => {}
        }
        Next::None
    }

    /// Edit the text in the focused box of the find bar. True = the key was for that box.
    fn find_edit(&mut self, f: impl FnOnce(&'static str, &mut String) -> bool) -> bool {
        let old = self.find.query.clone();
        let used = if self.find.focus_repl { f("notepad-with", &mut self.find.repl) } else { f("notepad-find", &mut self.find.query) };
        if self.find.query != old {
            self.find.mark_stale();
            self.find_live();
        }
        if used {
            self.caret_on = true;
            self.inval();
        }
        used
    }

    /// Lines per editor page (PgUp/PgDn).
    fn page_lines(&mut self) -> usize {
        let lh = self.with_editor(|cv_m| cv_m.1.lh).unwrap_or(20);
        ((self.geo.editor.h() / lh.max(1)) - 1).max(1) as usize
    }

    /// Smart Enter in Markdown: auto-continue lists (`- `, `* `, `+ `, `1. `, `- [ ] `) and exit empty list items.
    fn smart_newline(&mut self) {
        if self.cfg.smart_edit {
            let info = self.doc().and_then(|d| {
                if !d.is_markdown() || d.buf.sel().is_some() {
                    return None;
                }
                let cur = d.buf.cur;
                let line = d.buf.lines.get(cur.line)?;
                let cont = list_continuation(line, cur.col)?;
                Some((cur.line, line.len(), cont))
            });
            if let Some((li, line_len, cont)) = info {
                match cont {
                    ListCont::Exit => {
                        self.apply(|b| b.replace_range(Pos::new(li, 0), Pos::new(li, line_len), ""));
                        return;
                    }
                    ListCont::Next(prefix) => {
                        let ins = format!("\n{prefix}");
                        self.apply(|b| b.insert(&ins, false));
                        return;
                    }
                }
            }
        }
        self.apply(|b| b.newline());
    }

    /// Auto-wrap selected text when typing `*`, `` ` ``, `(`, `[`, or `"`.
    fn smart_wrap(&mut self, ch: char) -> bool {
        if !self.cfg.smart_edit {
            return false;
        }
        let pair = match ch {
            '*' => ("*", "*"),
            '`' => ("`", "`"),
            '(' => ("(", ")"),
            '[' => ("[", "]"),
            '"' => ("\"", "\""),
            _ => return false,
        };
        let has_sel = self.doc().and_then(|d| d.buf.sel()).is_some_and(|(a, b)| a != b);
        if !has_sel {
            return false;
        }
        self.apply(|b| {
            let Some((a, e)) = b.sel() else { return };
            let inner = b.sel_text();
            let wrapped = format!("{}{}{}", pair.0, inner, pair.1);
            b.replace_range(a, e, &wrapped);
            // Keep the inner text selected for easy chained wrapping (e.g. **bold**).
            let end_line = b.cur.line;
            let end_col = b.cur.col.saturating_sub(pair.1.len());
            b.set_sel(Pos::new(a.line, a.col + pair.0.len()), Pos::new(end_line, end_col));
        });
        true
    }

    /// WM_CHAR. Control characters are dropped (`key` has handled them).
    pub fn chr(&mut self, c: u16) -> Next {
        if self.modal {
            return Next::None;
        }
        let ch = if (0xD800..0xDC00).contains(&c) {
            self.pending = c;
            return Next::None;
        } else if (0xDC00..0xE000).contains(&c) {
            let hi = std::mem::take(&mut self.pending);
            if hi == 0 {
                return Next::None;
            }
            char::from_u32(0x10000 + (((hi as u32) - 0xD800) << 10) + ((c as u32) - 0xDC00))
        } else {
            char::from_u32(c as u32)
        };
        // An open overlay (Theme/Font/UI Font picker, Command Palette, etc.) takes typed characters even over Settings.
        if let Some(ch) = ch {
            if !ch.is_control() {
                let mut b = [0u8; 4];
                let s: &str = ch.encode_utf8(&mut b);
                if self.overlay_chr(s) {
                    return Next::None;
                }
            }
        }
        // Settings is open: characters go to its search box, not to the editor.
        if self.settings_open {
            if !unsafe { key_down(0x11) } && !unsafe { key_down(0x12) } {
                self.settings_type(c);
            }
            return Next::None;
        }
        if self.overlay.is_none() && self.find.open && self.pill_focus {
            self.find_edit(|id, s| crate::text_edit::typed(id, s, c, 400));
            return Next::None;
        }
        let Some(ch) = ch else { return Next::None };
        if ch.is_control() {
            return Next::None;
        }
        if self.editing() && self.smart_wrap(ch) {
            return Next::None;
        }
        let mut b = [0u8; 4];
        let s: &str = ch.encode_utf8(&mut b);
        if self.editing() || self.is_welcome() {
            let s = s.to_string();
            self.apply(|buf| buf.insert(&s, true));
        }
        Next::None
    }

    /// Runs `f` with a canvas and the editor's metrics (to measure outside a paint).
    pub fn with_editor<T>(&mut self, f: impl FnOnce((&Canvas, &editor::Metrics, &crate::notepad::doc::Doc)) -> T) -> Option<T> {
        let dc = unsafe { GetDC(Some(self.hwnd)) };
        let dpi = self.dpi;
        let zd = self.zdpi();
        let lay = editor::Layout::from_app(&self.cfg, self.focus, self.view == crate::notepad::app::View::Split, dpi);
        let live_md = self.cfg.live_md;
        let out = {
            // The editor font uses the zoomed DPI, the same as when painting.
            let mut cx = Ctx { cv: Canvas::new(dc), th: &self.th, dpi: zd, fonts: &mut self.fonts, hits: Vec::new() };
            let font = cx.font(&self.cfg.font, self.cfg.font_size, 400, false);
            match self.tabs.get(self.active) {
                Some(crate::notepad::app::Tab::Doc(d)) => {
                    let mut m = editor::metrics(&cx.cv, font, px(dpi, self.cfg.pad), lay);
                    m.markdown = d.is_markdown() && live_md;
                    Some(f((&cx.cv, &m, d)))
                }
                _ => None,
            }
        };
        unsafe { ReleaseDC(Some(self.hwnd), dc) };
        out
    }

    /// Runs `f` with a canvas and mutable access to the active document (for scrolling outside paint).
    fn with_editor_mut<T>(&mut self, f: impl FnOnce(&Canvas, &editor::Metrics, &mut crate::notepad::doc::Doc) -> T) -> Option<T> {
        let dc = unsafe { GetDC(Some(self.hwnd)) };
        let dpi = self.dpi;
        let zd = self.zdpi();
        let lay = editor::Layout::from_app(&self.cfg, self.focus, self.view == crate::notepad::app::View::Split, dpi);
        let live_md = self.cfg.live_md;
        let out = {
            let mut cx = Ctx { cv: Canvas::new(dc), th: &self.th, dpi: zd, fonts: &mut self.fonts, hits: Vec::new() };
            let font = cx.font(&self.cfg.font, self.cfg.font_size, 400, false);
            match self.tabs.get_mut(self.active) {
                Some(crate::notepad::app::Tab::Doc(d)) => {
                    let mut m = editor::metrics(&cx.cv, font, px(dpi, self.cfg.pad), lay);
                    m.markdown = d.is_markdown() && live_md;
                    Some(f(&cx.cv, &m, d))
                }
                _ => None,
            }
        };
        unsafe { ReleaseDC(Some(self.hwnd), dc) };
        out
    }

    fn drag_scroll_ed(&mut self, y: i32) {
        let Some(sb) = self.scroll_ed else { return };
        let target = sb.pos_for_drag(y, self.scroll_grab);
        let r = self.geo.editor;
        self.with_editor_mut(|cv, m, d| editor::set_scroll_pos(cv, d, m, r, target));
        self.follow = false;
        self.inval();
    }

    fn drag_scroll_pv(&mut self, y: i32) {
        let Some(sb) = self.scroll_pv else { return };
        let target = sb.pos_for_drag(y, self.scroll_grab).clamp(0, sb.max);
        if let Some(d) = self.doc_mut() {
            d.pscroll = target;
        }
        self.follow = false;
        self.inval();
    }

    /// The caret goes `n` lines up or down as they are on the screen, also through one line that is wrapped.
    fn step_lines(&mut self, up: bool, n: usize, shift: bool) {
        let r = self.geo.editor;
        let before = self.doc().map(|d| (d.buf.cur, d.buf.sel().is_some()));
        let goal = self.goal_x.filter(|(p, _)| before.is_some_and(|(cur, _)| cur == *p)).map(|(_, x)| x);
        if let Some((p, x)) = self.with_editor(|(cv, m, d)| editor::step(cv, d, m, r, up, n, goal)) {
            if let Some((cur, had_sel)) = before {
                // At the very top or bottom visual line with no selection to collapse: stay still without jumping.
                if p == cur && (shift || !had_sel) {
                    self.goal_x = Some((p, x));
                    return;
                }
            }
            self.apply(|b| b.move_to(p, shift));
            self.goal_x = Some((p, x));
        }
    }

    fn pos_at(&mut self, x: i32, y: i32) -> Option<Pos> {
        let r = self.geo.editor;
        self.with_editor(|(cv, m, d)| editor::pos_at(cv, d, m, r, x, y))
    }

    /// WM_MBUTTONDOWN: middle-clicking a tab closes it cleanly.
    pub fn middle_click(&mut self, x: i32, y: i32) -> Next {
        if self.modal || self.settings_open || self.overlay.is_some() {
            return Next::None;
        }
        match hit_at(&self.hits, x, y) {
            Some(Hit::Tab(i) | Hit::TabClose(i)) => Next::CloseTab(i),
            _ => Next::None,
        }
    }

    /// WM_LBUTTONDOWN and WM_LBUTTONDBLCLK.
    pub fn click_down(&mut self, x: i32, y: i32, dbl: bool) -> Next {
        if self.modal {
            return Next::None;
        }
        let shift = unsafe { key_down(0x10) };
        if self.diff.is_some() {
            if let Some(Hit::Diff(k)) = hit_at(&self.hits, x, y) {
                return self.diff_click(k);
            }
        }
        if self.overlay.is_some() {
            match hit_at(&self.hits, x, y) {
                Some(Hit::Ov(i)) => return if i == usize::MAX { Next::None } else { self.overlay_pick(i) },
                _ => self.close_overlay(),
            }
        }
        match hit_at(&self.hits, x, y) {
            Some(Hit::Min) => return Next::Sys(SC_MINIMIZE),
            Some(Hit::Max) => {
                let z = unsafe { IsZoomed(self.hwnd) }.as_bool();
                return Next::Sys(if z { SC_RESTORE } else { SC_MAXIMIZE });
            }
            Some(Hit::Close) => return Next::Sys(SC_CLOSE),
            Some(Hit::Tab(i)) => {
                let tab_l = self.tab_strip_x0 + i as i32 * self.tab_strip_w - self.tab_scroll;
                self.activate(i);
                let mut pt = POINT::default();
                let mut wr = RECT::default();
                let _ = unsafe { GetCursorPos(&mut pt) };
                let _ = unsafe { GetWindowRect(self.hwnd, &mut wr) };
                self.drag = Drag::Tab;
                self.tab_drag = Some(TabDrag {
                    phase: TabDragPhase::Reorder,
                    grab_x: (x - tab_l).clamp(0, self.tab_strip_w.max(1)),
                    grab_y: (pt.y - wr.top).clamp(8, self.geo.title.h().max(24)),
                    win_grab_x: (pt.x - wr.left).max(0),
                    cursor_x: x,
                    start_x: x,
                    start_y: y,
                    moved: false,
                    guard_until: std::time::Instant::now(),
                });
                unsafe { SetCapture(self.hwnd) };
            }
            Some(Hit::TabClose(i)) => return Next::CloseTab(i),
            Some(Hit::TabScrollLeft) => {
                let step = (self.tab_strip_w * 3 / 2).max(px(self.dpi, 140));
                self.scroll_tabs_by(-step);
            }
            Some(Hit::TabScrollRight) => {
                let step = (self.tab_strip_w * 3 / 2).max(px(self.dpi, 140));
                self.scroll_tabs_by(step);
            }
            Some(Hit::NewTab) => return Next::Cmd(1001),
            Some(Hit::Menu(k)) => return Next::Menu(k),
            Some(Hit::Fmt(k)) => self.fmt(k),
            Some(Hit::ViewMode(m)) => {
                use crate::notepad::app::View;
                self.set_view(match m {
                    1 => View::Split,
                    2 => View::Preview,
                    _ => View::Edit,
                });
            }
            Some(Hit::Outline) => return Next::Cmd(1062),
            Some(Hit::Status(k)) => self.status_click(k),
            Some(Hit::Lines) => self.toggle_numbers(),
            Some(Hit::Task(n)) => self.toggle_task(n),
            Some(Hit::Settings) => self.open_settings(),
            Some(Hit::SettingsBody) => {}
            Some(Hit::SettingsClose) => {
                self.settings_open = false;
                self.inval();
            }
            Some(Hit::Find(k)) => self.find_click(k),
            Some(Hit::Welcome(0)) => {
                if let Some(d) = self.doc_mut() {
                    d.typed = true;
                }
                self.relayout();
                self.inval();
            }
            Some(Hit::Welcome(1)) => return Next::Cmd(1002),
            Some(Hit::Welcome(_)) => self.toggle_preview(),
            Some(Hit::Recent(i)) => {
                if let Some(p) = self.recent.get(i) {
                    return Next::Open(p.clone());
                }
            }
            Some(Hit::Nav(i)) => {
                self.nav = i;
                self.settings_q.clear();
                self.settings_scroll = 0;
                self.settings_sel = 0;
                self.inval();
            }
            Some(Hit::Ctl(id)) if id == CTL_PAD => {
                self.drag = Drag::Pad;
                self.drag_to(x, y);
                unsafe { SetCapture(self.hwnd) };
            }
            Some(Hit::Ctl(id)) => return self.settings_click(id),
            Some(Hit::Divider) => {
                self.drag = Drag::Divider;
                unsafe { SetCapture(self.hwnd) };
            }
            Some(Hit::VScroll) => {
                if let Some(sb) = self.scroll_ed {
                    if sb.thumb.has(x, y) {
                        self.scroll_grab = y - sb.thumb.t;
                    } else {
                        self.scroll_grab = sb.thumb.h() / 2;
                        self.drag_scroll_ed(y);
                    }
                    self.drag = Drag::VScroll;
                    unsafe { SetCapture(self.hwnd) };
                    self.inval();
                }
            }
            Some(Hit::PScroll) => {
                if let Some(sb) = self.scroll_pv {
                    if sb.thumb.has(x, y) {
                        self.scroll_grab = y - sb.thumb.t;
                    } else {
                        self.scroll_grab = sb.thumb.h() / 2;
                        self.drag_scroll_pv(y);
                    }
                    self.drag = Drag::PScroll;
                    unsafe { SetCapture(self.hwnd) };
                    self.inval();
                }
            }
            Some(Hit::Editor) => {
                self.pill_focus = false;
                if let Some(p) = self.pos_at(x, y) {
                    if dbl {
                        self.apply(|b| b.select_word(p));
                    } else {
                        self.apply(|b| b.move_to(p, shift));
                        self.drag = Drag::Select;
                        unsafe { SetCapture(self.hwnd) };
                    }
                }
            }
            _ => {}
        }
        Next::None
    }

    /// Cancel an active tab drag safely (WM_CAPTURECHANGED / Esc).
    pub fn cancel_tab_drag(&mut self) {
        if self.drag == Drag::Tab {
            self.drag = Drag::None;
        }
        if self.tab_drag.take().is_some() {
            self.inval();
        }
    }

    /// Start the ~120 ms smooth neighbor-slide timer if not already running.
    pub fn start_tab_anim(&mut self) {
        if !self.tab_anim_on {
            self.tab_anim_on = true;
            self.tab_slide_tick = std::time::Instant::now();
            unsafe {
                let _ = SetTimer(Some(self.hwnd), TIMER_TAB_ANIM, 16, None);
            }
        }
    }

    /// Advance smooth (~120 ms) neighbor tab slide animation; stops timer at 0.0% idle CPU when settled.
    pub fn tick_tab_anim(&mut self) {
        let now = std::time::Instant::now();
        let dt = now.duration_since(self.tab_slide_tick).as_secs_f32().clamp(0.001, 0.05);
        self.tab_slide_tick = now;
        let factor = (-dt * 24.0).exp();
        let mut any = false;
        for off in &mut self.tab_slide {
            *off *= factor;
            if off.abs() < 0.5 {
                *off = 0.0;
            } else {
                any = true;
            }
        }
        if !any {
            self.tab_anim_on = false;
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_TAB_ANIM);
            }
        }
        self.inval_rect(self.geo.title);
    }

    /// What is being dragged: the selection, the preview's divider, the padding slider, or a live 3-phase tab drag.
    fn drag_to(&mut self, x: i32, y: i32) -> Next {
        match self.drag {
            Drag::Select => {
                if let Some(p) = self.pos_at(x, y) {
                    self.apply(|b| b.move_to(p, true));
                }
            }
            Drag::Divider => {
                let c = self.geo.content;
                let s = ((x - c.l) * 100 / c.w().max(1)).clamp(20, 80);
                if s != self.cfg.split {
                    self.cfg.split = s;
                    self.pcache = None;
                    self.relayout();
                    self.inval();
                }
            }
            Drag::Pad => {
                if let Some(v) = self.pad_at(x) {
                    if v != self.cfg.pad {
                        self.cfg.pad = v;
                        self.inval();
                    }
                }
            }
            Drag::Tab => {
                let Some(mut td) = self.tab_drag else { return Next::None };
                let cfg = crate::notepad::app::TabStripConfig::browser_like();
                td.update_motion(x, y, self.dpi, &cfg);
                let mut pt = POINT::default();
                let _ = unsafe { GetCursorPos(&mut pt) };

                // If a 1-tab window starts dragging its sole tab, enter Phase 2 (DetachedWindow) immediately!
                if td.phase == TabDragPhase::Reorder && self.tabs.len() <= 1 && td.moved {
                    let mut wr = RECT::default();
                    if unsafe { GetWindowRect(self.hwnd, &mut wr) }.is_ok() {
                        // Restore if maximized so moving the window works cleanly.
                        if unsafe { IsZoomed(self.hwnd) }.as_bool() {
                            let _ = unsafe {
                                windows::Win32::UI::WindowsAndMessaging::ShowWindow(
                                    self.hwnd,
                                    windows::Win32::UI::WindowsAndMessaging::SW_RESTORE,
                                )
                            };
                            td.win_grab_x = self.tab_strip_x0 + td.grab_x;
                            td.grab_y = px(self.dpi, 20);
                        } else {
                            td.win_grab_x = (pt.x - wr.left).max(0);
                            td.grab_y = (pt.y - wr.top).clamp(8, self.geo.title.h().max(24));
                        }
                    }
                    td.phase = TabDragPhase::Detached;
                }

                match td.phase {
                    TabDragPhase::Reorder => {
                        if td.should_tear_off(y, self.geo.title.t, self.geo.title.b, self.tabs.len(), self.dpi, &cfg) {
                            self.tab_drag = Some(td);
                            return Next::DetachTab {
                                idx: self.active,
                                grab_x: td.grab_x,
                                grab_y: td.grab_y,
                                sx: pt.x,
                                sy: pt.y,
                            };
                        }
                        // Phase 1: 1:1 follow + smooth neighbor slide when crossing neighbor midpoint.
                        let tw = self.tab_strip_w.max(1);
                        let tx0 = self.tab_strip_x0;
                        let tx1 = self.tab_strip_x1;
                        if self.tab_scroll_max > 0 {
                            let edge = px(self.dpi, 22);
                            let pan = px(self.dpi, 14);
                            if x < tx0 + edge && self.tab_scroll > 0 {
                                self.tab_scroll = (self.tab_scroll - pan).max(0);
                            } else if x > tx1 - edge && self.tab_scroll < self.tab_scroll_max {
                                self.tab_scroll = (self.tab_scroll + pan).min(self.tab_scroll_max);
                            }
                        }
                        let float_l = td.float_left().clamp(tx0, (tx1 - tw).max(tx0));
                        let drag_mid = float_l + tw / 2;
                        let from = self.active;
                        let n = self.tabs.len();
                        let mut target = from;
                        if from + 1 < n {
                            let right_mid = tx0 + (from + 1) as i32 * tw - self.tab_scroll + tw / 2;
                            if drag_mid >= right_mid {
                                target = from + 1;
                            }
                        }
                        if target == from && from > 0 {
                            let left_mid = tx0 + (from - 1) as i32 * tw - self.tab_scroll + tw / 2;
                            if drag_mid <= left_mid {
                                target = from - 1;
                            }
                        }
                        if target != from {
                            self.tab_slide.resize(n, 0.0);
                            let t = self.tabs.remove(from);
                            self.tabs.insert(target, t);
                            let s = self.tab_slide.remove(from);
                            self.tab_slide.insert(target, s);
                            // Neighbor moved into `from`; animate it smoothly from its old slot `target`.
                            self.tab_slide[from] += if target > from { tw as f32 } else { -(tw as f32) };
                            self.active = target;
                            self.start_tab_anim();
                        }
                        self.tab_drag = Some(td);
                        self.inval_rect(self.geo.title);
                    }
                    TabDragPhase::Detached => {
                        // Phase 2: Move entire 1-tab window 1:1 with cursor in real time!
                        let (nx, ny) = td.detached_window_origin(pt.x, pt.y);
                        let _ = unsafe {
                            SetWindowPos(self.hwnd, None, nx, ny, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE)
                        };
                        self.tab_drag = Some(td);
                        // Phase 3: Live magnetic re-attach when cursor enters another Notepad window's tab bar!
                        if !td.is_guarded() {
                            if let Some(target) = crate::notepad::find_other_tabbar_at(self.hwnd, pt.x, pt.y) {
                                return Next::AttachTab {
                                    idx: 0,
                                    target,
                                    grab_x: td.grab_x,
                                    grab_y: td.grab_y,
                                    sx: pt.x,
                                    sy: pt.y,
                                };
                            }
                        }
                    }
                }
            }
            Drag::VScroll => self.drag_scroll_ed(y),
            Drag::PScroll => self.drag_scroll_pv(y),
            Drag::None => {}
        }
        Next::None
    }

    /// WM_LBUTTONUP.
    pub fn click_up(&mut self, x: i32, y: i32) -> Next {
        if self.drag != Drag::None {
            let was = self.drag;
            let _ = self.drag_to(x, y);
            if was == Drag::Pad {
                config::set("editor", "padding", &self.cfg.pad.to_string());
            }
            self.drag = Drag::None;
            self.tab_drag = None;
            let _ = unsafe { ReleaseCapture() };
            if matches!(was, Drag::VScroll | Drag::PScroll | Drag::Tab) {
                self.inval();
            }
        }
        Next::None
    }

    /// WM_MOUSEMOVE. Returns a live `Next` action for Phase 2/3 tab detach or re-attach while LMB is held.
    pub fn motion(&mut self, x: i32, y: i32) -> Next {
        if self.drag != Drag::None {
            self.drag_to(x, y)
        } else {
            let h = hit_at(&self.hits, x, y);
            self.set_hover(h);
            Next::None
        }
    }

    /// WM_MOUSELEAVE.
    pub fn leave(&mut self) {
        self.tracking = false;
        self.set_hover(None);
    }

    fn scroll_tabs_by(&mut self, dx: i32) {
        if self.tab_scroll_max <= 0 || dx == 0 {
            return;
        }
        let next = (self.tab_scroll + dx).clamp(0, self.tab_scroll_max);
        if next != self.tab_scroll {
            self.tab_scroll = next;
            self.tab_follow = false;
            self.inval_rect(self.geo.title);
        }
    }

    /// WM_MOUSEWHEEL. `x`, `y` are client coordinates; `delta` is a multiple of 120 (or smaller on precision touchpads).
    pub fn wheel(&mut self, x: i32, y: i32, delta: i32, ctrl: bool, shift: bool) {
        // An open overlay (Theme/Font/UI Font picker, Command Palette, etc.) scrolls first even over Settings.
        if self.overlay.is_some() {
            self.overlay_wheel(delta);
            return;
        }
        // Settings is open: the wheel scrolls its list, it doesn't zoom or scroll the editor.
        if self.settings_open {
            self.settings_wheel(delta);
            return;
        }
        if self.diff.is_some() {
            self.diff_wheel(delta);
            return;
        }
        // Scroll the tab strip horizontally when the wheel is used over the title bar.
        if self.geo.title.has(x, y) && self.tab_scroll_max > 0 && delta != 0 {
            let step = (-delta * px(self.dpi, 84) / 120).clamp(-480, 480);
            let step = if step == 0 { -delta.signum() * px(self.dpi, 28) } else { step };
            self.scroll_tabs_by(step);
            return;
        }
        // Ctrl+wheel: zooms the document, one step per notch.
        if ctrl && self.is_editor() {
            if delta != 0 {
                self.zoom_by(delta.signum());
            }
            return;
        }
        let g = self.geo;
        let dpi = self.dpi;
        if g.preview.has(x, y) {
            let max = self.pcache.as_ref().map_or(i32::MAX, |c| (c.layout.h - g.preview.h()).max(0));
            let Some(d) = self.doc_mut() else { return };
            d.pscroll = (d.pscroll - delta * px(dpi, 48) / 120).clamp(0, max);
            self.follow = false;
            self.inval();
            return;
        }
        if g.editor.has(x, y) {
            if shift && !self.cfg.wrap {
                self.hwheel(x, y, -delta);
                return;
            }
            if delta == 0 {
                return;
            }
            // Smooth sub-notch accumulator: 3 visual lines per 120-unit wheel notch, preserving
            // fractional precision touchpad deltas cleanly without quantization jitter.
            if (self.wheel_accum > 0 && delta < 0) || (self.wheel_accum < 0 && delta > 0) {
                self.wheel_accum = 0;
            }
            self.wheel_accum += delta * 3;
            let lines = self.wheel_accum / 120;
            if lines != 0 {
                self.wheel_accum -= lines * 120;
                self.with_editor_mut(|cv, m, d| editor::scroll_by(cv, d, m, g.editor, -lines));
                self.follow = false;
                self.inval();
            }
        }
    }

    /// WM_MOUSEHWHEEL (and Shift+wheel when wrap is off): scroll sideways in the tab strip or editor.
    pub fn hwheel(&mut self, x: i32, y: i32, delta: i32) {
        if self.settings_open || self.diff.is_some() || delta == 0 {
            return;
        }
        if self.geo.title.has(x, y) && self.tab_scroll_max > 0 {
            let step = (delta * px(self.dpi, 84) / 120).clamp(-480, 480);
            let step = if step == 0 { delta.signum() * px(self.dpi, 28) } else { step };
            self.scroll_tabs_by(step);
            return;
        }
        if self.cfg.wrap || !self.geo.editor.has(x, y) {
            return;
        }
        let step = (delta * px(self.dpi, 48) / 120).clamp(-400, 400);
        let step = if step == 0 { delta.signum() * px(self.dpi, 16) } else { step };
        if let Some(d) = self.doc_mut() {
            d.xscroll = (d.xscroll + step).max(0);
            self.follow = false;
            self.inval();
        }
    }
}

enum ListCont {
    Exit,
    Next(String),
}

/// Detects Markdown list/task/quote prefix on `line` for smart Enter continuation or auto-exit on empty item.
fn list_continuation(line: &str, col: usize) -> Option<ListCont> {
    let b = line.as_bytes();
    let indent_end = b.iter().take_while(|c| **c == b' ' || **c == b'\t').count();
    let indent = &line[..indent_end];
    let rest = &line[indent_end..];
    let rb = rest.as_bytes();

    // Task list: `- [ ] `, `- [x] `, `* [ ] `, `+ [ ] `
    if matches!(rb.first(), Some(b'-' | b'*' | b'+'))
        && rb.len() >= 6
        && rb[1] == b' '
        && rb[2] == b'['
        && matches!(rb[3], b' ' | b'x' | b'X')
        && rb[4] == b']'
        && rb[5] == b' '
    {
        let pfx_len = indent_end + 6;
        if col < pfx_len {
            return None;
        }
        if line[pfx_len..].trim().is_empty() {
            return Some(ListCont::Exit);
        }
        let bullet = rb[0] as char;
        return Some(ListCont::Next(format!("{indent}{bullet} [ ] ")));
    }

    // Unordered list: `- `, `* `, `+ `
    if matches!(rb.first(), Some(b'-' | b'*' | b'+')) && rb.get(1) == Some(&b' ') {
        let pfx_len = indent_end + 2;
        if col < pfx_len {
            return None;
        }
        if line[pfx_len..].trim().is_empty() {
            return Some(ListCont::Exit);
        }
        let bullet = rb[0] as char;
        return Some(ListCont::Next(format!("{indent}{bullet} ")));
    }

    // Ordered list: `1. ` or `1) `
    let digits = rb.iter().take_while(|c| c.is_ascii_digit()).count();
    if (1..=9).contains(&digits) && matches!(rb.get(digits), Some(b'.' | b')')) && rb.get(digits + 1) == Some(&b' ') {
        let pfx_len = indent_end + digits + 2;
        if col < pfx_len {
            return None;
        }
        if line[pfx_len..].trim().is_empty() {
            return Some(ListCont::Exit);
        }
        let num = rest[..digits].parse::<u64>().ok()?;
        let sep = rb[digits] as char;
        return Some(ListCont::Next(format!("{indent}{}{sep} ", num + 1)));
    }

    // Blockquote: `> `
    if rb.first() == Some(&b'>') && rb.get(1) == Some(&b' ') {
        let pfx_len = indent_end + 2;
        if col < pfx_len {
            return None;
        }
        if line[pfx_len..].trim().is_empty() {
            return Some(ListCont::Exit);
        }
        return Some(ListCont::Next(format!("{indent}> ")));
    }

    None
}

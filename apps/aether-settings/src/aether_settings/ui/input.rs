//! The keyboard and the mouse.

use super::*;

impl App {
    pub(super) fn focusable(&self, e: usize) -> bool {
        matches!(self.entries.get(e), Some(Entry::Row(..) | Entry::Reset | Entry::Steps))
    }

    /// Toggle search caret focus and run `T_CARET` only while the search box is actually active.
    pub(super) fn set_caret(&mut self, on: bool) {
        if self.caret_on == on {
            if on {
                self.caret_vis = true;
            }
            return;
        }
        self.caret_on = on;
        self.caret_vis = on;
        unsafe {
            if on {
                let _ = SetTimer(Some(self.h), T_CARET, 530, None);
            } else {
                let _ = KillTimer(Some(self.h), T_CARET);
            }
        }
    }

    /// Move focus to the next/previous focusable entry.
    pub(super) fn move_focus(&mut self, down: bool) {
        let n = self.entries.len();
        if n == 0 {
            return;
        }
        self.set_caret(false);
        let mut e = match self.focus {
            None => if down { 0 } else { n - 1 },
            Some(f) if down => (f + 1).min(n - 1),
            Some(f) => f.saturating_sub(1),
        };
        while !self.focusable(e) {
            if down && e + 1 < n {
                e += 1;
            } else if !down && e > 0 {
                e -= 1;
            } else {
                break;
            }
        }
        if self.focusable(e) {
            self.focus = Some(e);
            self.reveal(e);
        }
    }

    pub(super) fn type_char(&mut self, unit: u16) {
        if let Some((e, ref mut buf)) = self.num_edit {
            let ch = char::from_u32(unit as u32).unwrap_or('\0');
            if ch.is_ascii_digit() || (ch == '-' && buf.is_empty()) {
                if buf.len() < 6 {
                    buf.push(ch);
                }
            }
            let _ = e;
            return;
        }
        if self.hs_field != 0 {
            let ch = char::from_u32(unit as u32).unwrap_or('\0');
            if !ch.is_control() {
                if self.hs_field == 1 && self.hs_ssid.chars().count() < 32 {
                    self.hs_ssid.push(ch);
                    self.hs_dirty = true;
                } else if self.hs_field == 2 && self.hs_pass.chars().count() < 63 {
                    self.hs_pass.push(ch);
                    self.hs_dirty = true;
                }
            }
            return;
        }
        if let (Some((e, _)), Some(pk)) = (self.drop, &mut self.picker) {
            if crate::text_edit::typed(PLACE_BOX, &mut pk.q, unit, 60) {
                pk.fill();
                self.drop = Some((e, 0));
            }
            return;
        }
        if self.near_types() {
            return self.near_char(unit);
        }
        self.set_caret(true);
        if !(unit == b' ' as u16 && self.search.is_empty()) && crate::text_edit::typed("settings", &mut self.search, unit, SEARCH_MAX) {
            self.rebuild();
        }
    }

    /// Space goes to the search box or inline text fields while typing.
    pub(super) fn space_types(&self) -> bool {
        self.hs_field != 0 || self.num_edit.is_some() || (self.caret_on && self.searching()) || self.near_types() || (self.drop.is_some() && self.picker.is_some())
    }

    pub(super) fn key(&mut self, vk: u16) -> bool {
        // SAFETY: GetKeyState has no side effects.
        let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
        let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
        self.kb_focus = true;
        if let Some((_, ref mut buf)) = self.num_edit {
            match VIRTUAL_KEY(vk) {
                VK_RETURN => { self.commit_num_edit(); return true; }
                VK_ESCAPE => { self.num_edit = None; return true; }
                VK_BACK => { buf.pop(); return true; }
                _ => return false,
            }
        }
        if self.hs_field != 0 {
            match VIRTUAL_KEY(vk) {
                VK_RETURN => { self.save_hotspot_draft(); return true; }
                VK_ESCAPE => { self.hs_field = 0; return true; }
                VK_TAB => { self.hs_field = if self.hs_field == 1 { 2 } else { 1 }; return true; }
                VK_BACK => {
                    if self.hs_field == 1 { self.hs_ssid.pop(); self.hs_dirty = true; }
                    else if self.hs_field == 2 { self.hs_pass.pop(); self.hs_dirty = true; }
                    return true;
                }
                _ => return false,
            }
        }
        if self.drop.is_some() && self.picker.is_some() {
            return self.picker_key(vk);
        }
        if self.near_types() && self.near_key(vk) {
            return true;
        }
        if let Some(e) = self.focus.filter(|_| self.drop.is_none() && !self.caret_on) {
            if self.near_walk(e, vk) {
                return true;
            }
        }
        if let Some((e, o)) = self.drop {
            let n = self.drop_items(e).map_or(1, |(l, _)| l.len());
            match VIRTUAL_KEY(vk) {
                VK_DOWN => self.drop = Some((e, (o + 1).min(n - 1))),
                VK_UP => self.drop = Some((e, o.saturating_sub(1))),
                VK_RETURN | VK_SPACE => self.pick_drop(o),
                _ => self.drop = None,
            }
            return true;
        }
        let edits = self.caret_on
            || (ctrl && vk == b'V' as u16)
            || (self.searching() && (VIRTUAL_KEY(vk) == VK_BACK || (ctrl && vk == b'A' as u16)));
        if ctrl && !shift && !edits && vk == b'Z' as u16 {
            if let Some((sec, key, _)) = self.store.undo_last() {
                let _ = model::notify_shell();
                self.rebuild();
                self.set_status(format!("Undid change to {sec}.{key}"), true);
                return true;
            }
        }
        if edits {
            let old = self.search.clone();
            if crate::text_edit::key("settings", &mut self.search, vk, SEARCH_MAX) {
                self.set_caret(true);
                if self.search != old {
                    self.rebuild();
                }
                return true;
            }
        }
        match VIRTUAL_KEY(vk) {
            VK_F1 => self.help(),
            VK_TAB if ctrl => {
                let (all, at) = self.nav();
                let n = all.len();
                self.set_page(all[if shift { at + n - 1 } else { at + 1 } % n]);
            }
            VK_PRIOR if ctrl => {
                let (all, at) = self.nav();
                self.set_page(all[at.saturating_sub(1)]);
            }
            VK_NEXT if ctrl => {
                let (all, at) = self.nav();
                self.set_page(all[(at + 1).min(all.len() - 1)]);
            }
            VK_PRIOR => self.scroll_by(-self.view_h() * 0.85),
            VK_NEXT => self.scroll_by(self.view_h() * 0.85),
            VK_DOWN => self.move_focus(true),
            VK_UP => self.move_focus(false),
            VK_TAB => self.move_focus(!shift),
            VK_HOME => {
                self.focus = None;
                self.move_focus(true);
            }
            VK_END => {
                self.focus = None;
                self.move_focus(false);
            }
            VK_LEFT | VK_RIGHT => match self.focus {
                Some(f) if !self.caret_on => self.step_choice(f, if vk == VK_LEFT.0 { -1 } else { 1 }),
                _ => return false,
            },
            VK_SPACE if self.space_types() => return false,
            VK_SPACE | VK_RETURN => match self.focus {
                Some(f) if !self.caret_on => {
                    let combo = matches!(self.entries.get(f), Some(Entry::Row(p, i)) if uses_dropdown(self.item(*p, *i)) && self.store.req_ok(self.item(*p, *i)));
                    if combo { self.open_drop(f) } else { self.activate(f, None) }
                }
                _ if self.searching() => self.move_focus(true),
                _ => return false,
            },
            VK_ESCAPE => {
                if self.searching() {
                    self.search.clear();
                    self.set_caret(false);
                    self.rebuild();
                } else if self.caret_on {
                    self.set_caret(false);
                } else if let Some(up) = self.up() {
                    self.set_page(up);
                } else {
                    // SAFETY: window owned by this thread.
                    unsafe {
                        let _ = PostMessageW(Some(self.h), WM_CLOSE, WPARAM(0), LPARAM(0));
                    }
                }
            }
            _ if ctrl && vk == b'F' as u16 => {
                self.search.clear();
                self.rebuild();
                self.set_caret(true);
            }
            _ => return false,
        }
        true
    }

    pub(super) fn hit(&self, x: f32, y: f32) -> Option<Hit> {
        // Choice options are registered after their row, so search from the end.
        self.hits.borrow().iter().rev().find(|(_, r)| inside(r, x, y)).map(|(h, _)| *h)
    }

    pub(super) fn click(&mut self, x: f32, y: f32) {
        self.kb_focus = false;
        let h = self.hit(x, y);
        if !matches!(h, Some(Hit::Search | Hit::SearchClear(_) | Hit::SearchSuggest(_))) {
            self.set_caret(false);
        }
        if !matches!(h, Some(Hit::NumEdit(_))) && self.num_edit.is_some() {
            self.commit_num_edit();
        }
        if !matches!(h, Some(Hit::HotspotField(_))) {
            self.hs_field = 0;
        }
        match h {
            Some(Hit::Nav(i) | Hit::Link(i)) => {
                if self.narrow() {
                    self.nav_expanded = false;
                }
                self.crumb_open = false;
                self.set_page(i);
            }
            Some(Hit::CrumbOverflow) => {
                self.crumb_open = !self.crumb_open;
                self.kick_anim();
            }
            Some(Hit::CrumbClose) => {
                self.crumb_open = false;
                self.kick_anim();
            }
            Some(Hit::NavToggle) => {
                self.nav_expanded = !self.nav_expanded;
                self.kick_anim();
            }
            Some(Hit::NavClose) => {
                self.nav_expanded = false;
                self.kick_anim();
            }
            Some(Hit::Drop(e)) => {
                self.focus = Some(e);
                self.open_drop(e);
            }
            Some(Hit::DropItem(o)) => self.pick_drop(o),
            Some(Hit::Near(e, id)) => self.near_click(e, id),
            Some(Hit::DropClose) => self.drop = None,
            Some(Hit::Search) if self.picker.is_some() && self.drop.is_some() => {}
            Some(Hit::Search) => {
                if self.narrow() && !self.nav_expanded {
                    self.nav_expanded = true;
                }
                self.set_caret(true);
            }
            Some(Hit::SearchClear(in_card)) => {
                self.search.clear();
                self.set_caret(!in_card);
                self.rebuild();
                self.kick_anim();
            }
            Some(Hit::SearchSuggest(i)) => {
                if let Some(&term) = SEARCH_SUGGESTIONS.get(i) {
                    self.search = term.to_string();
                    self.set_caret(true);
                    self.rebuild();
                    self.kick_anim();
                }
            }
            Some(Hit::Opt(e, o)) => {
                self.focus = Some(e);
                self.activate(e, Some(o));
            }
            Some(Hit::Slider(e, l, r)) => {
                self.focus = Some(e);
                self.drag_slider = Some((e, l, r));
                self.preview_slider_x(e, l, r, x);
                // SAFETY: capture mouse while dragging slider.
                unsafe { let _ = SetCapture(self.h); }
            }
            Some(Hit::NumStep(e, dir)) => {
                self.focus = Some(e);
                if let Some(&Entry::Row(p, i)) = self.entries.get(e) {
                    if let Kind::Slider { min, max, .. } = self.item(p, i).kind {
                        let cur = self.store.slider(self.item(p, i));
                        let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
                        let span = (max - min).max(1);
                        let step = if shift {
                            if span >= 80 { 10 } else { 5 }
                        } else if span >= 80 {
                            5
                        } else {
                            1
                        };
                        let next = (cur + dir * step).clamp(min, max);
                        self.activate(e, Some(next as usize));
                    }
                }
            }
            Some(Hit::NumEdit(e)) => {
                self.focus = Some(e);
                if let Some(&Entry::Row(p, i)) = self.entries.get(e) {
                    if matches!(self.item(p, i).kind, Kind::Slider { .. }) {
                        let cur = self.store.slider(self.item(p, i));
                        self.num_edit = Some((e, cur.to_string()));
                    }
                }
            }
            Some(Hit::NumReset(e)) => {
                self.focus = Some(e);
                if let Some(&Entry::Row(p, i)) = self.entries.get(e) {
                    if let Kind::Slider { def, .. } = self.item(p, i).kind {
                        self.activate(e, Some(def as usize));
                    }
                }
            }
            Some(Hit::HotspotField(f)) => {
                self.sync_hotspot_draft();
                self.hs_field = f;
            }
            Some(Hit::HotspotEye) => {
                self.hs_show_pass = !self.hs_show_pass;
            }
            Some(Hit::HotspotBand(b)) => {
                self.sync_hotspot_draft();
                self.hs_band = b;
                self.hs_dirty = true;
            }
            Some(Hit::HotspotSave) => {
                self.sync_hotspot_draft();
                self.save_hotspot_draft();
            }
            Some(Hit::HotspotRefresh) => {
                self.hs_dirty = false;
                aether_shell_core::quick::hotspot::hotspot_refresh();
                self.set_status("Refreshing Mobile Hotspot status\u{2026}".into(), true);
            }
            Some(Hit::GuidePrev) => {
                let n = self.guide_steps().len().max(1);
                self.guide_step = if self.guide_step == 0 { n - 1 } else { self.guide_step - 1 };
                if let Some(e) = self.guide_target_entry() {
                    self.reveal(e);
                }
                self.kick_anim();
            }
            Some(Hit::GuideNext) => {
                let n = self.guide_steps().len().max(1);
                self.guide_step = (self.guide_step + 1) % n;
                if let Some(e) = self.guide_target_entry() {
                    self.reveal(e);
                }
                self.kick_anim();
            }
            Some(Hit::GuideClose) => {
                self.guide_open = false;
                self.kick_anim();
            }
            Some(Hit::StageScene(sc)) => {
                self.stage_scene = sc;
                self.kick_anim();
            }
            Some(Hit::Row(e)) => {
                self.focus = Some(e);
                let run = matches!(self.entries.get(e), Some(Entry::Row(p, i)) if row_clickable(self.item(*p, *i)));
                if run {
                    self.activate(e, None);
                }
            }
            Some(Hit::Reset) => self.reset(),
            Some(Hit::Step(n)) => self.step_to(n),
            Some(Hit::Help) => self.help(),
            Some(Hit::Status) => {
                if let Some(i) = self.pages.iter().position(|p| p.id == "home") {
                    self.set_page(i);
                }
                self.scroll_by(-1.0e6);
            }
            Some(Hit::Toast) => {
                self.toast_on = false;
                self.kick_anim();
            }
            Some(Hit::Bar) => {
                let (base, way) = self.bar_at.get();
                let ty = base + way * (self.scroll / self.max_scroll().max(1.0));
                // Beside the bar: it comes to the pointer.
                let thumb = self.view_h() - 8.0 - (base - self.top0()) - way;
                self.drag_bar = Some(if y >= ty && y <= ty + thumb { y - ty } else { thumb * 0.5 });
                self.drag_to(y);
                // SAFETY: released when the button goes up.
                unsafe { let _ = SetCapture(self.h); }
            }
            Some(Hit::Update) => {
                let of = |e: &Entry| matches!(e, Entry::Row(p, i) if matches!(self.item(*p, *i).kind, Kind::Action(model::Act::CheckUpdates)));
                if let Some(e) = self.entries.iter().position(of) {
                    self.activate(e, None);
                }
            }
            Some(Hit::Studio) => {
                let msg = model::run_action(model::Act::ArrangeTaskbar);
                if !msg.is_empty() {
                    let ok = !msg.starts_with("Could not ") && !msg.starts_with("Turn on the AetherRS desktop");
                    self.set_status(msg, ok);
                }
            }
            Some(Hit::AppMgrOpt(col, opt)) => {
                match col {
                    0 => {
                        let vals = ["name", "size", "new"];
                        if let Some(&v) = vals.get(opt as usize) {
                            let _ = self.store.set("installed", "sort", Some(v));
                            self.installed_changed();
                            self.kick_anim();
                        }
                    }
                    1 => {
                        let vals = ["all", "C:", "D:", "E:"];
                        if let Some(&v) = vals.get(opt as usize) {
                            let _ = self.store.set("installed", "drive", Some(v));
                            self.installed_changed();
                            self.kick_anim();
                        }
                    }
                    2 => {
                        let vals = ["all", "win32", "msix"];
                        if let Some(&v) = vals.get(opt as usize) {
                            let _ = self.store.set("installed", "cat", Some(v));
                            self.installed_changed();
                            self.kick_anim();
                        }
                    }
                    3 => {
                        self.own(model::Act::InstallAppWinget);
                        self.installed_changed();
                    }
                    _ => {}
                }
            }
            // The window buttons act when the button is released.
            Some(Hit::Min | Hit::Max | Hit::Close) | None => {}
        }
    }

    /// The scrollbar follows the pointer.
    pub(super) fn drag_to(&mut self, y: f32) {
        let (Some(grab), (base, way)) = (self.drag_bar, self.bar_at.get()) else { return };
        self.scroll = ((y - grab - base) / way.max(1.0)).clamp(0.0, 1.0) * self.max_scroll();
        self.scroll_to = self.scroll;
    }

    /// Hand cursor only over clickable elements.
    pub(super) fn hot_clickable(&self) -> bool {
        match self.hot {
            Some(Hit::Row(e)) => matches!(
                self.entries.get(e),
                Some(Entry::Row(p, i)) if row_clickable(self.item(*p, *i)) && self.store.req_ok(self.item(*p, *i))
            ),
            Some(Hit::Search | Hit::DropClose) | None => false,
            _ => true,
        }
    }
}

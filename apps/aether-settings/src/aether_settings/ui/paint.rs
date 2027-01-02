//! The whole window, from the back to the front, and what a screen reader hears.

use super::*;

impl App {
    pub(super) fn paint(&mut self) {
        self.ensure_canvas();
        let (w, h) = self.size();
        self.hits.borrow_mut().clear();
        uia::begin();
        self.moving.set(false);
        let dt = self.painted.elapsed().as_secs_f32();
        self.painted = std::time::Instant::now();
        self.dt.set(if dt > 0.12 { 0.008 } else { dt.max(0.001) });
        let Some((cw, ch)) = self.cv.as_ref().map(|c| (c.w, c.h)) else { return };
        let (r, g, b) = self.pages[self.page].tint;
        let ground = contrast::now().map(|c| contrast::hex(c.ground));
        let tint = (!self.at_home() && !self.searching()).then(|| (r as u32) << 16 | (g as u32) << 8 | b as u32);
        let Some(cv) = &self.cv else { return };
        // Its pixels are only here until the graphics card has them; a new canvas needs them again.
        let old = self.back.take().filter(|b| !b.px.is_empty() || cv.has(b.id));
        let mut back = Backdrop::get(old, cw, ch, self.scale, self.dark, ground, tint);
        cv.begin();
        cv.cover_kept(back.id, &back.px, cw, ch, rf(0.0, 0.0, w, h), 0.0);
        if cv.has(back.id) {
            back.px = Vec::new();
        }
        self.back = Some(back);
        self.draw_sky();
        let overlay_nav = self.narrow() && self.nav_expanded;
        if !overlay_nav {
            self.draw_nav(h);
        }
        self.draw_content(w, h);
        if overlay_nav {
            // Dim content slightly and render the expanded sidebar as a drawer over content.
            self.fill(rf(0.0, 0.0, w, h), 0.0, alpha(rgb(0, 0, 0), if self.dark { 0.32 } else { 0.16 }));
            self.push_hit(Hit::NavClose, rf(NAV_W, 0.0, w, h));
            self.draw_nav(h);
        }
        self.draw_buttons(w);
        self.draw_drop(h);
        self.draw_picker(h);
        self.draw_status(w, h);
        uia::present(self.h, true, self.rail_w(), self.scale, || self.spoken());
        if cfg!(debug_assertions) {
            // For tests: how many pictures there were.
            // SAFETY: own window, a number nobody else uses.
            unsafe { SetWindowLongPtrW(self.h, GWLP_USERDATA, GetWindowLongPtrW(self.h, GWLP_USERDATA) + 1) };
        }
        // The graphics card was reset: everything it held is made again with the next picture.
        if self.cv.as_ref().is_some_and(|cv| !cv.end()) {
            self.cv = None;
            redraw_soon(self.h);
        }
    }

    /// What a screen reader is told: every place that can be used, with its state.
    pub(super) fn spoken(&self) -> Vec<uia::Item> {
        use uia::{id_of, Item as Said, Role};
        let mut out: Vec<Said> = Vec::new();
        for (h, r) in self.hits.borrow().iter() {
            let row = |e: usize| match self.entries.get(e) {
                Some(Entry::Row(p, i)) => Some((*p, *i, self.item(*p, *i))),
                _ => None,
            };
            let here = |e: usize| self.kb_focus && self.focus == Some(e);
            let mut one = Said::new(id_of(h), Role::Button, [r.left, r.top, r.right, r.bottom]);
            match *h {
                Hit::Nav(i) => one.role = Role::Tab(self.nav().0.get(self.nav().1) == Some(&i)),
                Hit::Search => (one.role, one.focused) = (Role::Edit, self.caret_on),
                Hit::SearchClear(_) => one = one.named("Clear search"),
                Hit::SearchSuggest(i) => one = one.named(SEARCH_SUGGESTIONS.get(i).copied().unwrap_or("Search suggestion")),
                Hit::Row(e) => {
                    let Some((p, i, it)) = row(e) else { continue };
                    if matches!(it.kind, Kind::Slider { .. }) {
                        continue;
                    }
                    if let Some(on) = self.switch_on(p, i) {
                        one.role = Role::Switch(on);
                    }
                    if let Kind::Action(a) = it.kind {
                        if let Some(word @ ("Pause" | "Resume")) = action_label(a) {
                            one = one.named(&format!("{}: {}", crate::lang::tr(word), it.title));
                        }
                    }
                    (one.focused, one.enabled) = (here(e), self.store.req_ok(it));
                }
                Hit::Opt(_, 100 | 101) => continue, // the row is the switch
                Hit::Opt(e, CANCEL) => {
                    let Some((_, _, it)) = row(e) else { continue };
                    one = one.named(&format!("{}: {}", crate::lang::tr("Cancel"), it.title));
                }
                Hit::Opt(e, o) => {
                    let Some((_, _, it)) = row(e) else { continue };
                    let now = match &it.kind {
                        Kind::Choice { .. } => Some(self.store.choice(it)),
                        Kind::LiveChoice { id, .. } => Some(model::live_choice_state(*id)),
                        Kind::SmartPreset => Some(model::smart_preset_state(&self.store)),
                        Kind::Gallery => self.in_use,
                        _ => None,
                    };
                    one.role = Role::Choice(now == Some(o));
                }
                Hit::Slider(e, ..) => {
                    let Some((_, _, it)) = row(e) else { continue };
                    let Kind::Slider { min, max, .. } = it.kind else { continue };
                    one = Said { id: id_of(&("slider", e)), ..one }.named(it.title);
                    one.role = Role::Slider(f64::from(self.store.slider(it)), f64::from(min), f64::from(max));
                    (one.focused, one.enabled) = (here(e), self.store.req_ok(it));
                }
                Hit::Near(e, id) => {
                    let Some((role, name)) = self.near_said_of(e, id) else { continue };
                    one.role = role;
                    one.name = name; // names of networks are not translated
                    one.focused = here(e);
                }
                Hit::Min => one = one.named("Minimize"),
                Hit::Max => one = one.named("Maximize"),
                Hit::Close => one = one.named("Close"),
                Hit::NavToggle => one = one.named("Toggle navigation"),
                Hit::Bar | Hit::DropClose | Hit::NavClose | Hit::CrumbClose | Hit::Toast => continue,
                Hit::Drop(_) | Hit::DropItem(_) | Hit::Link(_) | Hit::CrumbOverflow | Hit::Update | Hit::Studio | Hit::AppMgrOpt(..) | Hit::Reset | Hit::Step(_) | Hit::Help | Hit::Status | Hit::StageScene(_) => {}
                Hit::NumStep(_, dir) => one = one.named(if dir < 0 { "Decrease value" } else { "Increase value" }),
                Hit::NumEdit(_) => one = one.named("Edit numeric value"),
                Hit::NumReset(_) => one = one.named("Reset to default"),
                Hit::HotspotField(1) => one = one.named("Hotspot network name"),
                Hit::HotspotField(_) => one = one.named("Hotspot password"),
                Hit::HotspotEye => one = one.named("Show or hide password"),
                Hit::HotspotBand(_) => one = one.named("Network band"),
                Hit::HotspotSave => one = one.named("Save hotspot changes"),
                Hit::HotspotRefresh => one = one.named("Refresh hotspot status"),
                Hit::GuidePrev => one = one.named("Previous guide step"),
                Hit::GuideNext => one = one.named("Next guide step"),
                Hit::GuideClose => one = one.named("Close guide"),
            }
            out.push(one);
        }
        out
    }

    /// A screen reader used something (`uia::WM_USE`).
    pub(super) fn used(&mut self, id: i32, what: isize) {
        let found = self.hits.borrow().iter().copied().find(|(h, _)| match h {
            Hit::Slider(e, ..) => uia::id_of(&("slider", *e)) == id,
            h => uia::id_of(h) == id,
        });
        let Some((h, r)) = found else { return };
        match (h, what) {
            (Hit::Row(e) | Hit::Slider(e, ..), 1) => (self.focus, self.kb_focus) = (Some(e), true),
            (Hit::Search, 1) => self.set_caret(true),
            (_, 1) => {}
            (Hit::Slider(e, ..), n) if n >= 2 => {
                if let Some(&Entry::Row(p, i)) = self.entries.get(e) {
                    if let Kind::Slider { min, max, .. } = self.item(p, i).kind {
                        let v = f64::from(min) + (n - 2) as f64 / 1000.0 * f64::from(max - min);
                        self.activate(e, Some((v.round() as i32).clamp(min, max) as usize));
                    }
                }
            }
            (Hit::Slider(..), _) => {}
            // A choice goes to the next one; everything else is a click.
            (Hit::Row(e), _) => {
                self.focus = Some(e);
                self.activate(e, None);
            }
            // SAFETY: our own window, as with its buttons.
            (Hit::Min, _) => unsafe { let _ = ShowWindow(self.h, SW_MINIMIZE); },
            (Hit::Max, _) => unsafe { let _ = ShowWindow(self.h, if IsZoomed(self.h).as_bool() { SW_RESTORE } else { SW_MAXIMIZE }); },
            (Hit::Close, _) => unsafe { let _ = PostMessageW(Some(self.h), WM_CLOSE, WPARAM(0), LPARAM(0)); },
            _ => self.click((r.left + r.right) / 2.0, (r.top + r.bottom) / 2.0),
        }
        self.kick_anim();
    }

    pub(super) fn draw_sky(&mut self) {
        let seen = HERO_H - self.scroll;
        // Words can't be read well on a picture.
        if !self.at_home() || seen <= 0.0 || contrast::now().is_some() {
            return;
        }
        let rail = self.rail_w();
        if let Some(cv) = &self.cv {
            self.hero.get_or_insert_default().draw(cv, rail, HERO_H, seen, self.dark, !self.shell_ok);
        }
    }

    /// Minimize turns amber-orange (`#FEBC2E`) and maximize/restore turns green (`#28C840`) over a
    /// classic translucent Windows hover box; close uses classic Windows red hover box (`#C42B1C`) + white glyph.
    pub(super) fn draw_buttons(&self, w: f32) {
        let p = self.pal;
        // SAFETY: valid window handle.
        let max = unsafe { IsZoomed(self.h) }.as_bool();
        for (i, (hit, glyph, accent_rgb)) in [
            (Hit::Min, "\u{E921}", aether_ui::caption::MIN_HOVER_RGB),
            (Hit::Max, if max { "\u{E923}" } else { "\u{E922}" }, aether_ui::caption::MAX_HOVER_RGB),
            (Hit::Close, "\u{E8BB}", aether_ui::caption::CLOSE_HOVER_RGB),
        ]
        .into_iter()
        .enumerate()
        {
            let r = rf(w - 138.0 + 46.0 * i as f32, 0.0, w - 92.0 + 46.0 * i as f32, TITLE_H);
            let k = self.heat(hit);
            let c = if self.active { p.text } else { p.faint };
            if hit == Hit::Close {
                if k > 0.005 {
                    self.fill(r, 0.0, alpha(rgb(accent_rgb.0, accent_rgb.1, accent_rgb.2), k));
                }
                self.text(glyph, &self.fonts.cap, r, mix(c, rgb(255, 255, 255), k));
            } else {
                if k > 0.005 {
                    let white = if self.dark { 255 } else { 0 };
                    let soft = alpha(rgb(white, white, white), aether_ui::caption::soft_hover(self.dark) * k);
                    self.fill(r, 0.0, soft);
                }
                let hl = rgb(accent_rgb.0, accent_rgb.1, accent_rgb.2);
                self.text(glyph, &self.fonts.cap, r, mix(c, hl, k));
            }
            self.push_hit(hit, r);
        }
    }

    /// The AetherRS logo at `dip` size for the current DPI, loaded from the exe's icon resource at that exact
    /// pixel size (sharp at every scale) and kept until the scale changes.
    pub(super) fn logo_icon(&self, dip: f32) -> HICON {
        let px = (dip * self.scale).round() as i32;
        let (have, icon) = self.logo.get();
        if have == px && !icon.0.is_null() {
            return icon;
        }
        // SAFETY: the old icon was loaded below and is not used after this; the new one comes from our own
        // module's resource 1.
        let new = unsafe {
            if !icon.0.is_null() {
                let _ = DestroyIcon(icon);
            }
            let Ok(hinst) = GetModuleHandleW(None) else {
                self.logo.set((0, HICON::default()));
                return HICON::default();
            };
            LoadImageW(Some(hinst.into()), PCWSTR(1 as _), IMAGE_ICON, px, px, LR_DEFAULTCOLOR)
                .map(|h| HICON(h.0))
                .unwrap_or_default()
        };
        self.logo.set((px, new));
        new
    }

    pub(super) fn app_icon(&self, exe: &'static str, dip: f32) -> HICON {
        let px = (dip * self.scale).round() as i32;
        if let Some(h) = self.icons.borrow().get(&(exe, px)) {
            return *h;
        }
        let mut path = [0u16; 260];
        let full: Vec<u16> = self.dir.join(exe).to_string_lossy().encode_utf16().collect();
        let mut out = [HICON::default(); 1];
        if full.len() < path.len() {
            path[..full.len()].copy_from_slice(&full);
            // SAFETY: fixed-size, zero-terminated path buffer; the icon is destroyed in `drop_icons`.
            unsafe {
                let _ = PrivateExtractIconsW(&path, 0, px, px, Some(&mut out), None, 0);
            }
        }
        self.icons.borrow_mut().insert((exe, px), out[0]);
        out[0]
    }

    pub(super) fn drop_icons(&self) {
        for (_, h) in self.icons.borrow_mut().drain() {
            if !h.0.is_null() {
                // SAFETY: icons owned by this cache.
                unsafe {
                    let _ = DestroyIcon(h);
                }
            }
        }
    }

    pub(super) fn draw_nav(&self, h: f32) {
        let p = self.pal;
        let narrow = self.narrow();
        let slim = narrow && !self.nav_expanded;
        let nw = if slim { NAV_SLIM } else { NAV_W };
        let bg_a = if narrow && self.nav_expanded { if self.dark { 0.96 } else { 0.97 } } else if self.dark { 0.5 } else { 0.6 };
        self.fill(rf(0.0, 0.0, nw, h), 0.0, alpha(p.card, bg_a));
        self.line(nw - 0.5, 0.0, nw - 0.5, h, p.line, 1.0);
        if narrow {
            // Hamburger button to expand/collapse the sidebar in half-screen / compact mode.
            let tr = rf(if slim { 10.0 } else { nw - 44.0 }, 12.0, if slim { nw - 10.0 } else { nw - 10.0 }, 44.0);
            self.fill(tr, 8.0, alpha(p.nav_sel, self.heat(Hit::NavToggle)));
            self.text("\u{E700}", &self.fonts.icon, tr, p.text);
            self.push_hit(Hit::NavToggle, tr);
        }
        if !slim {
            let logo = self.logo_icon(28.0);
            if let (Some(cv), false) = (&self.cv, logo.0.is_null()) {
                cv.icon(logo, 22.0, 15.0, 28.0, 1.0);
            }
            self.text("AetherRS", &self.fonts.h, rf(60.0, 12.0, if narrow { nw - 48.0 } else { nw - 10.0 }, 46.0), p.text);
            // Search box.
            let sr = rf(14.0, 58.0, nw - 14.0, 94.0);
            let active = self.caret_on || self.searching();
            let sr_k = self.heat(Hit::Search);
            if self.caret_on && contrast::now().is_none() {
                self.stroke(rf(sr.left - 1.5, sr.top - 1.5, sr.right + 1.5, sr.bottom + 1.5), 11.5, alpha(p.accent, 0.22), 2.5);
            }
            self.fill(sr, 10.0, mix(p.field, p.card_hot, if active { 0.55 } else { 0.30 * sr_k }));
            self.stroke(
                rf(sr.left + 0.5, sr.top + 0.5, sr.right - 0.5, sr.bottom - 0.5),
                9.5,
                if active { p.accent } else { mix(p.line, p.faint, sr_k) },
                if active { 1.5 } else { 1.0 },
            );
            self.text("\u{E721}", &self.fonts.icon_s, rf(sr.left + 10.0, sr.top, sr.left + 34.0, sr.bottom), if active { p.accent } else { mix(p.sub, p.text, sr_k * 0.5) });
            let has_text = !self.search.is_empty();
            let tx = rf(sr.left + 38.0, sr.top, sr.right - if has_text { 34.0 } else { 12.0 }, sr.bottom);
            if !has_text {
                let hint = crate::lang::tr("Find a setting");
                self.text("Find a setting", &self.fonts.body, tx, p.faint);
                if !self.caret_on {
                    let _raw = crate::lang::raw();
                    let kw = self.text_w("Ctrl+F", &self.fonts.small) + 12.0;
                    if self.text_w(&hint, &self.fonts.body) + kw + 14.0 < tx.right - tx.left {
                        let kr = rf(sr.right - kw - 8.0, sr.top + 8.0, sr.right - 8.0, sr.bottom - 8.0);
                        self.fill(kr, 5.0, alpha(p.btn, 0.85));
                        self.stroke(rf(kr.left + 0.5, kr.top + 0.5, kr.right - 0.5, kr.bottom - 0.5), 4.5, alpha(p.line, 0.9), 1.0);
                        self.text("Ctrl+F", &self.fonts.small, rf(kr.left + 6.0, kr.top, kr.right - 4.0, kr.bottom), p.faint);
                    }
                }
            }
            let (caret, sel) = crate::text_edit::view("settings", &self.search);
            let x_of = |at: usize| tx.left + if at == 0 { 0.0 } else { self.text_w(&self.search[..at], &self.fonts.body) };
            if self.caret_on && !sel.is_empty() {
                self.fill(rf(x_of(sel.start), sr.top + 8.0, x_of(sel.end).min(tx.right), sr.bottom - 8.0), 3.0, alpha(p.accent, 0.4));
            }
            if has_text {
                self.text(&self.search, &self.fonts.body, tx, p.text);
            }
            if self.caret_on {
                aether_core::ime::here(x_of(caret).min(tx.right) * self.scale, (sr.top + 8.0) * self.scale, (sr.bottom - 8.0) * self.scale);
            }
            if self.caret_on && self.caret_vis && sel.is_empty() {
                let cx = x_of(caret).min(tx.right) + 1.0;
                self.line(cx, sr.top + 10.0, cx, sr.bottom - 10.0, p.text, 1.0);
            }
            self.push_hit(Hit::Search, sr);
            if has_text {
                let cr = rf(sr.right - 30.0, sr.top + 6.0, sr.right - 6.0, sr.bottom - 6.0);
                let ck = self.heat(Hit::SearchClear(false));
                if ck > 0.01 {
                    self.fill(cr, 7.0, alpha(p.btn_hot, ck));
                }
                self.text("\u{E711}", &self.fonts.cap, cr, mix(p.sub, p.text, ck));
                self.push_hit(Hit::SearchClear(false), cr);
            }
        } else {
            // Compact search icon button (expands drawer and focuses search).
            let sr = rf(10.0, 56.0, nw - 10.0, 90.0);
            let active = self.caret_on || self.searching();
            self.fill(sr, 10.0, if active { alpha(p.accent, 0.16) } else { alpha(p.nav_sel, self.heat(Hit::Search)) });
            self.text("\u{E721}", &self.fonts.icon_s, sr, if active { p.accent } else { p.sub });
            self.push_hit(Hit::Search, sr);
        }

        // Pages; on a short window they move closer together, then the list scrolls.
        let (nav, chosen) = self.nav();
        let apart = |n: usize| n > 0 && self.pages[nav[n - 1]].section != self.pages[nav[n]].section;
        let gaps = (0..nav.len()).filter(|n| apart(*n)).count() as f32 * SECTION_GAP;
        let top = 108.0;
        let step = ((h - top - 76.0 - gaps) / nav.len().max(1) as f32).clamp(NAV_STEP_MIN, 38.0);
        let row_h = step - 2.0;
        // The light under the chosen page glides to the next one.
        let mut at = top;
        for n in 1..=chosen {
            at += step + if apart(n) { SECTION_GAP } else { 0.0 };
        }
        let shown = self.ease((NAV, 0, 0), f32::from(!self.searching()), 16.0);
        // Without room for all pages: keep the chosen one in sight, the wheel moves the rest.
        let end = h - 72.0;
        let over = (top + step * nav.len() as f32 + gaps - 2.0 - end).max(0.0);
        let mut want = self.nav_scroll.get();
        if self.nav_for.replace(self.page) != self.page {
            want = want.clamp(at + row_h + step - end, (at - step - top).max(0.0).max(at + row_h + step - end));
        }
        let want = want.clamp(0.0, over);
        self.nav_scroll.set(want);
        let by = self.ease((NAV, 2, 0), want, 19.0);
        let view = rf(0.0, top - 4.0, nw - 1.0, if over > 0.0 { end } else { h });
        if let Some(cv) = &self.cv {
            cv.set_clip(Some(view));
        }
        let at = self.ease((NAV, 1, h.to_bits() as usize), at, 19.0) - by;
        let pad_x = if slim { 8.0 } else { 12.0 };
        let lamp = rf(pad_x, at, nw - pad_x, at + row_h);
        let hc = contrast::now().is_some();
        if shown > 0.01 {
            if hc {
                self.fill(lamp, 9.0, alpha(p.nav_sel, shown));
                self.stroke(rf(lamp.left + 0.5, lamp.top + 0.5, lamp.right - 0.5, lamp.bottom - 0.5), 8.5, alpha(p.accent, shown), 1.5);
            } else {
                self.fill(lamp, 9.0, alpha(p.accent, (if self.dark { 0.16 } else { 0.12 }) * shown));
                self.stroke(rf(lamp.left + 0.5, lamp.top + 0.5, lamp.right - 0.5, lamp.bottom - 0.5), 8.5, alpha(p.accent, (if self.dark { 0.28 } else { 0.22 }) * shown), 1.0);
            }
            let pill_bar = rf(lamp.left + 1.0, lamp.top + 7.0, lamp.left + 4.0, lamp.bottom - 7.0);
            self.glow(pill_bar, 1.5, shown);
        }
        let mut y = top - by;
        for (n, i) in nav.iter().copied().enumerate() {
            let pg = &self.pages[i];
            if apart(n) {
                let div_y = y + SECTION_GAP * 0.5 - 1.0;
                self.line(pad_x + 8.0, div_y, nw - pad_x - 8.0, div_y, alpha(p.line, 0.85), 1.0);
                y += SECTION_GAP;
            }
            let r = rf(pad_x, y, nw - pad_x, y + row_h);
            let sel = n == chosen && !self.searching();
            let k = (1.0 - (at - y).abs() / row_h).clamp(0.0, 1.0) * shown;
            let hk = self.heat(Hit::Nav(i));
            self.fill(r, 9.0, alpha(p.nav_sel, hk * (1.0 - k)));
            let icon_c = if hc { mix(p.sub, p.accent, k) } else { mix(mix(p.sub, p.text, hk * 0.65), p.accent, k) };
            let text_c = mix(mix(p.sub, p.text, 0.82 + 0.18 * hk), p.text, k);
            if slim {
                self.text(&pg.icon.to_string(), &self.fonts.icon, r, icon_c);
            } else {
                self.text(&pg.icon.to_string(), &self.fonts.icon, rf(24.0, y, 48.0, y + row_h), icon_c);
                self.text(pg.title, if sel { &self.fonts.group } else { &self.fonts.body }, rf(58.0, y, nw - 16.0, y + row_h), text_c);
            }
            if r.bottom > view.top + 4.0 && r.top < view.bottom - 4.0 {
                self.push_hit(Hit::Nav(i), rf(r.left, r.top.max(view.top), r.right, r.bottom.min(view.bottom)));
            }
            y += step;
        }
        if over > 0.0 {
            let (room, len) = (end - top, (end - top) * (end - top) / (end - top + over));
            let t = top + (room - len) * by / over;
            self.fill(rf(nw - 7.5, t, nw - 3.5, t + len), 2.0, alpha(p.sub, 0.55));
        }
        if let Some(cv) = &self.cv {
            cv.set_clip(None);
        }

        if slim {
            let r = rf(8.0, h - 54.0, nw - 8.0, h - 12.0);
            let k = self.heat(Hit::Status);
            self.fill(r, 11.0, mix(p.card, p.card_hot, k));
            let (cx, cy) = ((r.left + r.right) * 0.5, (r.top + r.bottom) * 0.5);
            let on = self.ease((CARD, 0, 0), f32::from(self.shell_ok), 6.0);
            let c = mix(p.faint, p.ok, on);
            if let Some(cv) = &self.cv {
                cv.circle(cx, cy, 8.0, alpha(c, 0.18));
                cv.circle(cx, cy, 4.5, c);
            }
            self.push_hit(Hit::Status, r);
        } else {
            self.draw_state(rf(12.0, h - 74.0, nw - 12.0, h - 12.0));
        }
    }

    /// How AetherRS is doing, at the lower left. A click leads to Home.
    pub(super) fn draw_state(&self, r: D2D_RECT_F) {
        let p = self.pal;
        let k = self.heat(Hit::Status);
        self.fill(r, 13.0, mix(p.card, p.card_hot, k));
        self.stroke(rf(r.left + 0.5, r.top + 0.5, r.right - 0.5, r.bottom - 0.5), 12.5, mix(p.line, alpha(p.accent, 0.55), k), 1.0);
        let (cx, cy_top) = (r.left + 21.0, r.top + 22.0);
        let on = self.ease((CARD, 0, 0), f32::from(self.shell_ok), 6.0);
        let c = mix(p.faint, p.ok, on);
        if let Some(cv) = &self.cv {
            let breath = self.hero.as_ref().map_or(0.5, |m| 0.5 + 0.5 * (m.moment.time * 1.9).sin()) * on;
            cv.circle(cx, cy_top, 10.5, alpha(c, 0.10 + 0.06 * breath));
            cv.circle(cx, cy_top, 7.0, alpha(c, 0.18 + 0.08 * breath));
            cv.circle(cx, cy_top, 4.2, c);
            cv.circle(cx - 1.1, cy_top - 1.2, 1.3, D2D1_COLOR_F { a: 0.55 * on, ..p.on_accent });
        }
        // Top row: "Running" on the left, separated RAM pill flush on the right.
        let ram_pill_left = if self.shell_ok {
            let ram_s = format!("{} MB", self.mem);
            let rw = self.text_w(&ram_s, &self.fonts.small) + 16.0;
            let pr = rf((r.right - 10.0 - rw).max(r.left + 96.0), r.top + 11.0, r.right - 10.0, r.top + 31.0);
            self.fill(pr, 9.0, alpha(p.ok, if self.dark { 0.16 } else { 0.13 }));
            self.stroke(pr, 9.0, alpha(p.ok, 0.32), 1.0);
            self.text(&ram_s, &self.fonts.small, rf(pr.left + 8.0, pr.top, pr.right - 4.0, pr.bottom), if self.dark { rgb(110, 231, 160) } else { rgb(20, 128, 68) });
            pr.left - 8.0
        } else {
            r.right - 12.0
        };
        self.text(if self.shell_ok { "Running" } else { "Not running" }, &self.fonts.group, rf(r.left + 36.0, r.top + 11.0, ram_pill_left, r.top + 31.0), p.text);
        // Bottom row: clean, clearly readable version directly underneath.
        let ver = format!("AetherRS {}", crate::version::display_short());
        self.text(&ver, &self.fonts.small, rf(r.left + 36.0, r.top + 35.0, r.right - 22.0, r.bottom - 8.0), p.sub);
        self.text("\u{E76C}", &self.fonts.cap, rf(r.right - 24.0 + 3.0 * k, r.top + 34.0, r.right - 8.0 + 3.0 * k, r.bottom - 8.0), alpha(p.sub, k));
        self.push_hit(Hit::Status, r);
    }

    pub(super) fn draw_content(&self, w: f32, h: f32) {
        let p = self.pal;
        let (x0, x1) = self.content_x(w);
        let (title, sub) = if self.searching() {
            let n = self.entries.iter().filter(|e| matches!(e, Entry::Row(..))).count();
            let q = self.search.trim();
            let sub = match n {
                0 => format!("No matches for \"{q}\""),
                1 => format!("1 setting for \"{q}\""),
                _ => format!("{n} settings for \"{q}\""),
            };
            ("Search results", sub)
        } else {
            let pg = &self.pages[self.page];
            if self.setting_up() { (self.step.title(), self.step.about().to_string()) } else { (pg.title, pg.subtitle.to_string()) }
        };
        // Consistent, clear top-right Guide pill aligned cleanly with the header bar on every page.
        let guide_w = (self.text_w("Guide", &self.fonts.small) + 42.0).clamp(76.0, 124.0);
        if !self.at_home() {
            // Single-line interactive hierarchical breadcrumb with balanced chevron spacing (no circular back button).
            let mut x = x0 + 2.0;
            let chain = self.breadcrumb_chain();
            let max_end = (x1 - guide_w - 16.0).max(x + 120.0);
            let mut hidden_ancestors: Vec<usize> = Vec::new();
            if chain.len() > 1 && !self.setting_up() {
                let chev_w = 24.0;
                let widths: Vec<f32> = chain.iter().map(|&pi| self.text_w(self.pages[pi].title, &self.fonts.title)).collect();
                let mut total: f32 = widths.iter().sum::<f32>() + (chain.len() - 1) as f32 * chev_w;
                let avail = max_end - x;
                let mut start = 0usize;
                if total > avail && chain.len() >= 2 {
                    let dots_w = 34.0 + chev_w;
                    while start + 1 < chain.len() && total + if start > 0 { dots_w } else { 0.0 } > avail {
                        hidden_ancestors.push(chain[start]);
                        total -= widths[start] + chev_w;
                        start += 1;
                    }
                }
                if !hidden_ancestors.is_empty() {
                    let dr = rf(x, 40.0, x + 32.0, 70.0);
                    let k = self.heat(Hit::CrumbOverflow);
                    self.fill(dr, 8.0, mix(p.btn, p.btn_hot, k));
                    self.stroke(rf(dr.left + 0.5, dr.top + 0.5, dr.right - 0.5, dr.bottom - 0.5), 7.5, mix(p.line, alpha(p.accent, 0.55), k), 1.0);
                    self.text("\u{2026}", &self.fonts.center, dr, p.text);
                    self.push_hit(Hit::CrumbOverflow, dr);
                    self.crumb_at.set(dr);
                    x = dr.right;
                    self.text("\u{E76C}", &self.fonts.cap, rf(x, 38.0, x + chev_w, 72.0), alpha(p.faint, 0.9));
                    x += chev_w;
                }
                for (k_i, &pi) in chain.iter().enumerate().skip(start) {
                    let is_last = k_i + 1 == chain.len();
                    let seg_title = self.pages[pi].title;
                    let tw = widths[k_i].min((max_end - x).max(40.0));
                    let sr = rf(x, 34.0, (x + tw + 4.0).min(max_end), 76.0);
                    if is_last {
                        self.text(seg_title, &self.fonts.title, sr, p.text);
                    } else {
                        let hk = self.heat(Hit::Link(pi));
                        let pill_r = rf(sr.left - 6.0, 39.0, sr.right + 4.0, 71.0);
                        if hk > 0.01 {
                            self.fill(pill_r, 8.0, alpha(p.btn_hot, hk * 0.85));
                            self.stroke(rf(pill_r.left + 0.5, pill_r.top + 0.5, pill_r.right - 0.5, pill_r.bottom - 0.5), 7.5, alpha(p.line, hk * 0.9), 1.0);
                        }
                        self.text(seg_title, &self.fonts.title, sr, mix(p.sub, p.text, hk));
                        self.push_hit(Hit::Link(pi), pill_r);
                    }
                    x = sr.right;
                    if !is_last && x + chev_w < max_end {
                        self.text("\u{E76C}", &self.fonts.cap, rf(x, 38.0, x + chev_w, 72.0), alpha(p.faint, 0.9));
                        x += chev_w;
                    }
                }
            } else {
                self.text(title, &self.fonts.title, rf(x, 34.0, max_end, 76.0), p.text);
                if self.searching() {
                    let n = self.entries.iter().filter(|e| matches!(e, Entry::Row(..))).count();
                    let badge = match n {
                        0 => "0 matches".to_string(),
                        1 => "1 match".to_string(),
                        _ => format!("{n} matches"),
                    };
                    let bx = x + self.text_w(title, &self.fonts.title) + 14.0;
                    let bw = self.text_w(&badge, &self.fonts.center) + 18.0;
                    if bx + bw < max_end {
                        let br = rf(bx, 44.0, bx + bw, 66.0);
                        let bc = if n == 0 { p.sub } else { p.accent };
                        self.fill(br, 11.0, alpha(bc, if self.dark { 0.16 } else { 0.12 }));
                        self.stroke(rf(br.left + 0.5, br.top + 0.5, br.right - 0.5, br.bottom - 0.5), 10.5, alpha(bc, 0.35), 1.0);
                        self.text(&badge, &self.fonts.center, br, if n == 0 { p.sub } else if self.dark { p.text } else { p.accent });
                    }
                }
            }
            *self.crumb_hidden.borrow_mut() = hidden_ancestors;
            self.text(&sub, &self.fonts.body, rf(x0 + 2.0, 77.0, x1, 101.0), p.sub);
            // Subtle header divider appears smoothly as content scrolls underneath.
            let hdr_k = (self.scroll / 20.0).clamp(0.0, 1.0);
            if hdr_k > 0.01 {
                self.line(x0, CONTENT_TOP - 6.0, x1, CONTENT_TOP - 6.0, alpha(p.line, hdr_k), 1.0);
            }
        }
        if !self.setting_up() {
            let gr = rf(x1 - guide_w, 40.0, x1, 70.0);
            let k = self.heat(Hit::Help);
            let active = self.guide_open;
            if active {
                self.glow(gr, 15.0, 1.0);
                self.fill(gr, 15.0, D2D1_COLOR_F { a: 0.10 * k, ..p.on_accent });
                self.stroke(rf(gr.left + 0.5, gr.top + 0.5, gr.right - 0.5, gr.bottom - 0.5), 14.5, alpha(p.on_accent, 0.25), 1.0);
                self.text("\u{E897}", &self.fonts.icon_s, rf(gr.left + 10.0, gr.top, gr.left + 28.0, gr.bottom), p.on_accent);
                self.text("Guide", &self.fonts.pill, rf(gr.left + 28.0, gr.top, gr.right - 8.0, gr.bottom), p.on_accent);
            } else {
                let bg = mix(p.card, p.btn_hot, k);
                let bd = mix(p.line, alpha(p.accent, 0.65), k);
                let fg = mix(p.sub, p.text, 0.45 + 0.55 * k);
                self.fill(gr, 15.0, bg);
                self.stroke(rf(gr.left + 0.5, gr.top + 0.5, gr.right - 0.5, gr.bottom - 0.5), 14.5, bd, 1.0);
                self.text("\u{E897}", &self.fonts.icon_s, rf(gr.left + 10.0, gr.top, gr.left + 28.0, gr.bottom), mix(p.accent, p.text, 0.20 * (1.0 - k)));
                self.text("Guide", &self.fonts.small, rf(gr.left + 30.0, gr.top, gr.right - 8.0, gr.bottom), fg);
            }
            self.push_hit(Hit::Help, gr);
        }
        let top0 = self.top0();

        let come = self.page_t0.map_or(1.0, |t0| aether_core::anim::ease_out_cubic((t0.elapsed().as_secs_f32() * 1000.0 / COME_IN_MS).clamp(0.0, 1.0)));
        let slide = (1.0 - come) * 22.0;
        // Whole pixels, so words stay sharp on the way.
        let scroll = (self.scroll * self.scale).round() / self.scale;
        let Some(cv) = &self.cv else { return };
        // On Home the rows pass under the window buttons once the sky is gone.
        let bottom_reserve = if self.setting_up() { STEPS_H } else if self.guide_open { 132.0 } else { 0.0 };
        let clip = rf(x0 - 4.0, if !self.at_home() { CONTENT_TOP - 4.0 } else if self.scroll > HERO_H - TITLE_H - 16.0 { TITLE_H } else { 0.0 }, w, h - bottom_reserve);
        cv.faded(clip, come, || self.draw_rows(x0, x1, h, clip, top0 - scroll, slide));
        if self.searching() && !self.entries.iter().any(|e| matches!(e, Entry::Row(..))) {
            let card_r = rf(x0, CONTENT_TOP + 12.0, x1, CONTENT_TOP + 228.0);
            let cx = (card_r.left + card_r.right) * 0.5;
            self.fill(card_r, 14.0, p.card);
            self.stroke(rf(card_r.left + 0.5, card_r.top + 0.5, card_r.right - 0.5, card_r.bottom - 0.5), 13.5, mix(p.line, p.faint, 0.15), 1.0);
            // Centered search medallion
            let icon_r = rf(cx - 24.0, card_r.top + 26.0, cx + 24.0, card_r.top + 74.0);
            self.fill(icon_r, 24.0, alpha(p.accent, if self.dark { 0.14 } else { 0.10 }));
            self.stroke(rf(icon_r.left + 0.5, icon_r.top + 0.5, icon_r.right - 0.5, icon_r.bottom - 0.5), 23.5, alpha(p.accent, 0.30), 1.0);
            self.text("\u{E721}", &self.fonts.icon, icon_r, p.accent);
            // Headline & guidance
            let q = self.search.trim();
            let head = format!("No settings match \"{q}\"");
            let hw = self.text_w(&head, &self.fonts.h).min(card_r.right - card_r.left - 32.0);
            self.text(&head, &self.fonts.h, rf(cx - hw * 0.5, card_r.top + 86.0, cx + hw * 0.5 + 2.0, card_r.top + 112.0), p.text);
            let hint = "Try a different keyword or pick a popular topic below. Press Esc to clear.";
            self.text(hint, &self.fonts.center, rf(card_r.left + 20.0, card_r.top + 114.0, card_r.right - 20.0, card_r.top + 138.0), p.sub);
            // Quick suggestion chips + Clear search CTA
            let clear_lbl = "Clear search";
            let clear_w = self.text_w(clear_lbl, &self.fonts.pill) + 32.0;
            let chip_ws: Vec<f32> = SEARCH_SUGGESTIONS.iter().map(|s| self.text_w(s, &self.fonts.center) + 26.0).collect();
            let gap = 8.0;
            let total_w = chip_ws.iter().sum::<f32>() + clear_w + gap * SEARCH_SUGGESTIONS.len() as f32;
            let mut sx = (cx - total_w * 0.5).max(card_r.left + 16.0);
            let sy = card_r.top + 158.0;
            for (i, (&term, &cw)) in SEARCH_SUGGESTIONS.iter().zip(&chip_ws).enumerate() {
                if sx + cw + gap + clear_w > card_r.right - 16.0 {
                    break;
                }
                let r = rf(sx, sy, sx + cw, sy + 32.0);
                let hk = self.heat(Hit::SearchSuggest(i));
                self.fill(r, 16.0, mix(p.btn, p.btn_hot, hk));
                self.stroke(rf(r.left + 0.5, r.top + 0.5, r.right - 0.5, r.bottom - 0.5), 15.5, mix(p.line, alpha(p.accent, 0.55), hk), 1.0);
                self.text(term, &self.fonts.center, r, mix(p.sub, p.text, 0.55 + 0.45 * hk));
                self.push_hit(Hit::SearchSuggest(i), r);
                sx += cw + gap;
            }
            let cr = rf(sx, sy, (sx + clear_w).min(card_r.right - 16.0), sy + 32.0);
            let ck = self.heat(Hit::SearchClear(true));
            self.glow(cr, 16.0, 1.0);
            self.fill(cr, 16.0, D2D1_COLOR_F { a: 0.12 * ck, ..p.on_accent });
            self.stroke(rf(cr.left + 0.5, cr.top + 0.5, cr.right - 0.5, cr.bottom - 0.5), 15.5, alpha(p.on_accent, 0.22), 1.0);
            self.text(clear_lbl, &self.fonts.pill, cr, p.on_accent);
            self.push_hit(Hit::SearchClear(true), cr);
        }
        if self.setting_up() {
            self.draw_steps(x0, x1, h);
        } else if self.guide_open {
            self.draw_bottom_guide(x0, x1, h);
        }
        // Breadcrumb `...` overflow dropdown (Part H1) — rendered above content within window bounds.
        if self.crumb_open {
            let hidden = self.crumb_hidden.borrow().clone();
            if !hidden.is_empty() {
                self.push_hit(Hit::CrumbClose, rf(0.0, 0.0, w, h));
                let anchor = self.crumb_at.get();
                let mw = 230.0f32.min((w - 24.0).max(160.0));
                let mh = hidden.len() as f32 * 34.0 + 10.0;
                let ml = anchor.left.clamp(12.0, (w - mw - 12.0).max(12.0));
                let mt = (anchor.bottom + 4.0).clamp(12.0, (h - mh - 12.0).max(12.0));
                let mr = rf(ml, mt, ml + mw, mt + mh);
                self.shade(mr, 12.0);
                self.fill(mr, 12.0, p.menu);
                self.stroke(rf(mr.left + 0.5, mr.top + 0.5, mr.right - 0.5, mr.bottom - 0.5), 11.5, mix(p.line, alpha(p.accent, 0.35), 0.3), 1.0);
                for (idx, pi) in hidden.into_iter().enumerate() {
                    let rr = rf(ml + 5.0, mt + 5.0 + idx as f32 * 34.0, ml + mw - 5.0, mt + 37.0 + idx as f32 * 34.0);
                    let hk = self.heat(Hit::Link(pi));
                    if hk > 0.01 {
                        self.fill(rr, 7.0, alpha(p.btn_hot, hk));
                    }
                    self.text(self.pages[pi].title, &self.fonts.body, rf(rr.left + 10.0, rr.top, rr.right - 8.0, rr.bottom), p.text);
                    self.push_hit(Hit::Link(pi), rr);
                }
            }
        }
        // Crisp Obsidian scrollbar with subtle track groove and clear hover/drag prominence.
        let ms = self.max_scroll();
        if ms > 0.0 {
            let vh = self.view_h();
            let base = top0.max(TITLE_H + 4.0);
            let track = vh - 8.0 - (base - top0);
            let thumb = (track * vh / (vh + ms)).max(42.0);
            let ty = base + (track - thumb) * (self.scroll / ms).clamp(0.0, 1.0);
            let k = if self.drag_bar.is_some() { 1.0 } else { self.heat(Hit::Bar) };
            let track_r = rf(w - 13.0, base, w - 5.0, base + track);
            self.fill(track_r, 4.0, alpha(p.field, 0.35 + 0.50 * k));
            if k > 0.01 {
                self.stroke(rf(track_r.left + 0.5, track_r.top + 0.5, track_r.right - 0.5, track_r.bottom - 0.5), 3.5, alpha(p.line, 0.55 * k), 1.0);
            }
            let wide = 5.0 + 3.0 * k;
            let cx = w - 9.0;
            let thumb_r = rf(cx - wide * 0.5, ty, cx + wide * 0.5, ty + thumb);
            if k > 0.25 {
                self.glow(thumb_r, wide * 0.5, 0.65 + 0.35 * k);
            } else {
                self.fill(thumb_r, wide * 0.5, alpha(mix(p.sub, p.accent, k), 0.62 + 0.38 * k));
            }
            self.bar_at.set((base, track - thumb));
            self.push_hit(Hit::Bar, rf(w - 20.0, base, w, base + track));
        }
    }

    pub(super) fn draw_rows(&self, x0: f32, x1: f32, h: f32, clip: D2D_RECT_F, from: f32, slide: f32) {
        let p = self.pal;
        let Some(cv) = &self.cv else { return };
        cv.set_clip(Some(clip));
        self.page_clip.set(clip);
        *self.stage_pic.borrow_mut() = None;
        self.stage_accent.set([None; 2]);
        let top = |e: usize| from + self.tops[e] + if matches!(self.entries[e], Entry::Hero) { 0.0 } else { slide };
        // One continuous surface behind each run of rows.
        let mut e = 0;
        while e < self.entries.len() {
            if !self.on_card(e) {
                e += 1;
                continue;
            }
            let first = e;
            while e + 1 < self.entries.len() && self.on_card(e + 1) {
                e += 1;
            }
            let r = rf(x0, top(first), x1, top(e) + self.heights[e]);
            if r.bottom > clip.top - 4.0 && r.top < h {
                self.fill(r, 14.0, p.card);
                let border = if contrast::now().is_some() { p.line } else { mix(p.line, p.faint, if self.dark { 0.16 } else { 0.12 }) };
                self.stroke(rf(r.left + 0.5, r.top + 0.5, r.right - 0.5, r.bottom - 0.5), 13.5, border, 1.0);
                if self.dark && contrast::now().is_none() {
                    self.line(r.left + 14.0, r.top + 1.0, r.right - 14.0, r.top + 1.0, D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.04 }, 1.0);
                }
            }
            e += 1;
        }
        for (e, entry) in self.entries.iter().enumerate() {
            let y = top(e);
            if y > h || y + self.heights[e] < clip.top - 4.0 {
                continue;
            }
            match entry {
                Entry::Hero => self.draw_hero(x0, x1, y),
                Entry::AppMgrBar => self.draw_app_mgr_bar(x0, x1, y),
                Entry::AppTableHead => self.draw_app_table_head(x0, x1, y),
                Entry::Stage => {
                    let r = rf(x0, y, x1, y + STAGE_H);
                    let seen = self.looked_at();
                    *self.over.borrow_mut() = seen.and_then(model::look);
                    self.draw_stage(r, clip);
                    *self.over.borrow_mut() = None;
                    cv.set_clip(Some(clip));
                    if let Some(i) = seen {
                        self.draw_look_name(i, r);
                    }
                }
                Entry::Head(t) => self.text(
                    t,
                    &self.fonts.group,
                    rf(x0 + 4.0, y + self.heights[e] - 28.0, x1, y + self.heights[e] - 6.0),
                    mix(p.text, p.accent, if self.dark { 0.14 } else { 0.08 }),
                ),
                Entry::Row(pi, ii) => {
                    if e > 0 && self.on_card(e) && self.on_card(e - 1) {
                        let is_installed_tbl = self.pages[*pi].id == "installed" && !self.searching() && matches!(self.item(*pi, *ii).kind, Kind::Action(model::Act::Uninstall(_)));
                        let theme = matches!(self.item(*pi, *ii).kind, Kind::Action(model::Act::ApplyTheme(_)));
                        let line_x = if is_installed_tbl { x0 + 16.0 } else if theme { x0 + LOOK_W + 30.0 } else { x0 + 56.0 };
                        self.line(line_x, y, x1 - 16.0, y, alpha(p.line, 0.65), 1.0);
                    }
                    if self.pages[*pi].id == "installed" && !self.searching() && matches!(self.item(*pi, *ii).kind, Kind::Action(model::Act::Uninstall(_))) {
                        self.draw_installed_table_row(e, *pi, *ii, x0, x1, y);
                    } else {
                        self.draw_row(e, *pi, *ii, x0, x1, y);
                    }
                }
                Entry::Reset => self.draw_reset(x0, x1, y),
                Entry::Steps => {} // it does not scroll: `draw_steps`
            }
        }
        cv.set_clip(None);
    }

    pub(super) fn draw_reset(&self, x0: f32, x1: f32, y: f32) {
        let p = self.pal;
        let label = if self.reset_armed { "Click again to reset this page" } else { "Reset this page" };
        let r = rf(x0, y + 16.0, (x0 + self.text_w(label, &self.fonts.body) + 52.0).min(x1), y + 48.0);
        let focused = self.kb_focus && self.focus.and_then(|f| self.entries.get(f)) == Some(&Entry::Reset);
        self.fill(r, 8.0, if self.reset_armed { alpha(p.bad, 0.15) } else { mix(p.btn, p.btn_hot, self.heat(Hit::Reset)) });
        self.stroke(r, 8.0, if focused { p.accent } else { p.line }, if focused { 2.0 } else { 1.0 });
        let c = if self.reset_armed { p.bad } else { p.text };
        self.text("\u{E72C}", &self.fonts.icon_s, rf(r.left + 10.0, r.top, r.left + 32.0, r.bottom), c);
        self.text(label, &self.fonts.body, rf(r.left + 38.0, r.top, r.right, r.bottom), c);
        self.push_hit(Hit::Reset, r);
    }

    /// What just happened, at the bottom of the page. It rises, its sign is drawn, and it sinks again.
    pub(super) fn draw_status(&self, w: f32, h: f32) {
        if self.status.is_empty() {
            return;
        }
        let k = self.ease_from((TOAST, 0, 0), 0.0, f32::from(self.toast_on), if self.toast_on { 11.0 } else { 15.0 });
        if k <= 0.01 {
            return;
        }
        let p = self.pal;
        // In the chosen language first; then what it is about, and what it is now.
        let all = crate::lang::tr(&self.status).into_owned();
        let _own = crate::lang::raw();
        let (head, tail) = match all.split_once(": ").or_else(|| all.split_once(". ")) {
            Some((a, b)) if a.chars().count() < 60 => (a.to_string(), Some(b.to_string())),
            _ => (all, None),
        };
        // A window that is being minimized is far narrower than the side bar.
        let rail = self.rail_w();
        let max = (w - rail - 120.0).clamp(110.0, 520.0);
        let (l1, l2) = match tail {
            Some(t) => (head, Some(t)),
            None => self.wrap2(&head, &self.fonts.group, max),
        };
        let second = &self.fonts.body;
        let tw = self.text_w(&l1, &self.fonts.group).max(l2.as_ref().map_or(0.0, |s| self.text_w(s, second))).clamp(110.0, max);
        let high = if l2.is_some() { 58.0 } else { 46.0 };
        let cx = (rail + w) * 0.5;
        let y = h - 22.0 - high + (1.0 - k) * 26.0;
        let r = rf(cx - (tw + 76.0) * 0.5, y, cx + (tw + 76.0) * 0.5, y + high);
        let Some(cv) = &self.cv else { return };
        cv.faded(rf(r.left - 24.0, r.top - 24.0, r.right + 24.0, h), k, || {
            self.shade(r, 17.0);
            self.fill(r, 17.0, p.menu);
            let (from, to) = if self.status_ok { (rgb(74, 214, 140), rgb(32, 164, 118)) } else { (rgb(255, 138, 128), rgb(226, 66, 104)) };
            cv.fill_across(r, 17.0, alpha(to, if self.dark { 0.20 } else { 0.13 }), alpha(to, 0.0));
            self.stroke(rf(r.left + 0.5, r.top + 0.5, r.right - 0.5, r.bottom - 0.5), 16.5, mix(p.line, alpha(from, 0.6), 0.45), 1.0);
            // The sign: a ring runs out from it, then it is drawn.
            let t = self.toast_at.elapsed().as_secs_f32();
            let still = !aether_core::anim::is_enabled();
            let (bx, by) = (r.left + 31.0, (r.top + r.bottom) * 0.5);
            let out = if still { 1.0 } else { aether_core::anim::ease_out_cubic((t / 0.7).clamp(0.0, 1.0)) };
            cv.ring(bx, by, 13.0 + 13.0 * out, alpha(from, 0.55 * (1.0 - out)), 2.0);
            let grow = if still { 1.0 } else { aether_core::anim::ease_out_cubic((t / 0.28).clamp(0.0, 1.0)) };
            let b = 14.0 * (0.55 + 0.45 * grow);
            cv.fill_across(rf(bx - b, by - b, bx + b, by + b), b, from, to);
            let part = if still { 1.0 } else { ((t - 0.16) / 0.34).clamp(0.0, 1.0) };
            if self.status_ok {
                self.tick(bx, by + 0.4, 1.05, part, p.on_accent);
            } else {
                let end = by - 6.0 + 7.5 * part;
                self.line(bx, by - 6.0, bx, end, p.on_accent, 2.4);
                self.circle(bx, by - 6.0, 1.2, p.on_accent);
                self.circle(bx, end, 1.2, p.on_accent);
                self.circle(bx, by + 6.0, 1.5 * part, p.on_accent);
            }
            let x = r.left + 57.0;
            let (y1, y2) = if l2.is_some() { (by - 21.0, by + 1.0) } else { (by - 11.0, by + 11.0) };
            self.text(&l1, &self.fonts.group, rf(x, y1, r.right - 14.0, y1 + 22.0), p.text);
            if let Some(l2) = &l2 {
                self.text(l2, second, rf(x, y2 - 1.0, r.right - 14.0, y2 + 19.0), p.sub);
            }
        });
        self.push_hit(Hit::Toast, r);
    }
}

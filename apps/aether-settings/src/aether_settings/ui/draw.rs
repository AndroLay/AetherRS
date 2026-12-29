// ---------------------------------------------------------------- drawing

impl App {
    fn fill(&self, r: D2D_RECT_F, rad: f32, c: D2D1_COLOR_F) {
        if let Some(cv) = &self.cv {
            cv.fill(r, rad, c);
        }
    }

    fn stroke(&self, r: D2D_RECT_F, rad: f32, c: D2D1_COLOR_F, w: f32) {
        if let Some(cv) = &self.cv {
            cv.stroke(r, rad, c, w);
        }
    }

    fn circle(&self, cx: f32, cy: f32, rad: f32, c: D2D1_COLOR_F) {
        if let Some(cv) = &self.cv {
            cv.circle(cx, cy, rad, c);
        }
    }

    fn line(&self, x0: f32, y0: f32, x1: f32, y1: f32, c: D2D1_COLOR_F, w: f32) {
        if let Some(cv) = &self.cv {
            cv.line(x0, y0, x1, y1, c, w);
        }
    }

    fn text(&self, s: &str, f: &Font, r: D2D_RECT_F, c: D2D1_COLOR_F) {
        if let Some(cv) = &self.cv {
            cv.text(s, f, r, c);
        }
    }

    fn text_w(&self, s: &str, f: &Font) -> f32 {
        self.cv.as_ref().map_or(s.chars().count() as f32 * 7.0, |cv| cv.text_w(s, f))
    }

    /// What is chosen or on.
    fn glow(&self, r: D2D_RECT_F, rad: f32, a: f32) {
        if let Some(cv) = &self.cv {
            let [from, to] = self.pal.glow;
            cv.fill_across(r, rad, alpha(from, a), alpha(to, a));
        }
    }

    fn push_hit(&self, h: Hit, r: D2D_RECT_F) {
        self.hits.borrow_mut().push((h, r));
    }

    fn paint(&mut self) {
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
        let tint = (!self.at_home() && !self.searching()).then(|| (r as u32) << 16 | (g as u32) << 8 | b as u32);
        let Some(cv) = &self.cv else { return };
        // Its pixels are only here until the graphics card has them; a new canvas needs them again.
        let old = self.back.take().filter(|b| !b.px.is_empty() || cv.has(b.id));
        let mut back = Backdrop::get(old, cw, ch, self.scale, self.dark, tint);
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
    fn spoken(&self) -> Vec<uia::Item> {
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
                Hit::Drop(_) | Hit::DropItem(_) | Hit::Link(_) | Hit::CrumbOverflow | Hit::Update | Hit::Studio | Hit::AppMgrOpt(..) | Hit::More | Hit::Reset | Hit::Step(_) | Hit::Help | Hit::Status | Hit::StageScene(_) => {}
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
    fn used(&mut self, id: i32, what: isize) {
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

    fn draw_sky(&mut self) {
        let seen = HERO_H - self.scroll;
        if !self.at_home() || seen <= 0.0 {
            return;
        }
        let rail = self.rail_w();
        if let Some(cv) = &self.cv {
            self.hero.get_or_insert_default().draw(cv, rail, HERO_H, seen, self.dark, !self.shell_ok);
        }
    }

    /// Minimize turns amber-orange (`#FEBC2E`) and maximize/restore turns green (`#28C840`) over a
    /// classic translucent Windows hover box; close uses classic Windows red hover box (`#C42B1C`) + white glyph.
    fn draw_buttons(&self, w: f32) {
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
                    let soft = if self.dark { alpha(rgb(255, 255, 255), 0.10 * k) } else { alpha(rgb(0, 0, 0), 0.06 * k) };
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
    fn logo_icon(&self, dip: f32) -> HICON {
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

        fn app_icon(&self, exe: &'static str, dip: f32) -> HICON {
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

    fn drop_icons(&self) {
        for (_, h) in self.icons.borrow_mut().drain() {
            if !h.0.is_null() {
                // SAFETY: icons owned by this cache.
                unsafe {
                    let _ = DestroyIcon(h);
                }
            }
        }
    }

    fn draw_nav(&self, h: f32) {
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
            self.fill(sr, 18.0, p.field);
            self.stroke(sr, 18.0, if active { p.accent } else { mix(p.line, p.faint, self.heat(Hit::Search)) }, if active { 1.6 } else { 1.0 });
            self.text("\u{E721}", &self.fonts.icon_s, rf(sr.left + 10.0, sr.top, sr.left + 34.0, sr.bottom), p.sub);
            let tx = rf(sr.left + 40.0, sr.top, sr.right - 12.0, sr.bottom);
            if self.search.is_empty() {
                self.text("Find a setting", &self.fonts.body, tx, p.faint);
            }
            let (caret, sel) = crate::text_edit::view("settings", &self.search);
            let x_of = |at: usize| tx.left + if at == 0 { 0.0 } else { self.text_w(&self.search[..at], &self.fonts.body) };
            if self.caret_on && !sel.is_empty() {
                self.fill(rf(x_of(sel.start), sr.top + 8.0, x_of(sel.end).min(tx.right), sr.bottom - 8.0), 3.0, alpha(p.accent, 0.4));
            }
            if !self.search.is_empty() {
                self.text(&self.search, &self.fonts.body, tx, p.text);
            }
            if self.caret_on && self.caret_vis && sel.is_empty() {
                let cx = x_of(caret).min(tx.right) + 1.0;
                self.line(cx, sr.top + 10.0, cx, sr.bottom - 10.0, p.text, 1.0);
            }
            self.push_hit(Hit::Search, sr);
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
        for g in [6.0f32, 4.0, 2.0] {
            self.glow(rf(lamp.left - g * 0.5, lamp.top + 3.0, lamp.right + g * 0.5, lamp.bottom + g), 9.0 + g, 0.09 * shown);
        }
        self.glow(lamp, 9.0, shown);
        let mut y = top - by;
        for (n, i) in nav.iter().copied().enumerate() {
            let pg = &self.pages[i];
            if apart(n) {
                y += SECTION_GAP;
            }
            let r = rf(pad_x, y, nw - pad_x, y + row_h);
            let sel = n == chosen && !self.searching();
            // As much as the light covers the row, its words are white.
            let k = (1.0 - (at - y).abs() / row_h).clamp(0.0, 1.0) * shown;
            self.fill(r, 9.0, alpha(p.nav_sel, self.heat(Hit::Nav(i)) * (1.0 - k)));
            if slim {
                self.text(&pg.icon.to_string(), &self.fonts.icon, r, mix(p.sub, p.on_accent, k));
            } else {
                self.text(&pg.icon.to_string(), &self.fonts.icon, rf(22.0, y, 46.0, y + row_h), mix(p.sub, p.on_accent, k));
                self.text(pg.title, if sel { &self.fonts.group } else { &self.fonts.body }, rf(57.0, y, nw - 16.0, y + row_h), mix(p.text, p.on_accent, k));
            }
            if r.bottom > view.top + 4.0 && r.top < view.bottom - 4.0 {
                self.push_hit(Hit::Nav(i), rf(r.left, r.top.max(view.top), r.right, r.bottom.min(view.bottom)));
            }
            y += step;
        }
        if over > 0.0 {
            let (room, len) = (end - top, (end - top) * (end - top) / (end - top + over));
            let t = top + (room - len) * by / over;
            self.fill(rf(nw - 7.0, t, nw - 4.0, t + len), 1.5, alpha(p.sub, 0.45));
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
    fn draw_state(&self, r: D2D_RECT_F) {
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

    fn content_x(&self, w: f32) -> (f32, f32) {
        let rail = self.rail_w();
        let pad = if w < NAV_COMPACT_BELOW { 14.0 } else { 32.0 };
        let avail = (w - rail - pad * 2.0).max(260.0);
        // Cards stretch with the window like Windows 11 Settings (cap only for ultrawide screens).
        let col_w = avail.min(1600.0);
        let x0 = rail + pad + (avail - col_w) * 0.5;
        (x0, x0 + col_w)
    }

    fn draw_content(&self, w: f32, h: f32) {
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
                    self.text("\u{2026}", &self.fonts.group, rf(dr.left + 8.0, dr.top, dr.right, dr.bottom), p.text);
                    self.push_hit(Hit::CrumbOverflow, dr);
                    self.crumb_at.set(dr);
                    x = dr.right;
                    self.text("\u{E76C}", &self.fonts.cap, rf(x, 38.0, x + chev_w, 72.0), alpha(p.sub, 0.72));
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
                        }
                        self.text(seg_title, &self.fonts.title, sr, mix(p.sub, p.text, hk));
                        self.push_hit(Hit::Link(pi), pill_r);
                    }
                    x = sr.right;
                    if !is_last && x + chev_w < max_end {
                        self.text("\u{E76C}", &self.fonts.cap, rf(x, 38.0, x + chev_w, 72.0), alpha(p.sub, 0.72));
                        x += chev_w;
                    }
                }
            } else {
                self.text(title, &self.fonts.title, rf(x, 34.0, max_end, 76.0), p.text);
            }
            *self.crumb_hidden.borrow_mut() = hidden_ancestors;
            self.text(&sub, &self.fonts.body, rf(x0 + 2.0, 77.0, x1, 101.0), p.sub);
        }
        if !self.setting_up() {
            let gr = rf(x1 - guide_w, 40.0, x1, 70.0);
            let k = self.heat(Hit::Help);
            let active = self.guide_open;
            let bg = if active { alpha(p.accent, if self.dark { 0.24 } else { 0.16 }) } else { mix(p.card, p.btn_hot, k) };
            let bd = if active { alpha(p.accent, 0.75) } else { mix(p.line, alpha(p.accent, 0.65), k) };
            let fg = if active { p.accent } else { mix(p.sub, p.text, 0.35 + 0.65 * k) };
            self.fill(gr, 15.0, bg);
            self.stroke(rf(gr.left + 0.5, gr.top + 0.5, gr.right - 0.5, gr.bottom - 0.5), 14.5, bd, 1.0);
            self.text("\u{E897}", &self.fonts.icon_s, rf(gr.left + 10.0, gr.top, gr.left + 28.0, gr.bottom), if active { p.accent } else { mix(p.accent, p.text, 0.25 * (1.0 - k)) });
            self.text("Guide", &self.fonts.small, rf(gr.left + 30.0, gr.top, gr.right - 8.0, gr.bottom), fg);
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
            let cy = CONTENT_TOP + 56.0;
            self.text("No settings match your search", &self.fonts.group, rf(x0, cy, x1, cy + 28.0), p.text);
            self.text(
                "Try other words, such as \"theme\", \"sound\", or \"startup\". Press Esc to clear.",
                &self.fonts.body,
                rf(x0, cy + 32.0, x1, cy + 60.0),
                p.sub,
            );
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
                self.fill(mr, 10.0, if self.dark { D2D1_COLOR_F { r: 0.125, g: 0.133, b: 0.165, a: 0.98 } } else { D2D1_COLOR_F { r: 0.988, g: 0.992, b: 1.0, a: 0.98 } });
                self.stroke(mr, 10.0, p.line, 1.0);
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
        // The scrollbar is thin until the pointer comes near.
        let ms = self.max_scroll();
        if ms > 0.0 {
            let vh = self.view_h();
            let base = top0.max(TITLE_H + 4.0);
            let track = vh - 8.0 - (base - top0);
            let thumb = (track * vh / (vh + ms)).max(40.0);
            let ty = base + (track - thumb) * (self.scroll / ms).clamp(0.0, 1.0);
            let k = if self.drag_bar.is_some() { 1.0 } else { self.heat(Hit::Bar) };
            let wide = 4.0 + 4.0 * k;
            self.fill(rf(w - 7.0 - wide, ty, w - 7.0, ty + thumb), wide * 0.5, alpha(mix(p.faint, p.accent, k), 0.6 + 0.35 * k));
            self.bar_at.set((base, track - thumb));
            self.push_hit(Hit::Bar, rf(w - 20.0, base, w, base + track));
        }
    }

    fn draw_rows(&self, x0: f32, x1: f32, h: f32, clip: D2D_RECT_F, from: f32, slide: f32) {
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
                self.stroke(rf(r.left + 0.5, r.top + 0.5, r.right - 0.5, r.bottom - 0.5), 13.5, p.line, 1.0);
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
                Entry::Head(t) => self.text(t, &self.fonts.group, rf(x0 + 4.0, y + self.heights[e] - 30.0, x1, y + self.heights[e] - 4.0), p.text),
                Entry::Row(pi, ii) => {
                    if e > 0 && self.on_card(e) && self.on_card(e - 1) {
                        let is_installed_tbl = self.pages[*pi].id == "installed" && !self.searching() && matches!(self.item(*pi, *ii).kind, Kind::Action(model::Act::Uninstall(_)));
                        let theme = matches!(self.item(*pi, *ii).kind, Kind::Action(model::Act::ApplyTheme(_)));
                        let line_x = if is_installed_tbl { x0 + 16.0 } else if theme { x0 + LOOK_W + 30.0 } else { x0 + 56.0 };
                        self.line(line_x, y, x1 - 1.0, y, p.line, 1.0);
                    }
                    if self.pages[*pi].id == "installed" && !self.searching() && matches!(self.item(*pi, *ii).kind, Kind::Action(model::Act::Uninstall(_))) {
                        self.draw_installed_table_row(e, *pi, *ii, x0, x1, y);
                    } else {
                        self.draw_row(e, *pi, *ii, x0, x1, y);
                    }
                }
                Entry::More(n, open) => self.draw_more(*n, *open, x0, x1, y),
                Entry::Reset => self.draw_reset(x0, x1, y),
                Entry::Steps => {} // it does not scroll: `draw_steps`
            }
        }
        cv.set_clip(None);
    }

    /// Rows that sit on a shared card (everything except the mode cards on Home).
    fn on_card(&self, e: usize) -> bool {
        match self.entries.get(e) {
            Some(Entry::AppTableHead) => true,
            Some(Entry::Row(p, i)) => !matches!(self.item(*p, *i).kind, Kind::SmartPreset),
            _ => false,
        }
    }

    /// Home: a greeting and how AetherRS is doing, on the sky.
    fn draw_hero(&self, x0: f32, x1: f32, y: f32) {
        let p = self.pal;
        // SAFETY: only reads the clock.
        let hour = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() }.wHour;
        let hello = match hour {
            5..=10 => "Good morning",
            11..=17 => "Good afternoon",
            _ => "Good evening",
        };
        let (first, second) = match (self.shell_ok, model::smart_preset_state(&self.store)) {
            (false, 2) => (
                "AetherRS apps are active on the Windows desktop",
                if crate::apps_triggers::is_running() {
                    "Desktop, taskbar, and Start stay Windows · triggers active (< 2 MB)".to_string()
                } else {
                    "Desktop, taskbar, and Start stay Windows · zero background shell".to_string()
                },
            ),
            (false, _) => ("AetherRS is off", "You're using the normal Windows desktop".to_string()),
            (true, 1) => ("AetherRS is running next to the Windows desktop", format!("It uses {} MB of memory", self.mem)),
            (true, _) => ("AetherRS is running in place of the Windows desktop", format!("It uses {} MB of memory", self.mem)),
        };
        let x = x0 + 2.0;
        self.text(hello, &self.fonts.big, rf(x, y + 48.0, x1, y + 94.0), p.text);
        self.text(first, &self.fonts.body, rf(x + 1.0, y + 97.0, x1, y + 119.0), p.text);
        self.text(&second, &self.fonts.body, rf(x + 1.0, y + 119.0, x1, y + 141.0), p.sub);
        let mut l = x;
        for (hit, label) in [(Hit::Update, "Check for updates"), (Hit::Studio, "Customize desktop")] {
            let r = rf(l, y + 157.0, l + self.text_w(label, &self.fonts.pill) + 42.0, y + 195.0);
            let hot = self.heat(hit);
            if hit == Hit::Update {
                for g in [10.0f32, 7.0, 4.0] {
                    self.glow(rf(r.left - g * 0.4, r.top + 5.0, r.right + g * 0.4, r.bottom + g), 9.0 + g, 0.08 + 0.05 * hot);
                }
                self.glow(r, 9.0, 1.0);
                self.fill(r, 9.0, D2D1_COLOR_F { a: 0.12 * hot, ..p.on_accent });
            } else {
                self.fill(r, 9.0, mix(p.btn, p.btn_hot, hot));
            }
            self.stroke(rf(r.left + 0.5, r.top + 0.5, r.right - 0.5, r.bottom - 0.5), 8.5, if hit == Hit::Update { alpha(p.on_accent, 0.2) } else { p.line }, 1.0);
            self.text(label, &self.fonts.pill, r, if hit == Hit::Update { p.on_accent } else { p.text });
            self.push_hit(hit, r);
            l = r.right + 10.0;
        }
    }

    /// Compact 4-column Aether App Manager toolbar directly above Installed applications.
    fn draw_app_mgr_bar(&self, x0: f32, x1: f32, y: f32) {
        let p = self.pal;
        let r = rf(x0, y, x1, y + 72.0);
        self.fill(r, 14.0, p.card);
        self.stroke(rf(r.left + 0.5, r.top + 0.5, r.right - 0.5, r.bottom - 0.5), 13.5, p.line, 1.0);
        let cur_sort = self.store.get("installed", "sort").unwrap_or_else(|| "name".into());
        let cur_drive = self.store.get("installed", "drive").unwrap_or_else(|| "all".into());
        let cur_cat = self.store.get("installed", "cat").unwrap_or_else(|| "all".into());
        let total_w = (r.right - r.left - 24.0).max(240.0);
        // 4 clean proportional columns: Sort (26%), Drive (26%), Category (26%), Install WinGet (22%).
        let widths = [total_w * 0.26, total_w * 0.26, total_w * 0.26, total_w * 0.22];
        let mut cx = r.left + 12.0;

        let draw_col = |col: u8, title: &str, opts: &[(&str, &str)], active: &str, x: f32, cw: f32| {
            self.text(title, &self.fonts.small, rf(x + 4.0, r.top + 8.0, x + cw - 4.0, r.top + 24.0), p.sub);
            let n = opts.len().max(1) as f32;
            let track = rf(x + 2.0, r.top + 28.0, x + cw - 10.0, r.top + 60.0);
            self.fill(track, 9.0, p.field);
            self.stroke(track, 9.0, p.line, 1.0);
            let bw = ((track.right - track.left - 4.0) / n).max(20.0);
            for (oi, &(val, lbl)) in opts.iter().enumerate() {
                let br = rf(track.left + 2.0 + oi as f32 * bw, track.top + 2.0, track.left + 2.0 + (oi + 1) as f32 * bw, track.bottom - 2.0);
                let hit = Hit::AppMgrOpt(col, oi as u8);
                let on = active.eq_ignore_ascii_case(val);
                let k = self.heat(hit);
                if on {
                    self.glow(br, 7.0, 1.0);
                } else if k > 0.01 {
                    self.fill(br, 7.0, alpha(p.btn_hot, k));
                }
                self.text(lbl, &self.fonts.pill, br, if on { p.on_accent } else { mix(p.sub, p.text, 0.4 + 0.6 * k) });
                self.push_hit(hit, br);
            }
        };

        draw_col(0, "Sort by", &[("name", "Name"), ("size", "Size"), ("new", "Date")], &cur_sort, cx, widths[0]);
        cx += widths[0];
        self.line(cx - 4.0, r.top + 14.0, cx - 4.0, r.bottom - 14.0, p.line, 1.0);
        draw_col(1, "Drive", &[("all", "All"), ("C:", "C:"), ("D:", "D:"), ("E:", "E:")], &cur_drive, cx, widths[1]);
        cx += widths[1];
        self.line(cx - 4.0, r.top + 14.0, cx - 4.0, r.bottom - 14.0, p.line, 1.0);
        draw_col(2, "Category", &[("all", "All"), ("win32", "Win32"), ("msix", "Store")], &cur_cat, cx, widths[2]);
        cx += widths[2];
        self.line(cx - 4.0, r.top + 14.0, cx - 4.0, r.bottom - 14.0, p.line, 1.0);

        // Column 4: Install package (WinGet)
        self.text("Package", &self.fonts.small, rf(cx + 4.0, r.top + 8.0, r.right - 12.0, r.top + 24.0), p.sub);
        let br = rf(cx + 2.0, r.top + 28.0, r.right - 12.0, r.top + 60.0);
        let hit = Hit::AppMgrOpt(3, 0);
        let k = self.heat(hit);
        self.fill(br, 9.0, mix(alpha(p.accent, if self.dark { 0.22 } else { 0.14 }), alpha(p.accent, 0.34), k));
        self.stroke(br, 9.0, alpha(p.accent, 0.55 + 0.35 * k), 1.0);
        self.text("+ Install (WinGet)", &self.fonts.pill, br, p.accent);
        self.push_hit(hit, br);
    }

    /// Column header bar inside the Installed applications table card.
    fn draw_app_table_head(&self, x0: f32, x1: f32, y: f32) {
        let p = self.pal;
        let r = rf(x0 + 1.0, y + 1.0, x1 - 1.0, y + 32.0);
        self.fill(r, 0.0, alpha(p.field, if self.dark { 0.55 } else { 0.65 }));
        let (c_name, c_ver, c_size, c_drv, c_type, c_act) = Self::installed_cols(x0, x1);
        self.text("Application", &self.fonts.small, rf(c_name.0, y, c_name.1, y + 32.0), p.sub);
        self.text("Version", &self.fonts.small, rf(c_ver.0, y, c_ver.1, y + 32.0), p.sub);
        self.text("Size", &self.fonts.small, rf(c_size.0, y, c_size.1, y + 32.0), p.sub);
        self.text("Drive", &self.fonts.small, rf(c_drv.0, y, c_drv.1, y + 32.0), p.sub);
        self.text("Type", &self.fonts.small, rf(c_type.0, y, c_type.1, y + 32.0), p.sub);
        self.text("Action", &self.fonts.small, rf(c_act.0, y, c_act.1, y + 32.0), p.sub);
        self.line(x0 + 1.0, y + 31.5, x1 - 1.0, y + 31.5, p.line, 1.0);
    }

    fn installed_cols(x0: f32, x1: f32) -> ((f32, f32), (f32, f32), (f32, f32), (f32, f32), (f32, f32), (f32, f32)) {
        let act_w = 96.0;
        let type_w = 72.0;
        let drv_w = 56.0;
        let size_w = 98.0;
        let ver_w = 104.0;
        let right = x1 - 16.0;
        let c_act = (right - act_w, right);
        let c_type = (c_act.0 - 8.0 - type_w, c_act.0 - 8.0);
        let c_drv = (c_type.0 - 8.0 - drv_w, c_type.0 - 8.0);
        let c_size = (c_drv.0 - 8.0 - size_w, c_drv.0 - 8.0);
        let c_ver = (c_size.0 - 8.0 - ver_w, c_size.0 - 8.0);
        let c_name = (x0 + 18.0, (c_ver.0 - 12.0).max(x0 + 120.0));
        (c_name, c_ver, c_size, c_drv, c_type, c_act)
    }

    /// Table-formatted installed application row aligned cleanly with `draw_app_table_head`.
    fn draw_installed_table_row(&self, e: usize, p_idx: usize, i_idx: usize, x0: f32, x1: f32, y: f32) {
        let p = self.pal;
        let it = self.item(p_idx, i_idx);
        let rh = self.heights[e];
        let hot = matches!(self.hot, Some(Hit::Row(j)) if j == e);
        let warm = self.ease((ROW, e, 0), f32::from(hot), 18.0);
        self.fill(rf(x0 + 4.0, y + 3.0, x1 - 4.0, y + rh - 3.0), 9.0, alpha(p.hover, warm));
        self.push_hit(Hit::Row(e), rf(x0, y, x1, y + rh));

        let (c_name, c_ver, c_size, c_drv, c_type, c_act) = Self::installed_cols(x0, x1);
        let cy = y + rh * 0.5;
        let app_meta = crate::updates::installed::list()
            .and_then(|l| l.iter().find(|a| a.name == it.title).cloned());

        // Col 1: Icon + App Name + Publisher
        self.row_icon(it, c_name.0, cy, true);
        let tx0 = c_name.0 + 38.0;
        let _raw = crate::lang::raw();
        let publisher = app_meta.as_ref().map(|a| a.maker.as_str()).filter(|s| !s.is_empty());
        if let Some(pub_s) = publisher {
            self.text(it.title, &self.fonts.group, rf(tx0, y + 8.0, c_name.1, y + 28.0), p.text);
            self.text(pub_s, &self.fonts.small, rf(tx0, y + 28.0, c_name.1, y + 46.0), p.sub);
        } else {
            self.text(it.title, &self.fonts.group, rf(tx0, y, c_name.1, y + rh), p.text);
        }
        drop(_raw);

        if let Some(a) = app_meta {
            let ver = if a.version.is_empty() { "\u{2014}" } else { a.version.as_str() };
            self.text(ver, &self.fonts.small, rf(c_ver.0, y, c_ver.1, y + rh), p.sub);
            let sz = match (a.size_kind, a.size) {
                (crate::updates::installed::SizeKind::Estimated, k) if k > 0 && k < 1024 => format!("~{k} KB"),
                (crate::updates::installed::SizeKind::Estimated, k) if k >= 1024 && k < 1024 * 1024 => format!("~{} MB", (k + 512) / 1024),
                (crate::updates::installed::SizeKind::Estimated, k) if k >= 1024 * 1024 => format!("~{:.1} GB", f64::from(k) / 1_048_576.0),
                _ => "\u{2014}".into(),
            };
            self.text(&sz, &self.fonts.small, rf(c_size.0, y, c_size.1, y + rh), p.sub);
            let drv = if a.drive.is_empty() { "\u{2014}" } else { a.drive.as_str() };
            let dr_r = rf(c_drv.0, cy - 11.0, c_drv.0 + 38.0, cy + 11.0);
            self.fill(dr_r, 6.0, alpha(p.field, 0.9));
            self.text(drv, &self.fonts.small, rf(dr_r.left + 6.0, dr_r.top, dr_r.right - 2.0, dr_r.bottom), p.text);

            let is_msix = a.is_packaged();
            let tp_lbl = if is_msix { "Store" } else { "Win32" };
            let tp_c = if is_msix { p.accent } else { p.sub };
            let tp_r = rf(c_type.0, cy - 11.0, c_type.0 + 54.0, cy + 11.0);
            self.fill(tp_r, 6.0, alpha(tp_c, if self.dark { 0.16 } else { 0.12 }));
            self.text(tp_lbl, &self.fonts.small, rf(tp_r.left + 8.0, tp_r.top, tp_r.right - 2.0, tp_r.bottom), tp_c);
        }

        // Col 6: Uninstall button
        let br = rf(c_act.0 + 6.0, cy - 15.0, c_act.1, cy + 15.0);
        self.fill(br, 8.0, mix(p.btn, p.btn_hot, warm));
        self.stroke(rf(br.left + 0.5, br.top + 0.5, br.right - 0.5, br.bottom - 0.5), 7.5, p.line, 1.0);
        self.text("Uninstall", &self.fonts.pill, br, p.text);
    }

    fn val(&self, key: &str, def: &str) -> String {
        self.val_in("shell", key, def)
    }

    /// A setting as the small desktop shows it: from the theme that is looked at, or as it is.
    fn val_in(&self, sec: &str, key: &str, def: &str) -> String {
        if let Some(v) = self.over.borrow().as_ref().and_then(|t| t.value(&self.store, sec, key).map(|v| v.unwrap_or(def).to_string())) {
            return v;
        }
        self.store.get(sec, key).map(|v| v.trim().to_string()).filter(|v| !v.is_empty()).unwrap_or_else(|| def.to_string())
    }

    /// Theme under the mouse or the keyboard on this page, or the one that was opened.
    fn looked_at(&self) -> Option<usize> {
        if self.searching() || self.pages[self.page].id != "themes" && !(self.setting_up() && self.step == Step::Look) {
            return None;
        }
        let row = match self.hot {
            Some(Hit::Row(e) | Hit::Opt(e, _)) => Some(e),
            _ => self.focus.filter(|_| self.kb_focus),
        };
        let of = |e: usize| match self.entries.get(e) {
            Some(Entry::Row(p, i)) => match self.item(*p, *i).kind {
                Kind::Action(model::Act::ApplyTheme(n)) => Some(n),
                _ => None,
            },
            _ => None,
        };
        row.and_then(of).or(self.shown)
    }

    /// The whole desktop of a theme as a small picture.
    fn draw_look(&self, i: usize, x: f32, y: f32) {
        let (Some(cv), Some(look)) = (&self.cv, model::look(i)) else { return };
        let k = LOOK_W / LOOK_DESK;
        let clip = self.page_clip.get();
        *self.over.borrow_mut() = Some(look);
        let r = rf(0.0, 0.0, LOOK_DESK, LOOK_DESK * 9.0 / 16.0);
        // Its words are part of a picture.
        cv.scaled(k, x, y, || self.draw_stage(r, rf(0.0, (clip.top - y) / k, r.right, r.bottom)));
        *self.over.borrow_mut() = None;
        cv.set_clip(Some(clip));
    }

    /// A name on the small desktop, so that nobody takes a preview for the look of now.
    fn draw_look_name(&self, i: usize, r: D2D_RECT_F) {
        let Some(look) = model::look(i) else { return };
        let w = self.text_w(&look.name, &self.fonts.pill).min(260.0) + 44.0;
        let q = rf(r.right - w - 12.0, r.top + 8.0, r.right - 12.0, r.top + 32.0);
        self.fill(q, 12.0, D2D1_COLOR_F { r: 0.05, g: 0.05, b: 0.09, a: 0.78 });
        let c = rgb(243, 244, 250);
        self.text("\u{E7B3}", &self.fonts.icon_s, rf(q.left + 6.0, q.top, q.left + 30.0, q.bottom), c);
        self.text(&look.name, &self.fonts.pill, rf(q.left + 28.0, q.top, q.right - 8.0, q.bottom), c);
    }

    /// The desktop as it looks with these settings: background, taskbar, notch, widgets, and a window in the theme.
    fn draw_stage(&self, r: D2D_RECT_F, clip: D2D_RECT_F) {
        let Some(cv) = &self.cv else { return };
        let theme = self.over.borrow().clone();
        // Settings follows the look that is in use; the small desktop has the one of the theme.
        let dark = match (&theme, self.val("theme", "dark").as_str()) {
            (None, _) => self.dark,
            (_, "light") => false,
            (_, "system") => crate::reg::get_dword(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize", "AppsUseLightTheme") == Some(0),
            _ => true,
        };
        let p = self.pal;
        let on = |key: &str, def: &str| self.val(key, def) == "1";
        for i in (1..=5).rev() {
            let g = i as f32 * 2.0;
            self.fill(rf(r.left - g * 0.5, r.top + g, r.right + g * 0.5, r.bottom + g), 14.0 + g, D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.05, a: if self.dark { 0.06 } else { 0.022 } });
        }
        let own = theme.as_ref().and_then(|t| self.thumbs.get_wide(t.picture(&self.store)?, self.h, 640.0));
        let pic = own.or_else(|| self.stage_pic.borrow_mut().get_or_insert_with(|| self.wallpaper.picture(self.h)).clone());
        if let Some(pic) = pic {
            cv.cover(pic.id, &pic.px, pic.w, pic.h, r, 14.0);
        } else {
            let plain = crate::reg::get_string(r"Control Panel\Colors", "Background").filter(|c| !c.trim().is_empty());
            match plain {
                Some(c) => self.fill(r, 14.0, parse_color(&c)),
                None => self.glow(r, 14.0, 1.0),
            }
        }
        cv.set_clip(Some(rf(r.left.max(clip.left), r.top.max(clip.top), r.right, r.bottom)));
        let (dark_ui, light_ui) = (rgb(22, 22, 32), rgb(243, 244, 250));
        let (ui, ink) = if dark { (dark_ui, light_ui) } else { (light_ui, dark_ui) };
        let chosen = self.val("accent", "");
        let accent = if theme.is_some() && chosen.len() == 6 {
            parse_color(&chosen)
        } else {
            let mut known = self.stage_accent.get();
            let a = *known[dark as usize].get_or_insert_with(|| accent(dark));
            self.stage_accent.set(known);
            a
        };
        let cx = (r.left + r.right) * 0.5;
        // SAFETY: only reads the clock.
        let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
        let time = format!("{:02}:{:02}", t.wHour, t.wMinute);
        let _own = crate::lang::raw();

        // A taskbar at the top moves the notch and the widgets down.
        let push = if self.val("mode", "1") == "3" || on("barpos", "0") { if self.val("mode", "1") == "1" || self.val("mode", "1") == "0" { 56.0 } else { 40.0 } } else { 0.0 };
        if on("widgets", "1") {
            let aside = if self.val("barpos", "0") == "2" && self.val("mode", "1") != "3" { 52.0 } else { 0.0 };
            let c = rf(r.left + 18.0 + aside, r.top + 18.0 + push, r.left + 138.0 + aside, r.top + 82.0 + push);
            self.fill(c, 12.0, alpha(ui, 0.74));
            self.text(&time, &self.fonts.title, rf(c.left + 14.0, c.top + 4.0, c.right, c.top + 42.0), ink);
            self.fill(rf(c.left + 15.0, c.bottom - 17.0, c.left + 74.0, c.bottom - 12.0), 2.5, alpha(ink, 0.45));
            let c = rf(c.right + 10.0, c.top, c.right + 86.0, c.bottom);
            self.fill(c, 12.0, alpha(ui, 0.74));
            for i in 0..15 {
                let (x, y) = (c.left + 15.0 + (i % 5) as f32 * 11.5, c.top + 18.0 + (i / 5) as f32 * 14.0);
                self.circle(x, y, if i == 8 { 5.0 } else { 2.4 }, if i == 8 { accent } else { alpha(ink, 0.5) });
            }
        }
        let page = self.pages[self.page].id;
        if page == "dock" {
            self.stage_rect.set(r);
        }
        // Interactive Taskbar Visibility & Magnification Live Preview for the "dock" page:
        // Simulates 6 desktop scenarios (Empty, Normal, Maximized, Snapped, Edge, Hover) across all 4
        // visibility modes (Always visible, Auto hide, Dodge windows, Windows can cover), independent
        // Top bar & Dock visibility, and live Subtle/Full/Fixed/Dynamic Dock magnification under cursor.
        let is_dock_page = page == "dock";
        let scene = if is_dock_page { self.stage_scene } else { 0 };
        let dock_vis_mode = self.val("barhide", "0").parse::<i32>().unwrap_or(0).clamp(0, 3);
        let top_vis_mode = self.val("topbarhide", "0").parse::<i32>().unwrap_or(0).clamp(0, 3);
        let mode_str = self.val("mode", "1");
        let is_split = mode_str == "3";
        let eval_vis = |vm: i32, overlaps: bool| -> (bool, bool) {
            // Returns (visible_bar, raised_above_windows)
            match vm {
                1 => {
                    // Auto hide: hidden on empty desktop & windows; shown on Edge (4) or Hover (5)
                    let show = matches!(scene, 4 | 5);
                    (show, show)
                }
                2 => {
                    // Dodge windows: visible on Empty (0) & Normal non-overlapping (1); dodges on Max (2)/Snapped (3); shown on Edge (4)/Hover (5)
                    let show = !overlaps || matches!(scene, 4 | 5);
                    (show, show)
                }
                3 => {
                    // Windows can cover: always visible; covered by overlapping windows unless Edge (4) or Hover (5) raises it
                    let raised = !overlaps || matches!(scene, 4 | 5);
                    (true, raised)
                }
                _ => (true, true), // Always visible
            }
        };
        let win_overlaps_dock = matches!(scene, 2 | 3);
        let win_overlaps_top = scene == 2;
        let (dock_shown, dock_above) = if is_dock_page { eval_vis(dock_vis_mode, win_overlaps_dock) } else { (true, true) };
        let (top_shown, top_above) = if is_dock_page && is_split { eval_vis(top_vis_mode, win_overlaps_top) } else { (true, true) };

        let draw_sim_window = |above_bars: bool| {
            if !is_dock_page || scene == 0 {
                return;
            }
            let win_col = if dark { rgb(30, 32, 46) } else { rgb(250, 251, 255) };
            let win_hdr = if dark { rgb(38, 41, 58) } else { rgb(238, 241, 248) };
            let top_pad = if is_split && top_vis_mode == 0 { 30.0 } else { 0.0 };
            let bot_pad = if dock_vis_mode == 0 { 44.0 } else { 0.0 };
            let wr = match scene {
                1 => rf(r.left + 42.0, r.top + 36.0, r.right - 140.0, r.bottom - 62.0), // Normal non-overlapping
                2 => rf(r.left + 2.0, r.top + top_pad, r.right - 2.0, r.bottom - bot_pad), // Maximized
                3 => rf(r.left + 2.0, r.top + top_pad, cx - 2.0, r.bottom - bot_pad), // Snapped left
                4 | 5 => rf(r.left + 2.0, r.top + top_pad, r.right - 2.0, r.bottom - bot_pad), // Window under Edge/Hover reveal
                _ => return,
            };
            let should_draw = if above_bars {
                (dock_vis_mode == 3 && !dock_above) || (is_split && top_vis_mode == 3 && !top_above)
            } else {
                !((dock_vis_mode == 3 && !dock_above) || (is_split && top_vis_mode == 3 && !top_above))
            };
            if !should_draw {
                return;
            }
            let rad = if scene == 1 { 8.0 } else { 4.0 };
            self.fill(wr, rad, alpha(win_col, 0.94));
            self.fill(rf(wr.left, wr.top, wr.right, (wr.top + 20.0).min(wr.bottom)), rad, alpha(win_hdr, 0.96));
            self.stroke(rf(wr.left + 0.5, wr.top + 0.5, wr.right - 0.5, wr.bottom - 0.5), rad, alpha(ink, 0.16), 1.0);
            for i in 0..3 {
                self.circle(wr.right - 10.0 - i as f32 * 10.0, wr.top + 10.0, 2.2, alpha(ink, 0.45));
            }
            self.fill(rf(wr.left + 12.0, wr.top + 8.0, (wr.left + 68.0).min(wr.right - 40.0), wr.top + 12.0), 2.0, alpha(ink, 0.65));
            self.fill(rf(wr.left + 14.0, wr.top + 32.0, (wr.left + 130.0).min(wr.right - 16.0), wr.top + 37.0), 2.5, alpha(ink, 0.28));
            self.fill(rf(wr.left + 14.0, wr.top + 46.0, (wr.left + 96.0).min(wr.right - 16.0), wr.top + 51.0), 2.5, alpha(ink, 0.18));
        };
        draw_sim_window(false);

        if matches!(page, "appearance" | "themes") {
            let c = rf(r.right - 246.0, r.top + 30.0 + push, r.right - 30.0, r.top + push + if page == "themes" { 116.0 } else { 138.0 });
            if c.left > cx + 70.0 {
                for i in (1..=4).rev() {
                    let g = i as f32 * 2.0;
                    self.fill(rf(c.left - g, c.top - g + 4.0, c.right + g, c.bottom + g + 4.0), 10.0 + g, D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.06 });
                }
                let see = match self.val_in("files", "surface", "mica").as_str() {
                    "glass" => self.val_in("files", "opacity", "100").parse::<f32>().unwrap_or(100.0).clamp(40.0, 100.0) / 100.0,
                    _ => 1.0,
                };
                self.fill(c, 10.0, alpha(if dark { rgb(32, 31, 46) } else { rgb(252, 252, 255) }, see));
                for i in 0..3 {
                    self.circle(c.right - 14.0 - i as f32 * 12.0, c.top + 13.0, 2.4, alpha(ink, 0.4));
                }
                self.fill(rf(c.left + 14.0, c.top + 11.0, c.left + 62.0, c.top + 16.0), 2.5, alpha(ink, 0.75));
                for (i, w) in [120.0f32, 160.0, 92.0].into_iter().enumerate() {
                    let y = c.top + 38.0 + i as f32 * 14.0;
                    self.fill(rf(c.left + 14.0, y, c.left + 14.0 + w, y + 5.0), 2.5, alpha(ink, 0.26));
                }
                self.fill(rf(c.right - 74.0, c.bottom - 26.0, c.right - 14.0, c.bottom - 10.0), 5.0, accent);
            }
        }
        if on("notch", "1") {
            let nt = r.top + push;
            let c = match self.val("notchstyle", "0").as_str() {
                "1" => alpha(ui, 0.30),
                "2" => rgb(10, 10, 16),
                "3" => accent,
                "4" => parse_color(&self.val("notchcolor", "141828")),
                _ => rgb(14, 14, 22),
            };
            let a = self.val("notchopacity", "84").parse::<f32>().unwrap_or(84.0) / 100.0;
            let light = c.r + c.g + c.b > 1.8;
            let c = alpha(c, if c.a < 1.0 { 1.0 } else { a.clamp(0.2, 1.0) });
            self.fill(rf(cx - 82.0, nt - if push > 0.0 { 0.0 } else { 20.0 }, cx + 82.0, nt + 25.0), 13.0, c);
            let on_c = if light { dark_ui } else { light_ui };
            self.text("\u{E8D6}", &self.fonts.icon_s, rf(cx - 74.0, nt, cx - 50.0, nt + 24.0), on_c);
            self.fill(rf(cx - 44.0, nt + 9.5, cx + 28.0, nt + 14.5), 2.5, alpha(on_c, 0.65));
            for (i, high) in [4.0f32, 8.0, 5.5, 9.0].into_iter().enumerate() {
                let x = cx + 48.0 + i as f32 * 6.0;
                self.fill(rf(x, nt + 12.0 - high * 0.5, x + 3.0, nt + 12.0 + high * 0.5), 1.5, accent);
            }
        }

        // The taskbar.
        let plain = if dark { dark_ui } else { light_ui };
        let base = match self.val("tbcolormode", "0").as_str() {
            "1" => plain,
            "2" => parse_color(&self.val("tbcolor", "12162E")),
            _ => mix(plain, accent, if dark { 0.30 } else { 0.22 }),
        };
        let see = on("glass", "1") && self.val("tbstyle", "0") != "3";
        let a = if see { (self.val("tbopacity", "70").parse::<f32>().unwrap_or(70.0) / 100.0).clamp(0.06, 1.0) } else { 1.0 };
        let bar = alpha(base, a);
        // What stands on the bar has to stand out from it.
        let on_bar = if base.r * 0.3 + base.g * 0.6 + base.b * 0.1 > 0.55 && a > 0.35 { dark_ui } else if a > 0.35 { light_ui } else { ink };
        let bar_k = (self.val("barsize", "100").parse::<f32>().unwrap_or(100.0) / 100.0).clamp(0.8, 1.4);
        let icon_k = (self.val("bariconsize", "100").parse::<f32>().unwrap_or(100.0) / 100.0).clamp(0.7, 1.5);
        let icon = (if on("small", "0") { 18.0 } else { 23.0 } * bar_k * icon_k).clamp(14.0, 34.0);
        if matches!(page, "themes" | "notch") {
            self.draw_pops(r, ui, ink, accent, push);
        }
        // Left edge of a taskbar that is `w` wide.
        let side = |w: f32| match self.val("baralign", "0").as_str() {
            "1" => r.left + 16.0,
            "2" => r.right - 16.0 - w,
            _ => cx - w * 0.5,
        };
        let (step, high) = (icon + 11.0, icon + 17.0);
        let search = on("search", "1");
        let apps = ["aetherfiles.exe", "aetherphotos.exe", "aethermedia.exe", "aethernotepad.exe", "aethercalc.exe"];
        let clock = on("trayclock", "1");
        let first = step * if search { 2.0 } else { 1.0 };
        let mid = step * apps.len() as f32;
        let last = if clock { 50.0 } else { 0.0 };
        let mode = self.val("mode", "1");
        let split = mode == "3";
        let up = split || on("barpos", "0"); // on(..) = the value is 1
        let bottom = match (up, mode.as_str()) {
            (true, "2" | "3") => r.top + high,
            (true, _) => r.top + 12.0 + high,
            (_, "2") => r.bottom,
            _ => r.bottom - 12.0,
        };
        let stands = match self.val("barpos", "0").as_str() {
            "2" => 1,
            "3" => 2,
            _ => 0,
        };
        if stands != 0 && !split {
            // At the side: everything in one column.
            let n = 1 + search as usize + apps.len() + clock as usize;
            let step = step.min((r.bottom - r.top - 24.0) / n as f32);
            let icon = icon.min(step - 6.0);
            let len = step * n as f32 + 10.0;
            let full = mode == "2";
            let edge = if full { 0.0 } else { 10.0 };
            let l = if stands == 1 { r.left + edge } else { r.right - edge - high };
            let t = match self.val("baralign", "0").as_str() {
                _ if full && !on("iconsleft", "0") => (r.top + r.bottom - len) * 0.5,
                "1" if !full => r.top + 10.0,
                "2" if !full => r.bottom - 10.0 - len,
                _ if full => r.top + 6.0,
                _ => (r.top + r.bottom - len) * 0.5,
            };
            if full {
                self.fill(rf(l, r.top, l + high, r.bottom), 0.0, bar);
            } else {
                self.fill(rf(l, t, l + high, t + len), 12.0, bar);
                self.stroke(rf(l + 0.5, t + 0.5, l + high - 0.5, t + len - 0.5), 11.5, alpha(on_bar, 0.14), 1.0);
            }
            let mid = l + high * 0.5;
            let row = |i: usize| t + 5.0 + step * (i as f32 + 0.5);
            let half = icon * 0.43;
            for (i, c) in [rgb(76, 206, 255), rgb(36, 178, 255), rgb(18, 150, 245), rgb(0, 120, 212)].into_iter().enumerate() {
                let (x, y) = (mid - half + (i % 2) as f32 * (half + 0.8), row(0) - half + (i / 2) as f32 * (half + 0.8));
                self.fill(rf(x, y, x + half - 0.8, y + half - 0.8), 1.5, c);
            }
            if search {
                self.text("\u{E721}", &self.fonts.icon_s, rf(l, row(1) - 14.0, l + high, row(1) + 14.0), on_bar);
            }
            for (i, exe) in apps.into_iter().enumerate() {
                let h = self.app_icon(exe, icon);
                if !h.0.is_null() {
                    cv.icon(h, mid - icon * 0.5, row(1 + search as usize + i) - icon * 0.5, icon, 1.0);
                }
            }
            if clock {
                self.text(&time, &self.fonts.pill, rf(l, row(n - 1) - 12.0, l + high, row(n - 1) + 12.0), on_bar);
            }
            self.stroke(rf(r.left + 0.5, r.top + 0.5, r.right - 0.5, r.bottom - 0.5), 13.5, p.line, 1.0);
            return;
        }
        let (top, cy) = (bottom - high, bottom - high * 0.5);
        // Live interactive Dock Magnification computation for the preview Dock (Zero config writes).
        let zm = self.val("barzoom", "1").parse::<i32>().unwrap_or(1).clamp(0, 2);
        let zm_max = self.val("barzoom_max", "160").parse::<f32>().unwrap_or(160.0).clamp(110.0, 200.0);
        let zm_rad = self.val("barzoom_radius", "26").parse::<f32>().unwrap_or(26.0).clamp(15.0, 40.0) / 10.0;
        let zm_curve = self.val("barzoom_curve", "0").parse::<i32>().unwrap_or(0).clamp(0, 2);
        let zm_lift = self.val("barzoom_lift", "10").parse::<f32>().unwrap_or(10.0).clamp(0.0, 24.0);
        let zm_nb = self.val("barzoom_neighbor", "100").parse::<f32>().unwrap_or(100.0).clamp(20.0, 100.0) / 100.0;
        let zm_dyn = zm == 2 && self.val("barzoom_len", "1") != "0";

        let base_x_apps = match mode.as_str() {
            "0" => side(first + mid + last + if clock { 48.0 } else { 24.0 }) + first + 24.0,
            "2" => cx - (first + mid) * 0.5 + first,
            "3" => side(mid),
            _ => side(first + mid + last) + first,
        };
        let dock_y_mid = if split { r.bottom - 12.0 - high * 0.5 } else { cy };
        let mut mag_scales = [1.0f32; 5];
        let mut mag_shifts = [0.0f32; 5];
        let mut mag_extra_w = 0.0f32;
        if is_dock_page && dock_shown && zm > 0 {
            let ptr_x = if let Some((mx, my)) = self.stage_mouse.get() {
                if (my - dock_y_mid).abs() <= high * 1.15 && mx >= base_x_apps - step * 0.6 && mx <= base_x_apps + mid + step * 0.6 {
                    Some(mx)
                } else {
                    None
                }
            } else if scene == 5 {
                Some(base_x_apps + step * 2.5)
            } else {
                None
            };
            if let Some(px) = ptr_x {
                if zm == 1 {
                    // Subtle: strictly single hovered icon, zero neighbor change, zero dock length change.
                    let subtle_peak = ((zm_max.min(145.0) - 100.0) / 100.0).clamp(0.10, 0.45);
                    let best = ((px - base_x_apps) / step).floor() as isize;
                    if (0..5).contains(&best) {
                        mag_scales[best as usize] = 1.0 + subtle_peak;
                    }
                } else {
                    // Full magnification with live curve, radius, neighbor scaling, and Fixed/Dynamic length.
                    let peak = ((zm_max - 100.0) / 100.0).clamp(0.10, 1.0);
                    let radius = step * zm_rad;
                    let mut extras = [0.0f32; 5];
                    for i in 0..5 {
                        let icx = base_x_apps + step * (i as f32 + 0.5);
                        let d = (icx - px).abs();
                        if d < radius {
                            let t = (d / radius).clamp(0.0, 1.0);
                            let mut w = match zm_curve {
                                1 => {
                                    let raw = (-4.5 * t * t).exp();
                                    let edge = (-4.5_f32).exp();
                                    ((raw - edge) / (1.0 - edge)).clamp(0.0, 1.0)
                                }
                                2 => (1.0 - t).max(0.0),
                                _ => (std::f32::consts::FRAC_PI_2 * t).cos().powi(2),
                            };
                            if d > step * 0.45 {
                                let blend = ((d - step * 0.45) / (step * 0.55)).clamp(0.0, 1.0);
                                w *= 1.0 - blend * (1.0 - zm_nb);
                            }
                            let b = peak * w;
                            mag_scales[i] = 1.0 + b;
                            if zm_dyn {
                                extras[i] = icon * b * 0.85;
                                mag_extra_w += extras[i];
                            }
                        }
                    }
                    if zm_dyn && mag_extra_w > 0.1 {
                        let mut acc = -mag_extra_w * 0.5;
                        for i in 0..5 {
                            mag_shifts[i] = acc + extras[i] * 0.5;
                            acc += extras[i];
                        }
                    }
                }
            }
        }

        let pill = |l: f32, w: f32| {
            let q = rf(l - 7.0, top, l + w + 7.0, bottom);
            self.fill(q, 12.0, bar);
            self.stroke(rf(q.left + 0.5, q.top + 0.5, q.right - 0.5, q.bottom - 0.5), 11.5, alpha(on_bar, 0.14), 1.0);
        };
        // Where the three groups begin.
        let (x_start, x_apps, x_clock) = match mode.as_str() {
            "0" => {
                let all = first + mid + mag_extra_w + last + if clock { 48.0 } else { 24.0 };
                let l = side(all);
                if dock_shown {
                    pill(l, first);
                    pill(l + first + 24.0, mid + mag_extra_w);
                    if clock {
                        pill(l + first + mid + mag_extra_w + 48.0, last);
                    }
                }
                (l, l + first + 24.0 + mag_extra_w * 0.5, l + first + mid + mag_extra_w + 48.0)
            }
            "2" => {
                if dock_shown {
                    self.fill(rf(r.left, if up { top - 16.0 } else { top }, r.right, if up { bottom } else { bottom + 16.0 }), 0.0, bar);
                }
                let l = cx - (first + mid) * 0.5;
                (l, l + first, r.right - last - 16.0)
            }
            "3" => {
                if top_shown {
                    self.fill(rf(r.left, top - 16.0, r.right, bottom), 0.0, bar);
                } else if is_dock_page {
                    // Subtle 2px edge activation hint when Top Bar is hidden
                    self.fill(rf(cx - 38.0, r.top + 2.0, cx + 38.0, r.top + 5.0), 1.5, alpha(accent, 0.75));
                }
                let l = side(mid + mag_extra_w);
                if dock_shown {
                    let (t, b) = (r.bottom - 12.0 - high, r.bottom - 12.0);
                    self.fill(rf(l - 7.0, t, l + mid + mag_extra_w + 7.0, b), 12.0, bar);
                    self.stroke(rf(l - 6.5, t + 0.5, l + mid + mag_extra_w + 6.5, b - 0.5), 11.5, alpha(on_bar, 0.14), 1.0);
                } else if is_dock_page {
                    self.fill(rf(cx - 38.0, r.bottom - 5.0, cx + 38.0, r.bottom - 2.0), 1.5, alpha(accent, 0.75));
                }
                (r.left + 12.0, l + mag_extra_w * 0.5, r.right - last - 16.0)
            }
            _ => {
                let l = side(first + mid + mag_extra_w + last);
                if dock_shown {
                    pill(l, first + mid + mag_extra_w + last);
                } else if is_dock_page {
                    self.fill(rf(cx - 38.0, r.bottom - 5.0, cx + 38.0, r.bottom - 2.0), 1.5, alpha(accent, 0.75));
                }
                (l, l + first + mag_extra_w * 0.5, l + first + mid + mag_extra_w)
            }
        };
        let show_top_items = if split { top_shown } else { dock_shown };
        if show_top_items {
            let (sx, half) = (x_start + step * 0.5, icon * 0.43);
            for (i, c) in [rgb(76, 206, 255), rgb(36, 178, 255), rgb(18, 150, 245), rgb(0, 120, 212)].into_iter().enumerate() {
                let (dx, dy) = ((i % 2) as f32, (i / 2) as f32);
                let (l, t) = (sx - half + dx * (half + 0.8), cy - half + dy * (half + 0.8));
                self.fill(rf(l, t, l + half - 0.8, t + half - 0.8), 1.5, c);
            }
            if search {
                self.text("\u{E721}", &self.fonts.icon_s, rf(x_start + step, top, x_start + step * 2.0, bottom), on_bar);
            }
        }
        if dock_shown {
            for (i, exe) in apps.into_iter().enumerate() {
                let h = self.app_icon(exe, icon);
                if !h.0.is_null() {
                    let sc = mag_scales[i];
                    let isz = (icon * sc).min(icon * 1.85);
                    let grow = (isz - icon).max(0.0);
                    let lift_px = if sc > 1.005 { grow * 0.55 + (zm_lift * 0.45) * ((sc - 1.0) / 0.6).clamp(0.0, 1.0) } else { 0.0 };
                    let ay = (if split { r.bottom - 12.0 - high * 0.5 } else { cy }) - lift_px;
                    let ax = x_apps + step * (i as f32 + 0.5) + mag_shifts[i];
                    cv.icon(h, ax - isz * 0.5, ay - isz * 0.5, isz, 1.0);
                }
            }
        }
        if clock && show_top_items {
            self.text(&time, &self.fonts.pill, rf(x_clock, top, x_clock + last, bottom), on_bar);
        }
        // In "Windows can cover" mode when unraised, draw the simulated window ABOVE the taskbar.
        draw_sim_window(true);
        // Interactive scenario pills on the "dock" page so users can preview every visibility & magnification mode live.
        if is_dock_page {
            let labels = ["Empty", "Normal", "Maximized", "Snapped", "Edge", "Hover"];
            let py = r.top + 8.0;
            let mut px = r.left + 10.0;
            for (idx, lbl) in labels.iter().enumerate() {
                let pw = self.text_w(lbl, &self.fonts.small) + 16.0;
                let pr = rf(px, py, px + pw, py + 22.0);
                let active = scene == idx as u8;
                let hot = self.heat(Hit::StageScene(idx as u8));
                let bg = if active {
                    accent
                } else {
                    alpha(ui, 0.72 + 0.18 * hot)
                };
                let fg = if active { p.on_accent } else { ink };
                self.fill(pr, 11.0, bg);
                self.stroke(rf(pr.left + 0.5, pr.top + 0.5, pr.right - 0.5, pr.bottom - 0.5), 10.5, alpha(ink, 0.14), 1.0);
                self.text(lbl, &self.fonts.small, rf(pr.left + 8.0, pr.top, pr.right - 4.0, pr.bottom), fg);
                self.push_hit(Hit::StageScene(idx as u8), pr);
                px += pw + 5.0;
            }
            if scene == 4 {
                // Edge hover indicator dot at bottom edge
                self.circle(cx, r.bottom - 4.0, 4.0, accent);
            }
        }
        self.stroke(rf(r.left + 0.5, r.top + 0.5, r.right - 0.5, r.bottom - 0.5), 13.5, p.line, 1.0);
    }

    /// Split `s` into at most two lines that fit `w` (the second line gets an ellipsis if still too long).
    fn wrap2(&self, s: &str, f: &Font, w: f32) -> (String, Option<String>) {
        // In the language on screen first: half a sentence has no translation.
        let s = &*crate::lang::tr(s);
        if self.text_w(s, f) <= w {
            return (s.to_string(), None);
        }
        let mut cut = 0;
        for (i, _) in s.match_indices(' ') {
            if self.text_w(&s[..i], f) > w {
                break;
            }
            cut = i;
        }
        if cut == 0 {
            return (s.to_string(), None);
        }
        (s[..cut].to_string(), Some(s[cut + 1..].to_string()))
    }

    /// A notification and the volume on the small desktop, where the settings put them outside the notch.
    fn draw_pops(&self, r: D2D_RECT_F, ui: D2D1_COLOR_F, ink: D2D1_COLOR_F, accent: D2D1_COLOR_F, push: f32) {
        let on = |key: &str, def: &str| self.val(key, def) == "1";
        let notch = on("notch", "1");
        let (back, ink, fill) = match self.val("poplook", "0").as_str() {
            "1" => (ui, ink, accent),
            "2" => {
                let c = if accent.r * 0.3 + accent.g * 0.6 + accent.b * 0.1 > 0.55 { rgb(22, 22, 32) } else { rgb(243, 244, 250) };
                (accent, c, c)
            }
            _ => (alpha(ui, 0.78), ink, accent),
        };
        let side = self.val("barpos", "0");
        // The room between the taskbars.
        let low = if matches!(side.as_str(), "1" | "2" | "3") && self.val("mode", "1") != "3" { 10.0 } else { 58.0 };
        let (top, bottom) = (r.top + push + 10.0, r.bottom - low);
        if on("notchnotif", "1") && (on("notifstyle", "0") || !notch) {
            let at = self.val("notifpos", "0");
            let (w, h) = (136.0, 36.0);
            let l = if matches!(at.as_str(), "2" | "3") { r.left + 14.0 + if side == "2" { 46.0 } else { 0.0 } } else { r.right - 14.0 - w - if side == "3" { 46.0 } else { 0.0 } };
            let t = if matches!(at.as_str(), "1" | "3") { top } else { bottom - h };
            self.fill(rf(l, t, l + w, t + h), 9.0, back);
            self.stroke(rf(l + 0.5, t + 0.5, l + w - 0.5, t + h - 0.5), 8.5, alpha(ink, 0.12), 1.0);
            self.fill(rf(l + 9.0, t + 9.0, l + 27.0, t + 27.0), 5.0, alpha(fill, 0.9));
            self.fill(rf(l + 35.0, t + 11.0, l + 92.0, t + 15.5), 2.2, alpha(ink, 0.8));
            self.fill(rf(l + 35.0, t + 21.0, l + 120.0, t + 25.0), 2.0, alpha(ink, 0.36));
        }
        let hud = self.val("hudstyle", "0");
        if !on("notchhud", "1") || hud == "0" && notch {
            return;
        }
        let cx = (r.left + r.right) * 0.5;
        let track = alpha(ink, 0.2);
        match hud.as_str() {
            "2" => {
                let (l, m) = (r.right - 40.0 - if side == "3" { 46.0 } else { 0.0 }, (top + bottom) * 0.5 - 14.0);
                self.fill(rf(l, m - 34.0, l + 20.0, m + 34.0), 10.0, back);
                self.fill(rf(l + 8.0, m - 25.0, l + 12.0, m + 25.0), 2.0, track);
                self.fill(rf(l + 8.0, m - 5.0, l + 12.0, m + 25.0), 2.0, fill);
            }
            "3" => {
                let t = bottom - 66.0;
                self.fill(rf(cx - 30.0, t, cx + 30.0, t + 60.0), 9.0, back);
                self.text("\u{E767}", &self.fonts.icon, rf(cx - 13.0, t + 10.0, cx + 13.0, t + 36.0), ink);
                self.fill(rf(cx - 21.0, t + 45.0, cx + 21.0, t + 49.0), 1.0, track);
                self.fill(rf(cx - 21.0, t + 45.0, cx + 6.0, t + 49.0), 1.0, fill);
            }
            _ => {
                let t = bottom - 22.0;
                self.fill(rf(cx - 52.0, t, cx + 52.0, t + 20.0), 10.0, back);
                self.fill(rf(cx - 42.0, t + 6.0, cx - 34.0, t + 14.0), 4.0, alpha(ink, 0.8));
                self.fill(rf(cx - 26.0, t + 8.5, cx + 40.0, t + 11.5), 1.5, track);
                self.fill(rf(cx - 26.0, t + 8.5, cx + 14.0, t + 11.5), 1.5, fill);
            }
        }
    }

    fn row_icon(&self, it: &Item, x: f32, cy: f32, enabled: bool) {
        let exe = match it.kind {
            Kind::SmartModule(ModuleId::Shell) => Some("aethershell.exe"),
            Kind::SmartModule(ModuleId::Files) => Some("aetherfiles.exe"),
            Kind::SmartModule(ModuleId::App(a)) => Some(a.aether_exe()),
            _ => None,
        };
        if let (Some(exe), Some(cv)) = (exe, &self.cv) {
            let h = self.app_icon(exe, 26.0);
            if !h.0.is_null() {
                cv.icon(h, x, cy - 13.0, 26.0, if enabled { 1.0 } else { 0.45 });
                return;
            }
        }
        // The app's own icon, once it was read.
        if let (Kind::Action(model::Act::UpdApp(_) | model::Act::GetApp(_) | model::Act::Uninstall(_)), Some(cv)) = (&it.kind, &self.cv) {
            if let Some(h) = crate::updates::installed::icon(it.title) {
                cv.icon(h, x - 1.0, cy - 14.0, 28.0, if enabled { 1.0 } else { 0.45 });
                return;
            }
        }
        let glyph = match (it.icon, &it.kind) {
            ('\0', Kind::SmartModule(_)) => '\u{E71D}',
            ('\0', Kind::ListMember { .. }) => '\u{E7E8}',
            ('\0', _) => '\u{E713}',
            (c, _) => c,
        };
        let c = if enabled { self.pal.text } else { self.pal.faint };
        self.text(&glyph.to_string(), &self.fonts.icon, rf(x, cy - 13.0, x + 26.0, cy + 13.0), c);
    }

    fn draw_row(&self, e: usize, pi: usize, ii: usize, x0: f32, x1: f32, y: f32) {
        let p = self.pal;
        let it = self.item(pi, ii);
        if matches!(it.kind, Kind::SmartPreset) {
            return self.draw_mode_cards(e, x0, x1, y);
        }
        if matches!(it.kind, Kind::HotspotCard) {
            return self.draw_hotspot_card(e, x0, x1, y);
        }
        if matches!(it.kind, Kind::AccountHero) {
            return self.draw_account_hero(e, x0, x1, y);
        }
        if nearby::in_list(&it.kind) && self.near_page() {
            return self.draw_near(e, &it.kind, x0, x1, y);
        }
        let rh = self.heights[e];
        let enabled = self.store.req_ok(it);
        let hot = enabled && matches!(self.hot, Some(Hit::Row(j)) | Some(Hit::Opt(j, _)) | Some(Hit::Drop(j)) if j == e);
        let warm = self.ease((ROW, e, 0), f32::from(hot && row_clickable(it)), 18.0);
        self.fill(rf(x0 + 4.0, y + 4.0, x1 - 4.0, y + rh - 4.0), 10.0, alpha(p.hover, warm));
        if self.guide_target_entry() == Some(e) {
            self.fill(rf(x0 + 3.0, y + 3.0, x1 - 3.0, y + rh - 3.0), 10.0, alpha(p.accent, if self.dark { 0.14 } else { 0.09 }));
            self.stroke(rf(x0 + 3.0, y + 3.0, x1 - 3.0, y + rh - 3.0), 10.0, p.accent, 2.0);
        } else if self.kb_focus && self.focus == Some(e) {
            self.stroke(rf(x0 + 3.0, y + 3.0, x1 - 3.0, y + rh - 3.0), 8.0, p.accent, 2.0);
        }
        self.push_hit(Hit::Row(e), rf(x0, y, x1, y + rh));

        let gallery = matches!(it.kind, Kind::Gallery | Kind::Videos);
        let tiles = it.look == Look::SwitchTiles || gallery;
        let cy = y + if tiles { ROW_H * 0.5 } else { rh * 0.5 };
        let right = x1 - 18.0;
        let look = if let Kind::Action(model::Act::ApplyTheme(i)) = it.kind { Some(i) } else { None };
        match look {
            Some(i) => self.draw_look(i, x0 + 14.0, y + (rh - LOOK_W * 9.0 / 16.0) * 0.5),
            None => self.row_icon(it, x0 + 16.0, cy, enabled),
        }

        // The control is drawn first so the text knows how much room is left.
        let left = if tiles { right } else { self.draw_control(e, it, right, cy, enabled, hot) };
        let tx0 = x0 + if look.is_some() { LOOK_W + 32.0 } else { 58.0 };
        let tw = (left - 16.0 - tx0).max(60.0);
        let (tc, dc) = if enabled { (p.text, p.sub) } else { (p.faint, p.faint) };
        let desc = if enabled { self.row_desc(it) } else { self.req_reason(it) };
        let (d1, d2) = self.wrap2(&desc, &self.fonts.small, tw);
        let bar = if d2.is_none() { update_part(it) } else { None };
        let ty = cy - if d2.is_some() { 28.0 } else if bar.is_some() { 25.0 } else if d1.is_empty() { 11.0 } else { 20.0 };
        // Names of apps and Windows updates stay as they are.
        let name = matches!(it.kind, Kind::Action(model::Act::UpdApp(_) | model::Act::GetApp(_) | model::Act::SpaceGo(_) | model::Act::SpaceAppRemove(_) | model::Act::UpdInfo | model::Act::Uninstall(_))).then(crate::lang::raw);
        self.text(it.title, &self.fonts.group, rf(tx0, ty, tx0 + tw, ty + 21.0), tc);
        drop(name);
        if enabled && self.store.is_custom(it) {
            // "Changed from default" marker.
            let w = self.text_w(it.title, &self.fonts.group);
            if w + 14.0 < tw {
                self.circle(tx0 + w + 9.0, ty + 11.0, 2.5, p.accent);
            }
        }
        if let Some(look) = look.and_then(model::look) {
            // How much it asks of the PC, beside its name.
            let (word, c) = match look.weight {
                0 => ("Light on the PC", rgb(46, 176, 110)),
                1 => ("Medium", p.sub),
                _ => ("Heavy on the PC", rgb(224, 138, 40)),
            };
            let l = tx0 + self.text_w(it.title, &self.fonts.group) + 12.0;
            let w = self.text_w(word, &self.fonts.small) + 16.0;
            if l + w < tx0 + tw {
                self.fill(rf(l, ty + 2.0, l + w, ty + 20.0), 9.0, alpha(c, 0.16));
                self.text(word, &self.fonts.small, rf(l + 8.0, ty + 2.0, l + w, ty + 20.0), c);
            }
        }
        self.text(&d1, &self.fonts.small, rf(tx0, ty + 21.0, tx0 + tw, ty + 38.0), dc);
        if let Some(d2) = d2 {
            self.text(&d2, &self.fonts.small, rf(tx0, ty + 37.0, tx0 + tw, ty + 54.0), dc);
        }
        if let Some((part, paused)) = bar {
            // The bar glides from one report to the next.
            let part = self.ease_from((BAR, e, 0), 0.0, part, 7.0);
            let (l, r, t) = (tx0, tx0 + tw - 8.0, ty + 43.0);
            self.fill(rf(l, t, r, t + 4.0), 2.0, p.track);
            let done = rf(l, t, l + ((r - l) * part).max(4.0), t + 4.0);
            let live = self.ease((BAR, e, 1), f32::from(!paused), 8.0);
            self.fill(done, 2.0, alpha(p.faint, 1.0 - live));
            self.glow(done, 2.0, live);
        }
        if gallery {
            self.draw_gallery(e, &it.kind, tx0, right, y + ROW_H);
        } else if tiles {
            self.draw_tiles(e, it, tx0, right, y + ROW_H, enabled);
        }
    }

    /// Row description; a few rows show their live value instead.
    fn row_desc(&self, it: &Item) -> String {
        match it.kind {
            Kind::Place { .. } if self.store.get(it.sec, it.key).is_some_and(|v| v.trim() == crate::places::AUTO) => {
                match crate::places::last() {
                    Some((p, crate::places::From::Position)) => format!("{} \u{2014} from Windows Location", p.name),
                    Some((p, crate::places::From::TimeZone)) => {
                        if crate::places::location_consent_off() {
                            format!("Estimated from time zone ({}) \u{2014} Windows Location is off in Privacy. Turn it on or pick your city.", p.name)
                        } else {
                            format!("Estimated from time zone ({}) \u{2014} Windows gave no position. Pick your city or enable Location.", p.name)
                        }
                    }
                    None => "Looking for where you are\u{2026}".into(),
                }
            }
            Kind::Action(model::Act::ChooseScreenshotFolder) => {
                crate::snip::screenshot_dir(&self.store.get("capture", "folder").unwrap_or_default())
            }
            Kind::Action(model::Act::KeyApp(n)) => {
                let p = self.store.get("keys", &format!("app{n}path")).unwrap_or_default();
                p.rsplit('\\').next().filter(|n| !n.is_empty()).map_or_else(|| it.desc.to_string(), str::to_string)
            }
            Kind::Action(model::Act::LaunchTarget("ms-settings:display")) => model::display_text(),
            Kind::Action(model::Act::LaunchTarget("ms-settings:batterysaver-usagedetails")) => crate::battery::health().map(|h| h.text()).unwrap_or_default(),
            Kind::LiveChoice { id: model::LiveChoiceId::PowerPlan, .. } => {
                model::battery_text().map_or_else(|| it.desc.to_string(), |b| format!("Battery: {b}"))
            }
            Kind::LiveToggle(sw) if model::locked(sw) => "Your organization or this PC's administrator decides this".to_string(),
            Kind::Action(model::Act::UpdWindowsCheck) => {
                let restart = crate::updates::pending::ready();
                crate::updates::with(|s| crate::updates::win_text(s, restart))
            }
            Kind::Action(model::Act::UpdInfo) => crate::updates::with(|s| crate::updates::win_item_text(s, it.title, it.desc)),
            Kind::Action(model::Act::UpdAppsCheck) => crate::updates::with(|s| crate::updates::apps_text(s)),
            Kind::Action(model::Act::UpdApp(i)) => {
                crate::updates::with(|s| s.app_list.get(i).map(|a| crate::updates::app_text(s, a)).unwrap_or_default())
            }
            Kind::Action(model::Act::GetApp(i)) => crate::updates::bundle::text(i),
            Kind::Action(model::Act::GameBarAction) => {
                if crate::gamebar::is_repairing() {
                    "Registering Game Bar for this account\u{2026}".into()
                } else {
                    match crate::gamebar::cached() {
                        crate::gamebar::Status::Installed(_) if crate::gamebar::is_enabled() => {
                            "Ready \u{2014} press Win+G to open the overlay".into()
                        }
                        crate::gamebar::Status::Installed(_) => {
                            "Installed, currently disabled \u{2014} click Enable to turn on Win+G".into()
                        }
                        crate::gamebar::Status::NeedsRegistration(_) => {
                            "Installed on this PC, but not registered for this account".into()
                        }
                        crate::gamebar::Status::NotInstalled => "Not installed \u{2014} get it from Microsoft Store".into(),
                    }
                }
            }
            Kind::Action(model::Act::GameBarToggle) => {
                if crate::gamebar::is_enabled() {
                    "Enabled \u{2014} Win+G and Game Bar capture are allowed".into()
                } else {
                    "Disabled \u{2014} Game Bar is turned off in Windows settings".into()
                }
            }
            Kind::Action(model::Act::ToggleWinWidgets) => match crate::win_widgets_policy::state() {
                crate::win_widgets_policy::PolicyState::WindowsOn => {
                    "On \u{2014} Windows' own Widgets panel is allowed".into()
                }
                crate::win_widgets_policy::PolicyState::TurnedOffByAether => {
                    "Off \u{2014} Turned off by AetherRS policy (all accounts)".into()
                }
                crate::win_widgets_policy::PolicyState::ManagedByOrg(_) => {
                    "Managed by your administrator or organization (not modified by AetherRS)".into()
                }
            },
            Kind::Action(model::Act::CheckUpdates) => {
                format!("{} \u{00B7} {}", crate::version::display_full(), crate::lang::tr("Check for a newer release on GitHub"))
            }
            Kind::Action(model::Act::PerfMetric(k)) => match model::perf_stats::snapshot() {
                Some(s) => match k {
                    0 => s.cpu_text,
                    1 => s.ram_text,
                    2 => s.gpu_text,
                    3 => s.disk_text,
                    4 => s.procs_text,
                    5 => s.startup_text,
                    6 => s.aether_text,
                    _ => it.desc.to_string(),
                },
                None => {
                    model::perf_stats::refresh_async();
                    it.desc.to_string()
                }
            },
            Kind::Action(model::Act::NetInfo(k)) => {
                let s = model::net_info::snapshot();
                match k {
                    0 => s.wifi_summary,
                    1 => format!("{} \u{00B7} {}", s.ethernet_summary, s.ethernet_details),
                    2 => match s.flight_mode {
                        Some(true) => "On \u{2014} Wireless radios disabled (click to manage in Windows Settings)".into(),
                        Some(false) => "Off \u{2014} Normal wireless operation (click to toggle in Windows Settings)".into(),
                        None => "Status unavailable on this PC (click to open Windows Flight Mode)".into(),
                    },
                    3 => {
                        if s.dialup_profiles.is_empty() {
                            "No dial-up connections configured (click to open Dial-up)".into()
                        } else {
                            format!("{} profile(s): {}", s.dialup_profiles.len(), s.dialup_profiles.join(", "))
                        }
                    }
                    5 => it.desc.to_string(),
                    6 => format!("{} \u{00B7} {}", s.wifi_summary, s.ethernet_summary),
                    7 => {
                        let a = model::privacy_activity::query_active_media();
                        model::privacy_activity::format_activity_summary(&a)
                    }
                    8 => {
                        let mut p = Vec::new();
                        if !s.ethernet_desc.is_empty() { p.push(s.ethernet_desc); }
                        if !s.ethernet_ipv4.is_empty() { p.push(format!("IPv4 {}", s.ethernet_ipv4)); }
                        if !s.ethernet_gateway.is_empty() { p.push(format!("GW {}", s.ethernet_gateway)); }
                        if !s.ethernet_dns.is_empty() { p.push(format!("DNS {}", s.ethernet_dns)); }
                        if !s.ethernet_mac.is_empty() { p.push(format!("MAC {}", s.ethernet_mac)); }
                        if p.is_empty() { "No active Ethernet adapter properties".into() } else { p.join(" · ") }
                    }
                    _ => model::net_info::proxy_summary(&s),
                }
            }
            Kind::Action(model::Act::EthToggleProfile) => {
                if model::net_info::snapshot().ethernet_private_profile {
                    "Private network (discoverable on trusted LAN) · Click to switch to Public".into()
                } else {
                    "Public network (recommended, hidden from other devices) · Click to switch to Private".into()
                }
            }
            Kind::Action(model::Act::EthEditIp) => {
                let s = model::net_info::snapshot();
                if s.ethernet_dhcp {
                    format!("Automatic (DHCP){}", if s.ethernet_ipv4.is_empty() { String::new() } else { format!(" · {}", s.ethernet_ipv4) })
                } else {
                    format!("Manual · {}", s.ethernet_ipv4)
                }
            }
            Kind::Action(model::Act::EthEditDns) => {
                let s = model::net_info::snapshot();
                if s.ethernet_dns.is_empty() {
                    "Automatic (DHCP) · Click to configure custom DNS".into()
                } else {
                    format!("Current DNS: {} · Click to edit", s.ethernet_dns)
                }
            }
            Kind::Action(model::Act::Parity(key)) => {
                use model::win_parity as wp;
                if let Some(cap) = key.strip_prefix("cap:") {
                    if wp::consent_allowed(cap) { "Allowed · Click to deny".into() } else { "Denied · Click to allow".into() }
                } else {
                    match key {
                        "defender" => wp::defender_summary(),
                        "account_info" => {
                            let a = wp::query_account();
                            format!("{} · {} · {}", a.username, a.computer, if a.is_admin { "Administrator" } else { "Standard user" })
                        }
                        "dynamic_lock" => if wp::query_account().dynamic_lock { "On".into() } else { "Off".into() },
                        "game_mode" => if wp::game_mode_on() { "On — PC optimised for play".into() } else { "Off".into() },
                        "game_bar" => if wp::game_bar_on() { "On".into() } else { "Off".into() },
                        "captures" => wp::captures_folder_summary(),
                        "hags" => wp::hags_status().into(),
                        "autoplay" => if wp::autoplay_on() { "On".into() } else { "Off".into() },
                        "usb_notify" => if wp::usb_notify_on() { "On".into() } else { "Off".into() },
                        "ad_id" => if wp::advertising_id_on() { "On".into() } else { "Off".into() },
                        "track_apps" => if wp::track_app_launches_on() { "On".into() } else { "Off".into() },
                        "text_scale" => format!("{}% · Click to cycle", wp::text_scale_pct()),
                        "scrollbars" => if wp::always_show_scrollbars_on() { "On".into() } else { "Off".into() },
                        "mono_audio" => if wp::mono_audio_on() { "On".into() } else { "Off".into() },
                        "cursor_size" => format!("{} px · Click to cycle", wp::cursor_size_px()),
                        "wu_active_hours" => wp::wu_active_hours_summary(),
                        "wu_pause" => wp::wu_pause_summary(),
                        "wu_delivery" => wp::wu_delivery_opt_summary(),
                        _ => it.desc.to_string(),
                    }
                }
            }
            Kind::Action(model::Act::HotspotConfig) => model::net_info::hotspot_summary(),
            Kind::Action(model::Act::ProxyToggleAuto) => {
                if model::net_info::snapshot().proxy_auto_detect { "On — WPAD automatic detection enabled".into() } else { "Off".into() }
            }
            Kind::Action(model::Act::ProxySetScript) => {
                let u = model::net_info::snapshot().proxy_script;
                if u.is_empty() { "Not configured (click to set a PAC script URL)".into() } else { u }
            }
            Kind::Action(model::Act::ProxyToggleManual) => {
                let s = model::net_info::snapshot();
                if s.proxy_manual_on {
                    if s.proxy_server.is_empty() { "On (no server address set)".into() } else { format!("On — {}", s.proxy_server) }
                } else {
                    "Off".into()
                }
            }
            Kind::Action(model::Act::ProxySetBypass) => {
                let b = model::net_info::snapshot().proxy_bypass;
                if b.is_empty() { "None (click to add exceptions)".into() } else { b }
            }
            Kind::Action(model::Act::AboutField(k)) => {
                if let Some(s) = model::about_info::snapshot() {
                    match k {
                        0 => s.card_cpu,
                        1 => s.card_ram,
                        2 => s.card_gpu,
                        3 => s.card_storage,
                        4 => s.device_name,
                        5 => s.device_id_masked,
                        6 => s.product_id_masked,
                        7 => s.system_type,
                        8 => s.pen_and_touch,
                        9 => s.win_edition,
                        10 => s.win_version,
                        11 => s.win_installed_on,
                        12 => s.win_os_build,
                        13 => s.win_experience_pack,
                        14 => s.bios_uefi,
                        15 => s.motherboard,
                        16 => s.manufacturer,
                        17 => s.system_model,
                        18 => s.disks,
                        19 => model::net_info::snapshot().adapters_short,
                        20 => s.display_adapters,
                        21 => s.display_info,
                        22 => s.directx_version,
                        23 => s.tpm_status,
                        24 => s.secure_boot,
                        _ => s.activation_status,
                    }
                } else {
                    it.desc.to_string()
                }
            }
            Kind::Action(model::Act::NotchPageReorder) => model::notch_editor::pages_summary(&self.store),
            Kind::Action(model::Act::NotchEditCancel) if model::notch_editor::is_editing() => {
                "Preview snapshot active — restores your previous Notch configuration safely".into()
            }
            Kind::Action(model::Act::NotifSoundPick) => {
                let p = self.store.get("shell", "notifsound_custom").unwrap_or_default();
                let trimmed = p.trim();
                if trimmed.is_empty() {
                    it.desc.to_string()
                } else {
                    let name = trimmed.rsplit('\\').next().unwrap_or(trimmed);
                    format!("Active custom file: {name}")
                }
            }
            Kind::Action(model::Act::StorageNextDrive) => model::storage::overview_drive_text(),
            Kind::Action(model::Act::StorageOverview(0)) => model::storage::buckets_summary_text(),
            Kind::Action(model::Act::StorageOverview(1)) => model::storage::apps_summary_text(),
            Kind::Action(model::Act::StorageClean) => model::storage::clean_button_text(),
            Kind::Action(model::Act::StorageToggle(id)) => model::storage::category_row_text(id),
            Kind::Action(model::Act::TaskMgrIfeo) => {
                if crate::apps_triggers::taskmgr_ifeo_enabled() {
                    "Active — Ctrl+Shift+Esc opens AetherRS Task Manager (click to restore Windows)".into()
                } else {
                    it.desc.to_string()
                }
            }
            Kind::LiveToggle(sw) if model::quick_state(sw) == Some(model::Quick::Missing) => "Not found on this PC".to_string(),
            _ => it.desc.to_string(),
        }
    }

    /// Draw the control at the right edge. Returns its left edge.
    fn draw_control(&self, e: usize, it: &Item, right: f32, cy: f32, enabled: bool, hot: bool) -> f32 {
        let p = self.pal;
        match &it.kind {
            Kind::Toggle { .. } | Kind::ListMember { .. } => self.draw_switch(e, self.store.toggle(it), enabled, right, cy),
            Kind::LiveToggle(sw) => self.draw_switch(e, model::live_switch_state(*sw), enabled, right, cy),
            Kind::SmartModule(m) => {
                let (on, mode) = model::module_state(&self.store, *m);
                let l = self.draw_switch(e, on, enabled, right, cy);
                if on {
                    self.draw_combo(e, MODE_LABELS[mode.as_index()], &MODE_LABELS, l - 14.0, cy, enabled)
                } else {
                    l
                }
            }
            Kind::Choice { opts, .. } | Kind::LiveChoice { opts, .. } => {
                let cur = self.cur_choice(it);
                if it.look == Look::Swatches {
                    return self.draw_swatches(e, opts, cur, right, cy, enabled);
                }
                let labels: Vec<&'static str> = opts.iter().map(|(_, l)| *l).collect();
                if uses_dropdown(it) {
                    let own = match (&it.kind, labels.get(cur)) {
                        (_, Some(l)) => l.to_string(),
                        (Kind::LiveChoice { id: model::LiveChoiceId::PowerPlan, .. }, None) => model::active_power_plan_name(),
                        (Kind::LiveChoice { id: model::LiveChoiceId::Power(v), .. }, None) => model::power_label(*v),
                        _ => "Choose".into(),
                    };
                    self.draw_combo(e, &own, &labels, right, cy, enabled)
                } else {
                    self.draw_segments(e, &labels, cur, right, cy, enabled)
                }
            }
            Kind::Zone => {
                let name = model::clock::zone_name();
                let _own = crate::lang::raw(); // Windows has it in its own language
                self.draw_combo(e, &name, &[], right, cy, enabled)
            }
            Kind::Place { def, .. } => {
                let v = self.store.get(it.sec, it.key).unwrap_or_else(|| def.to_string());
                self.draw_combo(e, &place_label(&v), &[], right, cy, enabled)
            }
            Kind::Gallery | Kind::Videos => right,
            Kind::Keys => {
                let v = self.store.get(it.sec, it.key).filter(|v| !v.trim().is_empty());
                let live = self.recording == Some(e);
                let _own = v.as_ref().filter(|_| !live).map(|_| crate::lang::raw());
                let label = if live { "Press the keys\u{2026}" } else { v.as_deref().unwrap_or("None") };
                let w = (self.text_w(label, &self.fonts.center) + 32.0).max(96.0);
                let r = rf(right - w, cy - 16.0, right, cy + 16.0);
                self.fill(r, 8.0, mix(p.btn, p.btn_hot, self.ease((ROW, e, 1), f32::from(hot || live), 18.0)));
                if live {
                    self.stroke(r, 8.0, p.accent, 1.5);
                }
                self.text(label, &self.fonts.center, r, if v.is_some() || live { p.text } else { p.sub });
                r.left
            }
            Kind::WifiList | Kind::BtList | Kind::VpnList | Kind::OutList | Kind::PrinterList | Kind::PrinterFoundList => right,
            Kind::Slider { def, min, max, unit } => {
                let val = match self.drag_val {
                    Some((j, v)) if j == e => v,
                    _ => self.store.slider(it),
                };
                let frac = ((val - *min) as f32 / (*max - *min).max(1) as f32).clamp(0.0, 1.0);

                // Precision Numeric Stepper stays right-anchored so dragging NEVER shifts the track!
                let btn_w = 26.0;
                let val_w = 64.0;
                let plus_r = rf(right - btn_w, cy - 14.0, right, cy + 14.0);
                let box_r = rf(plus_r.left - val_w, cy - 14.0, plus_r.left, cy + 14.0);
                let minus_r = rf(box_r.left - btn_w, cy - 14.0, box_r.left, cy + 14.0);
                let pill_r = rf(minus_r.left, cy - 14.0, plus_r.right, cy + 14.0);
                let editing = matches!(self.num_edit, Some((j, _)) if j == e);
                self.fill(pill_r, 7.0, p.btn);
                self.stroke(pill_r, 7.0, if editing { p.accent } else { p.line }, if editing { 1.5 } else { 1.0 });

                let mk = if enabled && val > *min { self.heat(Hit::NumStep(e, -1)) } else { 0.0 };
                if mk > 0.01 { self.fill(minus_r, 6.0, alpha(p.btn_hot, mk)); }
                self.text("\u{2212}", &self.fonts.center, minus_r, if enabled && val > *min { p.text } else { p.faint });
                if enabled && val > *min { self.push_hit(Hit::NumStep(e, -1), minus_r); }

                let pk = if enabled && val < *max { self.heat(Hit::NumStep(e, 1)) } else { 0.0 };
                if pk > 0.01 { self.fill(plus_r, 6.0, alpha(p.btn_hot, pk)); }
                self.text("+", &self.fonts.center, plus_r, if enabled && val < *max { p.text } else { p.faint });
                if enabled && val < *max { self.push_hit(Hit::NumStep(e, 1), plus_r); }

                let disp = if let Some((j, ref buf)) = self.num_edit {
                    if j == e { format!("{buf}|") } else { format!("{val}{unit}") }
                } else {
                    format!("{val}{unit}")
                };
                self.text(&disp, &self.fonts.center, box_r, if enabled { p.text } else { p.faint });
                if enabled { self.push_hit(Hit::NumEdit(e), box_r); }

                // Companion visual slider to the left of the stepper (fixed coordinates during drag!)
                let track_r = minus_r.left - 12.0;
                let track_l = track_r - 128.0;
                let kx = track_l + (track_r - track_l) * frac;
                self.fill(rf(track_l, cy - 2.0, track_r, cy + 2.0), 2.0, p.track);
                let done = rf(track_l, cy - 2.0, kx.max(track_l + 4.0), cy + 2.0);
                if enabled {
                    self.glow(done, 2.0, 1.0);
                } else {
                    self.fill(done, 2.0, p.faint);
                }
                let live = enabled
                    && (matches!(self.hot, Some(Hit::Slider(j, _, _)) if j == e)
                        || matches!(self.drag_slider, Some((j, _, _)) if j == e));
                self.circle(kx, cy, 9.0, p.knob);
                let big = 5.0 + 1.8 * self.ease((KNOB, e, 0), f32::from(live), 20.0);
                self.circle(kx, cy, big, if enabled { p.accent } else { p.faint });
                if enabled {
                    self.push_hit(Hit::Slider(e, track_l, track_r), rf(track_l - 8.0, cy - 16.0, track_r + 8.0, cy + 16.0));
                }

                // Reset-to-default micro button sits to the LEFT of the slider track so it never shifts the track!
                let mut left_edge = track_l - 8.0;
                if enabled && val != *def {
                    let rst_r = rf(left_edge - 26.0, cy - 13.0, left_edge, cy + 13.0);
                    let hk = self.heat(Hit::NumReset(e));
                    self.fill(rst_r, 6.0, mix(p.btn, p.btn_hot, hk));
                    self.text("\u{E72C}", &self.fonts.icon_s, rst_r, mix(p.sub, p.text, hk));
                    self.push_hit(Hit::NumReset(e), rst_r);
                    left_edge = rst_r.left - 6.0;
                }
                left_edge
            }
            Kind::HotspotCard | Kind::AccountHero => right,
            Kind::Action(a) => {
                let label = if self.arm == Some((e, 0)) { Some("Click again") } else { action_label(*a) };
                let Some(label) = label else {
                    if matches!(a, model::Act::Tell | model::Act::SpaceGo(_) | model::Act::UpdInfo | model::Act::UpdApp(_) | model::Act::GetApp(_) | model::Act::UpdWindowsCheck | model::Act::UpdAppsCheck) {
                        return right; // only information, or already at work
                    }
                    // Rows that only open something get a quiet arrow instead of a button.
                    let r = rf(right - 24.0, cy - 12.0, right, cy + 12.0);
                    let sign = if matches!(a, model::Act::OpenPage(_)) { "\u{E76C}" } else { "\u{E8A7}" };
                    self.text(sign, &self.fonts.icon_s, r, mix(p.sub, p.text, self.ease((ROW, e, 1), f32::from(hot), 18.0)));
                    return r.left;
                };
                let (mut right, mut hot) = (right, hot);
                if cancel_of(*a).is_some() {
                    let r = rf(right - 32.0, cy - 16.0, right, cy + 16.0);
                    self.fill(r, 8.0, mix(p.btn, p.btn_hot, self.heat(Hit::Opt(e, CANCEL))));
                    self.text("\u{E711}", &self.fonts.icon_s, r, if enabled { p.text } else { p.faint });
                    self.push_hit(Hit::Opt(e, CANCEL), r);
                    right = r.left - 8.0;
                    hot &= self.hot != Some(Hit::Opt(e, CANCEL));
                }
                // As on every player: two bars and a triangle say it in any language.
                let sign = match label {
                    "Pause" => Some("\u{E769}"),
                    "Resume" => Some("\u{E768}"),
                    _ => None,
                };
                let w = if sign.is_some() { 32.0 } else { (self.text_w(label, &self.fonts.center) + 32.0).max(84.0) };
                let br = rf(right - w, cy - 16.0, right, cy + 16.0);
                self.fill(br, 8.0, mix(p.btn, p.btn_hot, self.ease((ROW, e, 1), f32::from(hot), 18.0)));
                let font = if sign.is_some() { &self.fonts.icon_s } else { &self.fonts.center };
                self.text(sign.unwrap_or(label), font, br, if enabled { p.text } else { p.faint });
                br.left
            }
            Kind::SmartPreset => right,
        }
    }

    fn cur_choice(&self, it: &Item) -> usize {
        match &it.kind {
            Kind::LiveChoice { id, .. } => model::live_choice_state(*id),
            _ => self.store.choice(it),
        }
    }

    fn draw_switch(&self, e: usize, on: bool, enabled: bool, right: f32, cy: f32) -> f32 {
        let p = self.pal;
        let r = rf(right - 42.0, cy - 11.0, right, cy + 11.0);
        let hot = enabled && matches!(self.hot, Some(Hit::Row(j)) | Some(Hit::Opt(j, 100 | 101)) if j == e);
        // 0 = off, 1 = on, and between them on the way.
        let k = self.ease((SWITCH, e, 0), f32::from(on), 17.0);
        if k < 1.0 {
            self.fill(r, 11.0, p.field);
            self.stroke(rf(r.left + 0.5, r.top + 0.5, r.right - 0.5, r.bottom - 0.5), 10.5, alpha(p.faint, 1.0 - k), 1.2);
        }
        if k > 0.0 {
            if enabled {
                self.glow(r, 11.0, k);
            } else {
                self.fill(r, 11.0, alpha(p.faint, 0.45));
            }
        }
        let kx = r.left + 11.0 + (r.right - r.left - 22.0) * k;
        let kc = if !enabled { p.faint } else { mix(p.sub, p.on_accent, k) };
        // It stretches a little while it moves, and grows under the pointer.
        let (big, long) = (6.3 + 0.7 * k + 0.9 * self.ease((KNOB, e, 0), f32::from(hot), 20.0), 2.6 * (1.0 - (2.0 * k - 1.0).abs()));
        self.fill(rf(kx - big - long, cy - big, kx + big + long, cy + big), big, kc);
        // As wide as the longer of the two words, whatever the language.
        let word = self.text_w("On", &self.fonts.center).max(self.text_w("Off", &self.fonts.center));
        let l = r.left - 10.0 - (word + 2.0).max(24.0);
        self.text(if on { "On" } else { "Off" }, &self.fonts.center, rf(l, cy - 12.0, r.left - 6.0, cy + 12.0), if enabled { p.sub } else { p.faint });
        if enabled {
            self.push_hit(Hit::Opt(e, if on { 101 } else { 100 }), rf(l, cy - 16.0, r.right, cy + 16.0));
        }
        l
    }

    fn draw_segments(&self, e: usize, labels: &[&'static str], cur: usize, right: f32, cy: f32, enabled: bool) -> f32 {
        let p = self.pal;
        let widths: Vec<f32> = labels.iter().map(|l| (self.text_w(l, &self.fonts.center) + 26.0).max(56.0)).collect();
        let mut x = right - widths.iter().sum::<f32>() - 6.0;
        let left = x;
        self.fill(rf(left, cy - 17.0, right, cy + 17.0), 10.0, p.field);
        x += 3.0;
        if cur < labels.len() {
            // The light glides from one choice to the next.
            let to = widths[..cur].iter().sum::<f32>();
            let l = x + self.ease((CHOICE, e, 0), to, 19.0);
            let lamp = rf(l, cy - 14.0, l + self.ease((CHOICE, e, 1), widths[cur], 19.0), cy + 14.0);
            if enabled {
                self.glow(rf(lamp.left - 0.5, lamp.top + 1.5, lamp.right + 0.5, lamp.bottom + 2.5), 8.0, 0.16);
                self.glow(lamp, 7.0, 1.0);
            } else {
                self.fill(lamp, 7.0, alpha(p.faint, 0.35));
            }
        }
        for (o, label) in labels.iter().enumerate() {
            let r = rf(x, cy - 14.0, x + widths[o], cy + 14.0);
            let sel = self.ease((CHOICE, e, 10 + o), f32::from(o == cur), 19.0);
            if enabled {
                self.fill(r, 7.0, alpha(p.hover, self.heat(Hit::Opt(e, o)) * (1.0 - sel)));
            }
            self.text(label, &self.fonts.center, r, if enabled { mix(p.text, p.on_accent, sel) } else { p.faint });
            if enabled {
                self.push_hit(Hit::Opt(e, o), r);
            }
            x += widths[o];
        }
        left
    }

    /// Dropdown button. Its rectangle anchors the open list.
    fn draw_combo(&self, e: usize, label: &str, labels: &[&'static str], right: f32, cy: f32, enabled: bool) -> f32 {
        let p = self.pal;
        let widest = labels.iter().map(|l| self.text_w(l, &self.fonts.body)).fold(self.text_w(label, &self.fonts.body), f32::max).min(240.0);
        let r = rf(right - (widest + 52.0).max(120.0), cy - 16.0, right, cy + 16.0);
        let open = self.drop.is_some_and(|d| d.0 == e);
        let hot = if open { 1.0 } else if enabled { self.heat(Hit::Drop(e)) } else { 0.0 };
        self.fill(r, 8.0, mix(p.btn, p.btn_hot, hot));
        if open {
            self.stroke(r, 8.0, p.accent, 1.0);
        }
        self.text(label, &self.fonts.body, rf(r.left + 12.0, r.top, r.right - 30.0, r.bottom), if enabled { p.text } else { p.faint });
        self.text("\u{E70D}", &self.fonts.icon_s, rf(r.right - 30.0, r.top, r.right - 6.0, r.bottom), p.sub);
        if open {
            self.drop_at.set(r);
        }
        if enabled {
            self.push_hit(Hit::Drop(e), r);
        }
        r.left
    }

    fn draw_swatches(&self, e: usize, opts: &'static [(&'static str, &'static str)], cur: usize, right: f32, cy: f32, enabled: bool) -> f32 {
        let p = self.pal;
        let step = 36.0;
        let left = right - step * opts.len() as f32;
        // The hovered (or selected) color is named left of the dots.
        let named = match self.hot {
            Some(Hit::Opt(j, o)) if j == e => o,
            _ => cur,
        };
        for (o, (v, _)) in opts.iter().enumerate() {
            let cx = left + step * (o as f32 + 0.5);
            let c = parse_color(v);
            self.circle(cx, cy, 13.0, p.line);
            self.circle(cx, cy, 12.0, if enabled { c } else { alpha(c, 0.35) });
            if o == cur && enabled {
                self.stroke(rf(cx - 15.5, cy - 15.5, cx + 15.5, cy + 15.5), 15.5, p.accent, 2.0);
            }
            if enabled {
                self.push_hit(Hit::Opt(e, o), rf(cx - step * 0.5, cy - 18.0, cx + step * 0.5, cy + 18.0));
            }
        }
        let name = opts.get(named).map_or("", |(_, l)| *l);
        let nw = opts.iter().map(|(_, l)| self.text_w(l, &self.fonts.small)).fold(0.0, f32::max);
        let w = self.text_w(name, &self.fonts.small);
        self.text(name, &self.fonts.small, rf(left - 10.0 - w, cy - 10.0, left - 6.0, cy + 10.0), if enabled { p.sub } else { p.faint });
        left - nw - 12.0
    }

    /// The backgrounds to choose from; the one in use has a frame.
    fn draw_gallery(&self, e: usize, kind: &Kind, x0: f32, x1: f32, y: f32) {
        let (Some(cv), p) = (&self.cv, self.pal) else { return };
        let n = model::gallery::ACROSS;
        let w = (x1 - x0 - PIC_GAP * (n - 1) as f32) / n as f32;
        let films = matches!(kind, Kind::Videos);
        for (o, file) in self.shelf(kind).iter().enumerate() {
            let (l, t) = (x0 + (o % n) as f32 * (w + PIC_GAP), y + (o / n) as f32 * (PIC_H + PIC_GAP));
            let r = rf(l, t, l + w, t + PIC_H);
            // What is not to be seen is not read: a collection can be long.
            if r.top > self.size().1 || r.bottom < 0.0 {
                continue;
            }
            let small = self.thumbs.get(file, self.h);
            match &small {
                Some(s) => cv.cover(s.id, &s.px, s.w, s.h, r, 9.0),
                None => self.fill(r, 9.0, p.field),
            }
            if films {
                // Which video this is: its name, and how long and large it is.
                let c = rgb(243, 244, 250);
                self.fill(rf(r.left, r.bottom - 36.0, r.right, r.bottom), 9.0, D2D1_COLOR_F { r: 0.05, g: 0.05, b: 0.09, a: 0.72 });
                let _own = crate::lang::raw();
                let name = file.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                self.text(&name, &self.fonts.small, rf(r.left + 8.0, r.bottom - 35.0, r.right - 6.0, r.bottom - 19.0), c);
                self.text(small.as_ref().map_or("", |s| &s.note), &self.fonts.small, rf(r.left + 8.0, r.bottom - 19.0, r.right - 6.0, r.bottom - 2.0), alpha(c, 0.75));
            }
            let warm = self.heat(Hit::Opt(e, o));
            if if films { model::video_in_use(file) } else { self.in_use == Some(o) } {
                self.stroke(rf(r.left - 2.0, r.top - 2.0, r.right + 2.0, r.bottom + 2.0), 11.0, p.accent, 2.5);
            } else {
                self.stroke(r, 9.0, mix(p.line, p.text, warm), 1.0 + warm);
            }
            self.push_hit(Hit::Opt(e, o), r);
        }
    }

    /// The files a gallery shows.
    fn shelf(&self, kind: &Kind) -> &[std::path::PathBuf] {
        if matches!(kind, Kind::Videos) { &self.videos } else { &self.gallery }
    }

    /// The picture or video at this place, for the right mouse button.
    fn shelf_at(&self, x: f32, y: f32) -> Option<(crate::wall_library::Of, std::path::PathBuf)> {
        let Some(Hit::Opt(e, o)) = self.hit(x, y) else { return None };
        let Some(Entry::Row(p, i)) = self.entries.get(e) else { return None };
        let kind = &self.item(*p, *i).kind;
        let of = match kind {
            Kind::Gallery => crate::wall_library::Of::Pictures,
            Kind::Videos => crate::wall_library::Of::Videos,
            _ => return None,
        };
        Some((of, self.shelf(kind).get(o)?.clone()))
    }

    /// The Background page was opened, or another picture is on the desktop.
    fn background_opened(&mut self) {
        self.videos = model::videos();
        self.gallery = model::gallery();
        self.in_use = self.gallery.iter().position(|p| model::in_use(p));
    }

    /// Previews under the row text.
    fn draw_tiles(&self, e: usize, it: &Item, x0: f32, x1: f32, y: f32, enabled: bool) {
        let p = self.pal;
        let Kind::Choice { opts, .. } = &it.kind else { return };
        let cur = self.store.choice(it);
        let gap = 14.0;
        let n = opts.len() as f32;
        let w = ((x1 - x0 - gap * (n - 1.0)) / n).min(212.0);
        for (o, (v, label)) in opts.iter().enumerate() {
            let l = x0 + o as f32 * (w + gap);
            let r = rf(l, y, l + w, y + TILE_H);
            let sel = o == cur;
            self.switch_preview(v, r);
            let hot = enabled && self.hot == Some(Hit::Opt(e, o));
            if sel {
                self.stroke(rf(r.left - 2.0, r.top - 2.0, r.right + 2.0, r.bottom + 2.0), 11.0, p.accent, 2.5);
            } else {
                self.stroke(r, 9.0, if hot { p.sub } else { p.line }, 1.0);
            }
            let f = if sel { &self.fonts.pill } else { &self.fonts.center };
            self.text(label, f, rf(r.left, r.bottom + 6.0, r.right, r.bottom + 28.0), if sel || hot { p.text } else { p.sub });
            if enabled {
                self.push_hit(Hit::Opt(e, o), rf(r.left, r.top, r.right, r.bottom + 28.0));
            }
        }
    }

    /// A tiny Alt+Tab panel: the selected card in the accent color.
    fn switch_preview(&self, v: &str, r: D2D_RECT_F) {
        let (desk, panel, card) = if self.dark {
            (rgb(44, 52, 80), rgb(24, 27, 38), rgb(92, 102, 128))
        } else {
            (rgb(196, 210, 236), rgb(250, 251, 253), rgb(172, 182, 204))
        };
        let on = self.pal.accent;
        self.fill(r, 9.0, desk);
        let (w, cx, cy) = (r.right - r.left, (r.left + r.right) * 0.5, (r.top + r.bottom) * 0.5);
        let boxed = |x: f32, y: f32, hw: f32, hh: f32, rad: f32, c: D2D1_COLOR_F| self.fill(rf(x - hw, y - hh, x + hw, y + hh), rad, c);
        match v {
            "0" => {
                boxed(cx, cy, w * 0.40, 28.0, 5.0, panel);
                for (i, dy) in [(0, -12.5f32), (1, -12.5), (2, -12.5), (3, 12.5), (4, 12.5)] {
                    let x = cx + if i < 3 { (i as f32 - 1.0) * w * 0.25 } else { (i as f32 - 3.5) * w * 0.25 };
                    boxed(x, cy + dy, w * 0.105, 9.5, 2.5, if i == 1 { on } else { card });
                }
            }
            "1" => {
                boxed(cx, cy, w * 0.40, 15.0, 8.0, panel);
                for i in 0..5 {
                    boxed(cx + (i as f32 - 2.0) * w * 0.155, cy, 5.5, 5.5, 3.0, if i == 1 { on } else { card });
                }
            }
            "2" | "5" => {
                // The reel, at the left or the right edge.
                let (x, l) = if v == "2" { (r.left + 8.0 + w * 0.15, r.left + 6.0) } else { (r.right - 8.0 - w * 0.15, r.right - 10.0 - w * 0.30) };
                self.fill(rf(l, r.top + 5.0, l + 4.0 + w * 0.30, r.bottom - 5.0), 5.0, panel);
                for (dy, k) in [(-25.0f32, 0.78f32), (0.0, 1.0), (25.0, 0.78)] {
                    boxed(x, cy + dy, w * 0.125 * k, 11.0 * k, 2.5, if dy == 0.0 { on } else { card });
                }
            }
            "3" => {
                boxed(cx, cy, w * 0.44, 24.0, 7.0, panel);
                boxed(cx, cy, w * 0.17, 18.0, 3.0, on);
                for d in [-1.0f32, 1.0] {
                    boxed(cx + d * w * 0.31, cy, w * 0.10, 11.0, 2.5, card);
                }
            }
            _ => {
                boxed(cx, cy, w * 0.33, 29.0, 5.0, panel);
                for i in 0..4 {
                    let y = cy + (i as f32 - 1.5) * 13.0;
                    boxed(cx, y, w * 0.29, 4.5, 2.5, if i == 1 { on } else { card });
                }
            }
        }
    }

    /// A desktop with the bar of AetherRS, both bars, apps-only on Windows, or Windows only.
    fn mode_picture(&self, o: usize, r: D2D_RECT_F) {
        let Some(cv) = &self.cv else { return };
        let (a, b) = match (o, self.dark) {
            (3, _) => (rgb(14, 82, 156), rgb(110, 184, 250)),
            (2, _) => (rgb(22, 92, 148), rgb(114, 102, 224)),
            (_, true) => (rgb(44, 34, 106), rgb(146, 92, 184)),
            _ => (rgb(150, 134, 240), rgb(246, 176, 176)),
        };
        cv.fill_across(r, 9.0, a, b);
        let cx = (r.left + r.right) * 0.5;
        let dots = |x: f32, y: f32, c: D2D1_COLOR_F| (0..5).for_each(|i| self.circle(x + i as f32 * 9.0, y, 1.9, if i == 0 { rgb(255, 154, 124) } else { c }));
        if o == 2 {
            // Two floating AetherRS app windows over the normal Windows taskbar.
            let win_bg = if self.dark { rgb(24, 22, 42) } else { rgb(248, 249, 255) };
            self.fill(rf(cx - 38.0, r.top + 10.0, cx + 6.0, r.bottom - 18.0), 5.0, alpha(win_bg, 0.92));
            self.fill(rf(cx - 8.0, r.top + 18.0, cx + 38.0, r.bottom - 14.0), 5.0, win_bg);
        } else if o < 2 {
            let y = r.bottom - if o == 0 { 14.0 } else { 26.0 };
            self.fill(rf(cx - 38.0, y - 6.0, cx + 38.0, y + 6.0), 6.0, rgb(16, 13, 34));
            dots(cx - 18.0, y, rgb(236, 234, 250));
        }
        if o > 0 {
            let (bar, dot) = if o >= 2 { (rgb(232, 242, 255), rgb(60, 110, 170)) } else { (rgb(30, 25, 62), rgb(170, 164, 206)) };
            cv.clipped(rf(r.left, r.bottom - 11.0, r.right, r.bottom), || self.fill(rf(r.left, r.bottom - 28.0, r.right, r.bottom), 9.0, bar));
            dots(r.left + 10.0, r.bottom - 5.5, dot);
        }
    }

    /// Home: the ways AetherRS can run, as cards.
    fn draw_mode_cards(&self, e: usize, x0: f32, x1: f32, y: f32) {
        let p = self.pal;
        let cur = model::smart_preset_state(&self.store);
        let gap = 10.0;
        let n = MODE_CARDS.len() as f32;
        let w = (x1 - x0 - gap * (n - 1.0)) / n;
        for (o, (title, desc)) in MODE_CARDS.iter().enumerate() {
            let l = x0 + o as f32 * (w + gap);
            let r = rf(l, y, l + w, y + MODES_H);
            let sel = o == cur;
            self.fill(r, 14.0, mix(p.card, p.card_hot, self.heat(Hit::Opt(e, o))));
            let k = self.ease((CHOICE, e, o), f32::from(sel), 12.0);
            self.glow(r, 14.0, k * if self.dark { 0.22 } else { 0.10 });
            self.stroke(rf(r.left + 0.5, r.top + 0.5, r.right - 0.5, r.bottom - 0.5), 13.5, alpha(p.line, 1.0 - k), 1.0);
            self.stroke(rf(r.left + 1.0, r.top + 1.0, r.right - 1.0, r.bottom - 1.0), 13.0, alpha(p.accent, k), 2.0);
            self.mode_picture(o, rf(l + 11.0, y + 11.0, r.right - 11.0, y + 79.0));
            let armed = self.arm == Some((e, o));
            self.text(title, &self.fonts.group, rf(l + 14.0, y + 87.0, r.right - 10.0, y + 108.0), p.text);
            let (d, c) = if armed { ("Click again to turn AetherRS off", p.bad) } else { (*desc, p.sub) };
            let (d1, d2) = self.wrap2(d, &self.fonts.small, w - 26.0);
            self.text(&d1, &self.fonts.small, rf(l + 14.0, y + 107.0, r.right - 10.0, y + 124.0), c);
            if let Some(d2) = d2 {
                self.text(&d2, &self.fonts.small, rf(l + 14.0, y + 123.0, r.right - 10.0, y + 140.0), c);
            }
            self.push_hit(Hit::Opt(e, o), r);
        }
        if self.kb_focus && self.focus == Some(e) {
            self.stroke(rf(x0 - 3.0, y - 3.0, x1 + 3.0, y + MODES_H + 3.0), 16.0, p.accent, 2.0);
        }
    }

    /// Labels and selected index of the row whose dropdown is `e`.
    fn drop_items(&self, e: usize) -> Option<(Vec<&'static str>, usize)> {
        let Some(Entry::Row(p, i)) = self.entries.get(e) else { return None };
        let it = self.item(*p, *i);
        match &it.kind {
            Kind::SmartModule(m) => Some((MODE_LABELS.to_vec(), model::module_state(&self.store, *m).1.as_index())),
            Kind::Choice { opts, .. } | Kind::LiveChoice { opts, .. } if uses_dropdown(it) => {
                Some((opts.iter().map(|(_, l)| *l).collect(), self.cur_choice(it)))
            }
            _ => None,
        }
    }

    /// The list for choosing a place: a search box, then what was found.
    fn draw_picker(&self, h: f32) {
        let (Some((_, focus)), Some(pk)) = (self.drop, &self.picker) else { return };
        let p = self.pal;
        let a = self.drop_at.get();
        const BOX: f32 = 44.0;
        const ROW: f32 = 40.0;
        let mh = BOX + pk.rows.len().max(1) as f32 * ROW + 8.0;
        let top = if a.bottom + 4.0 + mh <= h - 8.0 { a.bottom + 4.0 } else { (a.top - 4.0 - mh).max(8.0) };
        let r = rf((a.right - 420.0).max(self.rail_w() + 8.0), top, a.right, top + mh);
        self.push_hit(Hit::DropClose, rf(0.0, 0.0, 1.0e5, 1.0e5));
        self.push_hit(Hit::Search, r); // clicks between the rows keep it open
        self.shade(r, 12.0);
        self.fill(r, 12.0, p.menu);
        self.stroke(rf(r.left + 0.5, r.top + 0.5, r.right - 0.5, r.bottom - 0.5), 11.5, p.line, 1.0);
        // Search box
        let (glyph, hint, id) = ("\u{E721}", if pk.zones { "Search for a time zone" } else { "Search for a city" }, PLACE_BOX);
        self.text(glyph, &self.fonts.icon_s, rf(r.left + 10.0, r.top, r.left + 36.0, r.top + BOX), p.sub);
        let tx = rf(r.left + 40.0, r.top + 2.0, r.right - 12.0, r.top + BOX);
        let (caret, sel) = crate::text_edit::view(id, &pk.q);
        let x_of = |at: usize| tx.left + if at == 0 { 0.0 } else { self.text_w(crate::lang::keep(&pk.q[..at]), &self.fonts.body) };
        if !sel.is_empty() {
            self.fill(rf(x_of(sel.start), tx.top + 9.0, x_of(sel.end).min(tx.right), tx.bottom - 9.0), 3.0, alpha(p.accent, 0.4));
        }
        if pk.q.is_empty() {
            self.text(hint, &self.fonts.body, tx, p.faint);
        } else {
            self.text(crate::lang::keep(&pk.q), &self.fonts.body, tx, p.text);
        }
        if sel.is_empty() {
            let cx = x_of(caret).min(tx.right) + 1.0;
            self.line(cx, tx.top + 11.0, cx, tx.bottom - 11.0, p.text, 1.0);
        }
        self.line(r.left + 1.0, r.top + BOX, r.right - 1.0, r.top + BOX, p.line, 1.0);
        if pk.rows.is_empty() {
            let t = if pk.zones { "No time zone found" } else if pk.all.is_some() { "No city found" } else { "The list of places is missing. Install AetherRS again" };
            self.text(t, &self.fonts.body, rf(r.left + 14.0, r.top + BOX + 4.0, r.right - 12.0, r.top + BOX + 4.0 + ROW), p.sub);
        }
        for (o, row) in pk.rows.iter().enumerate() {
            let y = r.top + BOX + 4.0 + o as f32 * ROW;
            let ir = rf(r.left + 4.0, y + 1.0, r.right - 4.0, y + ROW - 1.0);
            if self.hot == Some(Hit::DropItem(o)) || o == focus {
                self.fill(ir, 5.0, p.hover);
            }
            if row.value == pk.now {
                self.fill(rf(ir.left, y + 11.0, ir.left + 3.0, y + ROW - 11.0), 1.5, p.accent);
            }
            // Names of places are never translated.
            let place = pk.zones || row.value.starts_with('@');
            let name: &str = if place { crate::lang::keep(&row.name) } else { &row.name };
            let nw = self.text_w(name, &self.fonts.body).min(if pk.zones { 380.0 } else { 240.0 });
            let name: &str = if place { crate::lang::keep(&row.name) } else { &row.name };
            self.text(name, &self.fonts.body, rf(ir.left + 10.0, y, ir.left + 12.0 + nw, y + ROW), p.text);
            let sub: &str = if place { crate::lang::keep(&row.sub) } else { &row.sub };
            self.text(sub, &self.fonts.small, rf(ir.left + 22.0 + nw, y + 1.0, ir.right - 8.0, y + ROW), p.sub);
            self.push_hit(Hit::DropItem(o), ir);
        }
    }

    /// The open dropdown list, above everything else.
    fn draw_drop(&self, h: f32) {
        let Some((e, focus)) = self.drop else { return };
        let Some((labels, cur)) = self.drop_items(e) else { return };
        let p = self.pal;
        let a = self.drop_at.get();
        let mh = labels.len() as f32 * DROP_ROW + 8.0;
        let top = if a.bottom + 4.0 + mh <= h - 8.0 { a.bottom + 4.0 } else { (a.top - 4.0 - mh).max(8.0) };
        let r = rf(a.left, top, a.right, top + mh);
        // Any click outside the list closes it.
        self.push_hit(Hit::DropClose, rf(0.0, 0.0, 1.0e5, 1.0e5));
        // It comes from the button.
        let come = self.drop_t.map_or(1.0, |t0| aether_core::anim::ease_out_cubic((t0.elapsed().as_secs_f32() * 1000.0 / COME_IN_MS).clamp(0.0, 1.0)));
        let off = (1.0 - come) * if top > a.top { -10.0 } else { 10.0 };
        let r = rf(r.left, r.top + off, r.right, r.bottom + off);
        let Some(cv) = &self.cv else { return };
        cv.faded(rf(r.left - 20.0, r.top - 20.0, r.right + 20.0, r.bottom + 24.0), come, || self.draw_list(r, &labels, cur, focus));
    }

    fn draw_list(&self, r: D2D_RECT_F, labels: &[&'static str], cur: usize, focus: usize) {
        let p = self.pal;
        self.shade(r, 12.0);
        self.fill(r, 12.0, p.menu);
        self.stroke(rf(r.left + 0.5, r.top + 0.5, r.right - 0.5, r.bottom - 0.5), 11.5, p.line, 1.0);
        for (o, label) in labels.iter().enumerate() {
            let y = r.top + 4.0 + o as f32 * DROP_ROW;
            let ir = rf(r.left + 4.0, y + 1.0, r.right - 4.0, y + DROP_ROW - 1.0);
            let k = if self.kb_focus && o == focus { 1.0 } else { self.heat(Hit::DropItem(o)) };
            self.fill(ir, 8.0, alpha(p.btn_hot, k));
            self.text(label, if o == cur { &self.fonts.group } else { &self.fonts.body }, rf(ir.left + 10.0, y, ir.right - 26.0, y + DROP_ROW), p.text);
            if o == cur {
                self.tick(ir.right - 16.0, y + DROP_ROW * 0.5, 0.82, 1.0, p.accent);
            }
            self.push_hit(Hit::DropItem(o), ir);
        }
    }

    /// The way to the rest of the page: a card of its own, so that it is not taken for a setting.
    fn draw_more(&self, n: usize, open: bool, x0: f32, x1: f32, y: f32) {
        let p = self.pal;
        let r = rf(x0, y + 16.0, x1, y + MORE_H - 4.0);
        let focused = self.kb_focus && self.focus.and_then(|f| self.entries.get(f)).is_some_and(|e| matches!(e, Entry::More(..)));
        self.fill(r, 14.0, mix(p.card, p.card_hot, self.heat(Hit::More)));
        self.stroke(rf(r.left + 0.5, r.top + 0.5, r.right - 0.5, r.bottom - 0.5), 13.5, if focused { p.accent } else { p.line }, if focused { 2.0 } else { 1.0 });
        self.text("\u{E713}", &self.fonts.icon_s, rf(r.left + 20.0, r.top, r.left + 44.0, r.bottom), p.text);
        let (title, about) = if open {
            ("Fewer settings", "Shows only what is needed most".to_string())
        } else {
            ("More settings", format!("{n} more, to set everything the way you like it"))
        };
        self.text(title, &self.fonts.body, rf(r.left + 56.0, r.top + 9.0, r.right - 50.0, r.top + 30.0), p.text);
        self.text(&about, &self.fonts.small, rf(r.left + 56.0, r.top + 29.0, r.right - 50.0, r.bottom - 7.0), p.sub);
        self.text(if open { "\u{E70E}" } else { "\u{E70D}" }, &self.fonts.icon_s, rf(r.right - 40.0, r.top, r.right - 16.0, r.bottom), p.sub);
        self.push_hit(Hit::More, r);
    }

    fn draw_reset(&self, x0: f32, x1: f32, y: f32) {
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

    /// The soft shadow of what lies above the page.
    fn shade(&self, r: D2D_RECT_F, rad: f32) {
        let c = D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.05, a: if self.dark { 0.055 } else { 0.022 } };
        for i in (1..=8).rev() {
            let g = i as f32 * 2.0;
            self.fill(rf(r.left - g, r.top - g + 5.0, r.right + g, r.bottom + g + 5.0), rad + g, c);
        }
    }

    /// A tick, drawn up to `part` (0..1) of its way.
    fn tick(&self, x: f32, y: f32, size: f32, part: f32, c: D2D1_COLOR_F) {
        let p = [(-5.2f32, 0.3f32), (-1.6, 3.9), (5.4, -3.9)].map(|(a, b)| (x + a * size, y + b * size));
        let first = (part / 0.38).min(1.0);
        let second = ((part - 0.38) / 0.62).clamp(0.0, 1.0);
        let to = |a: (f32, f32), b: (f32, f32), k: f32| (a.0 + (b.0 - a.0) * k, a.1 + (b.1 - a.1) * k);
        let thick = 2.1 * size;
        let (a, b) = (to(p[0], p[1], first), to(p[1], p[2], second));
        if part > 0.0 {
            self.line(p[0].0, p[0].1, a.0, a.1, c, thick);
            self.circle(p[0].0, p[0].1, thick * 0.5, c);
            self.circle(a.0, a.1, thick * 0.5, c);
        }
        if second > 0.0 {
            self.line(p[1].0, p[1].1, b.0, b.1, c, thick);
            self.circle(b.0, b.1, thick * 0.5, c);
        }
    }

    /// What just happened, at the bottom of the page. It rises, its sign is drawn, and it sinks again.
    fn draw_status(&self, w: f32, h: f32) {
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


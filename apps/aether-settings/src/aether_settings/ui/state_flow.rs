// ---------------------------------------------------------------- state and flow

impl App {
    fn item(&self, p: usize, i: usize) -> &Item {
        &self.pages[p].items[i]
    }

    fn searching(&self) -> bool {
        !self.search.trim().is_empty()
    }

    /// True when the active search results include at least one row from page `id`.
    fn search_has_page(&self, id: &str) -> bool {
        self.searching()
            && self
                .entries
                .iter()
                .any(|e| matches!(e, Entry::Row(p, _) if self.pages.get(*p).is_some_and(|pg| pg.id == id)))
    }

    /// Lazily initialize page-backed state (gallery, themes, installed apps) when their rows
    /// become visible through Search, matching normal page navigation.
    fn sync_search_pages(&mut self) {
        if !self.searching() {
            return;
        }
        if self.search_has_page("background") && self.gallery.is_empty() && self.videos.is_empty() {
            self.background_opened();
        }
        if self.search_has_page("themes") {
            if let Some(p) = self.pages.iter().position(|p| p.id == "themes") {
                if self.pages[p].items.is_empty() {
                    self.themes_opened();
                    self.entries = self.arranged();
                }
            }
        }
        if (self.search_has_page("installed") || self.search_has_page("updates"))
            && crate::updates::installed::list().is_none()
        {
            crate::updates::installed::look();
        }
    }

    /// Rebuild the row list for the active page or the search results.
    fn rebuild(&mut self) {
        if self.searching() || self.pages[self.page].id == model::winlist::PAGE {
            model::winlist::start(self.h);
        }
        self.entries = self.arranged();
        self.sync_search_pages();
        self.near_measure();
        self.measure();
        self.drop = None;
        self.recording = None;
        self.arm = None;
        self.eased.borrow_mut().retain(|k, _| matches!(k.0, NAV | TOAST));
        self.focus = None;
        self.reset_armed = false;
        self.scroll = 0.0;
        self.scroll_to = 0.0;
    }

    /// "Set up AetherRS" is open.
    fn setting_up(&self) -> bool {
        self.pages[self.page].id == model::setup::PAGE && !self.searching()
    }

    fn apps_only(&self) -> bool {
        model::smart_preset_state(&self.store) == 2
    }

    /// The page was opened: from its beginning, and it is not opened by itself again.
    fn setup_opened(&mut self) {
        crate::reg::delete_value(crate::reg::OUR_KEY, model::setup::PENDING);
        self.step = Step::How;
        if self.before.is_none() {
            self.before = Some(model::setup::Before::now(&self.store));
        }
        self.themes_opened();
        self.background_opened();
        self.pages[self.page].items = model::setup::setup_items();
        if crate::updates::installed::list().is_none() {
            crate::updates::installed::look();
        }
    }

    /// A button of the bar below.
    fn step_to(&mut self, n: usize) {
        if n == STEP_UNDO {
            if self.arm.take() != Some((usize::MAX, STEP_UNDO)) {
                self.arm = Some((usize::MAX, STEP_UNDO));
                self.set_status("Click again to put everything back as it was before".into(), false);
                // SAFETY: timer owned by this window.
                unsafe {
                    let _ = SetTimer(Some(self.h), T_ARM, 4000, None);
                }
                return;
            }
            let Some(b) = self.before.take() else { return };
            let ok = b.bring_back(&self.store);
            self.before = Some(b);
            self.themes_opened();
            self.background_opened();
            self.changed(if ok { "Everything is as it was" } else { "Not everything could be put back" });
            self.rebuild_keep_scroll();
            return;
        }
        let all = Step::all(self.apps_only());
        let at = all.iter().position(|s| *s == self.step).unwrap_or(0);
        let next = match n {
            STEP_BACK if at > 0 => at - 1,
            STEP_BACK => return,
            STEP_NEXT if at + 1 < all.len() => at + 1,
            _ => {
                // Done or skipped; what was chosen stays.
                self.before = None;
                let home = self.pages.iter().position(|p| p.id == "home").unwrap_or(0);
                return self.set_page(home);
            }
        };
        self.step = all[next];
        self.shown = None;
        self.rebuild();
        if self.kb_focus {
            self.focus = self.entries.len().checked_sub(1); // Enter goes on
        }
        self.hot = None;
        self.page_t0 = Some(std::time::Instant::now());
        self.kick_anim();
    }

    /// Back, how far it is, and the way on: always in sight.
    fn draw_bottom_guide(&self, x0: f32, x1: f32, h: f32) {
        let p = self.pal;
        let gh = 128.0;
        let top = h - gh;
        let bg = if self.dark {
            D2D1_COLOR_F { r: 0.105, g: 0.115, b: 0.142, a: 0.98 }
        } else {
            D2D1_COLOR_F { r: 0.965, g: 0.975, b: 0.992, a: 0.98 }
        };
        self.fill(rf(self.rail_w(), top, x1 + 32.0, h), 0.0, bg);
        self.line(self.rail_w(), top, x1 + 32.0, top, p.line, 1.0);

        let steps = self.guide_steps();
        let total = steps.len().max(1);
        let idx = self.guide_step.min(total - 1);
        let (_, ref st_title, ref st_desc) = steps[idx];

        let card_r = rf(x0, top + 10.0, x1, h - 10.0);
        self.fill(card_r, 12.0, p.card);
        self.stroke(card_r, 12.0, alpha(p.accent, 0.45), 1.2);

        // Header row: Guide badge + step title + step counter + Prev / Next / Close
        let hy0 = card_r.top + 8.0;
        let hy1 = hy0 + 26.0;
        let badge_r = rf(card_r.left + 12.0, hy0 + 2.0, card_r.left + 74.0, hy1 - 2.0);
        self.fill(badge_r, 11.0, alpha(p.accent, if self.dark { 0.24 } else { 0.14 }));
        self.text("GUIDE", &self.fonts.small, rf(badge_r.left + 14.0, badge_r.top + 2.0, badge_r.right, badge_r.bottom), p.accent);

        // Right action buttons: Close | Next | Prev | counter
        let close_r = rf(card_r.right - 74.0, hy0, card_r.right - 10.0, hy1);
        self.fill(close_r, 7.0, mix(p.btn, p.btn_hot, self.heat(Hit::GuideClose)));
        self.stroke(close_r, 7.0, p.line, 1.0);
        self.text("Close", &self.fonts.center, close_r, p.text);
        self.push_hit(Hit::GuideClose, close_r);

        let next_r = rf(close_r.left - 68.0, hy0, close_r.left - 6.0, hy1);
        self.fill(next_r, 7.0, mix(p.btn, p.btn_hot, self.heat(Hit::GuideNext)));
        self.text("Next \u{203A}", &self.fonts.center, next_r, p.text);
        self.push_hit(Hit::GuideNext, next_r);

        let prev_r = rf(next_r.left - 68.0, hy0, next_r.left - 6.0, hy1);
        self.fill(prev_r, 7.0, mix(p.btn, p.btn_hot, self.heat(Hit::GuidePrev)));
        self.text("\u{2039} Prev", &self.fonts.center, prev_r, p.text);
        self.push_hit(Hit::GuidePrev, prev_r);

        let cnt = format!("{} / {}", idx + 1, total);
        let cnt_r = rf(prev_r.left - 54.0, hy0, prev_r.left - 6.0, hy1);
        self.text(&cnt, &self.fonts.center, cnt_r, p.sub);

        let title_r = rf(badge_r.right + 10.0, hy0, cnt_r.left - 8.0, hy1);
        self.text(st_title, &self.fonts.group, title_r, p.text);

        // Body guidance text (2 wrapped lines)
        let bw = (card_r.right - card_r.left - 24.0).max(120.0);
        let (l1, l2) = self.wrap2(st_desc, &self.fonts.body, bw);
        self.text(&l1, &self.fonts.body, rf(card_r.left + 12.0, hy1 + 8.0, card_r.right - 12.0, hy1 + 30.0), p.sub);
        if let Some(l2) = l2 {
            self.text(&l2, &self.fonts.body, rf(card_r.left + 12.0, hy1 + 30.0, card_r.right - 12.0, hy1 + 52.0), p.sub);
        }
    }

    /// Inline Mobile Hotspot card: local Wi-Fi QR (~25% left) + inline editable SSID, Password, Band & Save (~75% right).
    /// Windows 11-style Account Profile Hero Card inside `Accounts > Your info`.
    fn draw_account_hero(&self, e: usize, x0: f32, x1: f32, y: f32) {
        let p = self.pal;
        let rh = self.heights[e];
        let card_r = rf(x0 + 4.0, y + 4.0, x1 - 4.0, y + rh - 4.0);
        self.fill(card_r, 12.0, p.card);
        self.stroke(card_r, 12.0, p.line, 1.0);

        let acc = model::win_parity::query_account();
        let initial: String = acc
            .username
            .chars()
            .find(|c| c.is_alphanumeric())
            .map(|c| c.to_uppercase().to_string())
            .unwrap_or_else(|| "U".into());

        // Circular Fluent avatar on the left
        let av_s = 68.0;
        let av_l = card_r.left + 20.0;
        let av_t = card_r.top + (card_r.bottom - card_r.top - av_s) * 0.5;
        let av_r = rf(av_l, av_t, av_l + av_s, av_t + av_s);
        self.fill(av_r, av_s * 0.5, alpha(p.accent, 0.92));
        self.stroke(av_r, av_s * 0.5, alpha(p.accent, 0.35), 2.5);
        self.text(&initial, &self.fonts.title, rf(av_l + 22.0, av_t + 16.0, av_l + av_s - 4.0, av_t + av_s - 10.0), D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 1.0 });

        // Identity details on the right
        let tx = av_l + av_s + 20.0;
        let tr = card_r.right - 20.0;
        self.text(&acc.username, &self.fonts.title, rf(tx, card_r.top + 18.0, tr, card_r.top + 50.0), p.text);
        let sub = format!("{} \\ {}  \u{00B7}  Local account", acc.computer, acc.username);
        self.text(&sub, &self.fonts.small, rf(tx, card_r.top + 50.0, tr, card_r.top + 70.0), p.sub);

        // Privilege badge pill (Administrator vs Standard user)
        let (role_lbl, role_col) = if acc.is_admin {
            ("Administrator", rgb(34, 158, 92))
        } else {
            ("Standard user", p.accent)
        };
        let bw = 108.0;
        let br = rf(tx, card_r.top + 74.0, tx + bw, card_r.top + 96.0);
        self.fill(br, 6.0, alpha(role_col, 0.14));
        self.text(role_lbl, &self.fonts.center, br, role_col);
    }

    fn draw_hotspot_card(&self, e: usize, x0: f32, x1: f32, y: f32) {
        let p = self.pal;
        let rh = self.heights[e];
        let card_r = rf(x0 + 4.0, y + 4.0, x1 - 4.0, y + rh - 4.0);
        self.fill(card_r, 12.0, p.card);
        if self.guide_target_entry() == Some(e) {
            self.stroke(card_r, 12.0, p.accent, 2.0);
        } else {
            self.stroke(card_r, 12.0, p.line, 1.0);
        }

        let h = aether_shell_core::quick::hotspot::hotspot();
        let busy = aether_shell_core::quick::hotspot::hotspot_busy();
        let ssid_val = if self.hs_dirty { &self.hs_ssid } else if !h.name.is_empty() { &h.name } else { &self.hs_ssid };
        let pass_val = if self.hs_dirty { &self.hs_pass } else if !h.password.is_empty() { &h.password } else { &self.hs_pass };
        let band_val = if self.hs_dirty { self.hs_band } else { h.band };

        let pad = 14.0f32;
        let inner_w = (card_r.right - card_r.left - pad * 2.0).max(240.0);
        // Left QR pane: ~25% of available content width, clamped to remain scannable without dominating.
        let qr_pane_w = (inner_w * 0.25).clamp(150.0, 204.0);
        let qr_l = card_r.left + pad;
        let qr_t = card_r.top + pad;
        let qr_box_s = (qr_pane_w - 8.0).min(rh - 58.0).max(120.0);
        let qr_r = rf(qr_l, qr_t, qr_l + qr_box_s, qr_t + qr_box_s);

        // Local QR generation directly onto the Direct2D canvas — never opens Photos, never writes password to disk/log.
        let qr_ssid = h.name.trim();
        let qr_pass = h.password.as_str();
        let have_creds = !qr_ssid.is_empty() && !qr_pass.is_empty();
        self.fill(qr_r, 10.0, if have_creds { rgb(255, 255, 255) } else { p.btn });
        self.stroke(qr_r, 10.0, p.line, 1.0);
        if have_creds {
            let payload = aether_shell_core::media::qr::wifi_payload(qr_ssid, qr_pass, false);
            if let Ok(mat) = aether_shell_core::media::qr::encode_qr(&payload) {
                let quiet = 3.0f32;
                let total_m = mat.size as f32 + quiet * 2.0;
                let cell = (qr_box_s - 10.0) / total_m;
                let ox = qr_r.left + 5.0 + quiet * cell;
                let oy = qr_r.top + 5.0 + quiet * cell;
                let dark_mod = rgb(14, 18, 26);
                for row in 0..mat.size {
                    for col in 0..mat.size {
                        if mat.modules[row * mat.size + col] {
                            let ml = ox + col as f32 * cell;
                            let mt = oy + row as f32 * cell;
                            self.fill(rf(ml, mt, ml + cell + 0.35, mt + cell + 0.35), 0.0, dark_mod);
                        }
                    }
                }
            }
        } else {
            let mid = (qr_r.top + qr_r.bottom) * 0.5;
            self.text(
                "Turn on or save",
                &self.fonts.center,
                rf(qr_r.left + 8.0, mid - 18.0, qr_r.right - 8.0, mid),
                p.sub,
            );
            self.text(
                "hotspot first",
                &self.fonts.center,
                rf(qr_r.left + 8.0, mid, qr_r.right - 8.0, mid + 18.0),
                p.sub,
            );
        }
        let qr_cap = if !have_creds {
            "QR unavailable"
        } else if self.hs_dirty {
            "Shows active config (save to update)"
        } else if h.on {
            "Scan to join active hotspot"
        } else {
            "Scan once hotspot is turned on"
        };
        self.text(qr_cap, &self.fonts.small, rf(qr_l, qr_r.bottom + 5.0, qr_l + qr_box_s + 24.0, qr_r.bottom + 24.0), p.sub);

        // Right pane (~75%): Status + Inline SSID + Password (Show/Hide) + Band + Save / Refresh
        let rx0 = qr_l + qr_box_s + 18.0;
        let rx1 = card_r.right - pad;
        let mut ry = card_r.top + pad;

        // Status line
        let st_badge = if busy {
            ("Updating\u{2026}", rgb(230, 165, 45))
        } else if h.on {
            ("Active", rgb(36, 184, 108))
        } else if h.able {
            ("Ready (Off)", p.sub)
        } else {
            ("Unavailable", rgb(224, 92, 92))
        };
        let b_r = rf(rx0, ry, rx0 + 82.0, ry + 22.0);
        self.fill(b_r, 11.0, alpha(st_badge.1, 0.18));
        self.text(st_badge.0, &self.fonts.center, b_r, st_badge.1);
        let status_info = if !h.said.is_empty() {
            format!("{} connected · {}", h.guests, h.said)
        } else if h.on {
            format!("{} device(s) connected", h.guests)
        } else {
            "Edit credentials below and click Save changes".into()
        };
        self.text(&status_info, &self.fonts.small, rf(b_r.right + 10.0, ry + 2.0, rx1, ry + 22.0), p.sub);
        ry += 30.0;

        // Network name (SSID)
        self.text("Network name (SSID)", &self.fonts.small, rf(rx0, ry, rx0 + 180.0, ry + 16.0), p.sub);
        ry += 17.0;
        let ssid_r = rf(rx0, ry, rx1, ry + 30.0);
        let ssid_hot = self.hs_field == 1;
        self.fill(ssid_r, 7.0, p.btn);
        self.stroke(ssid_r, 7.0, if ssid_hot { p.accent } else { p.line }, if ssid_hot { 1.5 } else { 1.0 });
        let ssid_disp = if ssid_hot {
            format!("{ssid_val}|")
        } else if ssid_val.is_empty() {
            "Enter hotspot network name (1–32 chars)".into()
        } else {
            ssid_val.to_string()
        };
        self.text(&ssid_disp, &self.fonts.body, rf(ssid_r.left + 10.0, ssid_r.top + 4.0, ssid_r.right - 10.0, ssid_r.bottom - 4.0), if ssid_val.is_empty() && !ssid_hot { p.sub } else { p.text });
        self.push_hit(Hit::HotspotField(1), ssid_r);
        ry += 36.0;

        // Password + Show/Hide toggle
        self.text("Network password (8–63 characters)", &self.fonts.small, rf(rx0, ry, rx0 + 240.0, ry + 16.0), p.sub);
        ry += 17.0;
        let eye_w = 72.0;
        let pass_r = rf(rx0, ry, rx1 - eye_w - 6.0, ry + 30.0);
        let eye_r = rf(pass_r.right + 6.0, ry, rx1, ry + 30.0);
        let pass_hot = self.hs_field == 2;
        self.fill(pass_r, 7.0, p.btn);
        self.stroke(pass_r, 7.0, if pass_hot { p.accent } else { p.line }, if pass_hot { 1.5 } else { 1.0 });
        let pass_disp = if self.hs_show_pass {
            if pass_hot { format!("{pass_val}|") } else if pass_val.is_empty() { "Enter password".into() } else { pass_val.to_string() }
        } else if pass_val.is_empty() {
            if pass_hot { "|".into() } else { "Enter password".into() }
        } else {
            let dots = "\u{2022}".repeat(pass_val.chars().count().min(32));
            if pass_hot { format!("{dots}|") } else { dots }
        };
        self.text(&pass_disp, &self.fonts.body, rf(pass_r.left + 10.0, pass_r.top + 4.0, pass_r.right - 10.0, pass_r.bottom - 4.0), if pass_val.is_empty() && !pass_hot { p.sub } else { p.text });
        self.push_hit(Hit::HotspotField(2), pass_r);

        self.fill(eye_r, 7.0, mix(p.btn, p.btn_hot, self.heat(Hit::HotspotEye)));
        self.stroke(eye_r, 7.0, p.line, 1.0);
        self.text(if self.hs_show_pass { "Hide" } else { "Show" }, &self.fonts.center, eye_r, p.text);
        self.push_hit(Hit::HotspotEye, eye_r);
        ry += 38.0;

        // Network band (only show supported bands!) + Save / Refresh actions on the bottom row
        let mut bx = rx0;
        let mut bands: Vec<(u8, &str)> = vec![(0, "Auto")];
        if h.band_24_ok {
            bands.push((1, "2.4 GHz"));
        }
        if h.band_5_ok {
            bands.push((2, "5 GHz"));
        }
        for (bid, blbl) in bands {
            let bw = (self.text_w(blbl, &self.fonts.small) + 20.0).max(52.0);
            let br = rf(bx, ry + 2.0, bx + bw, ry + 30.0);
            let sel = band_val == bid;
            self.fill(br, 7.0, if sel { alpha(p.accent, 0.22) } else { mix(p.btn, p.btn_hot, self.heat(Hit::HotspotBand(bid))) });
            self.stroke(br, 7.0, if sel { p.accent } else { p.line }, if sel { 1.3 } else { 1.0 });
            self.text(blbl, &self.fonts.center, br, if sel { p.accent } else { p.text });
            self.push_hit(Hit::HotspotBand(bid), br);
            bx += bw + 6.0;
        }

        let save_w = 112.0;
        let ref_w = 78.0;
        let save_r = rf(rx1 - save_w, ry + 2.0, rx1, ry + 30.0);
        let ref_r = rf(save_r.left - ref_w - 6.0, ry + 2.0, save_r.left - 6.0, ry + 30.0);
        self.fill(ref_r, 7.0, mix(p.btn, p.btn_hot, self.heat(Hit::HotspotRefresh)));
        self.stroke(ref_r, 7.0, p.line, 1.0);
        self.text("Refresh", &self.fonts.center, ref_r, p.text);
        self.push_hit(Hit::HotspotRefresh, ref_r);

        self.fill(save_r, 7.0, p.accent);
        self.text("Save changes", &self.fonts.center, save_r, p.on_accent);
        self.push_hit(Hit::HotspotSave, save_r);
    }

    fn draw_steps(&self, x0: f32, x1: f32, h: f32) {
        let p = self.pal;
        let top = h - STEPS_H;
        self.fill(rf(self.rail_w(), top, x1 + 32.0, h), 0.0, p.bg);
        self.line(x0, top, x1, top, p.line, 1.0);
        let all = Step::all(self.apps_only());
        let at = all.iter().position(|s| *s == self.step).unwrap_or(0);
        let (t, b) = (top + 16.0, top + 52.0);
        let focused = self.kb_focus && self.focus.and_then(|f| self.entries.get(f)) == Some(&Entry::Steps);
        let button = |hit: usize, label: &str, x: f32, from_right: bool, main: bool| {
            let w = (self.text_w(label, &self.fonts.pill) + 40.0).max(92.0);
            let r = if from_right { rf(x - w, t, x, b) } else { rf(x, t, x + w, b) };
            let k = self.heat(Hit::Step(hit));
            if main {
                self.glow(r, 9.0, 1.0);
                self.fill(r, 9.0, D2D1_COLOR_F { a: 0.12 * k, ..p.on_accent });
            } else {
                self.fill(r, 9.0, mix(p.btn, p.btn_hot, k));
            }
            if main && focused {
                self.stroke(rf(r.left - 3.0, r.top - 3.0, r.right + 3.0, r.bottom + 3.0), 11.0, p.accent, 2.0);
            }
            self.text(label, &self.fonts.pill, r, if main { p.on_accent } else { p.text });
            self.push_hit(Hit::Step(hit), r);
            r
        };
        let last = at + 1 == all.len();
        let next = button(STEP_NEXT, if last { "Done" } else { "Next" }, x1, true, true);
        let mut left = next.left - 10.0;
        if !last {
            left = button(STEP_SKIP, "Skip", left, true, false).left - 10.0;
        }
        let mut x = x0;
        if at > 0 {
            x = button(STEP_BACK, "Back", x, false, false).right + 18.0;
        }
        for n in 0..all.len() {
            let k = self.ease((CHOICE, usize::MAX, n), f32::from(n == at), 14.0);
            let r = rf(x, (t + b) * 0.5 - 4.0, x + 8.0 + 14.0 * k, (t + b) * 0.5 + 4.0);
            self.fill(r, 4.0, mix(p.track, p.accent, k));
            x = r.right + 7.0;
        }
        let undo = "Undo everything";
        let w = self.text_w(undo, &self.fonts.small) + 24.0;
        if x + 10.0 + w < left {
            let r = rf(x + 10.0, t + 4.0, x + 10.0 + w, b - 4.0);
            self.fill(r, 8.0, alpha(p.btn_hot, self.heat(Hit::Step(STEP_UNDO))));
            self.text(undo, &self.fonts.small, rf(r.left + 12.0, (t + b) * 0.5 - 9.0, r.right, (t + b) * 0.5 + 9.0), p.sub);
            self.push_hit(Hit::Step(STEP_UNDO), r);
        }
    }

    /// Install an app after its terms were shown, or the apps of another PC.
    fn get_app(&mut self, a: model::Act) {
        use crate::updates::bundle;
        use crate::updates::kinds::Step as Now;
        use crate::updates::state::with;
        let tr = crate::lang::tr;
        let line = |a: &str, b: &str| format!("{}\n{}", tr(a), tr(b));
        let model::Act::GetApp(i) = a else {
            let Some(file) = model::choose_backup(self.h) else { return };
            let Some(list) = model::apps_in_backup(&file) else {
                return self.set_status("This file has no list of apps. Back up the settings on the old PC again".into(), false);
            };
            let rows = bundle::take_over(&list);
            self.pages[self.page].items = model::setup::setup_items();
            self.rebuild_keep_scroll();
            if rows.is_empty() {
                return self.set_status("All apps in this list are on this PC already".into(), true);
            }
            let names: Vec<String> = rows.iter().filter_map(|i| bundle::at(*i)).map(|a| a.1).collect();
            let more = names.len().saturating_sub(12);
            let shown = names.iter().take(12).cloned().collect::<Vec<_>>().join(", ") + &if more > 0 { format!(" + {more}") } else { String::new() };
            let text = format!(
                "{shown}\n\n{}",
                tr("Passwords, accounts, and the files inside the apps do not come along. Each app has terms of its maker; by installing it you accept them.")
            );
            let title = tr("Install {} apps?").replace("{}", &names.len().to_string());
            let buttons = [
                (100, line("Install them all", "One after the other. You can go on working, and stop each of them")),
                (101, line("I choose myself", "They are listed here, each with a button")),
            ];
            if aether_shell_core::takeover::to_windows::dialog(&title, &text, &buttons, None).0 == 100 {
                bundle::get(&rows);
                self.set_status("Your apps are being installed".into(), true);
            }
            return;
        };
        let Some((id, name)) = bundle::at(i) else { return };
        // Pausing, going on, and trying again need no question.
        if with(|s| s.step(&id).is_some_and(|s| !matches!(s, Now::Done { .. }))) {
            return self.set_status(model::run_action(a), true);
        }
        let offer = bundle::OFFERS.get(i);
        let title = tr("Install {}?").replace("{}", &name);
        let text = tr("It comes from its maker, through the Windows Package Manager. By installing it you accept its terms.");
        // Several apps in a row: one click each, once the user has said so.
        while !(self.terms_ok && offer.is_some()) {
            let mut buttons = vec![(100, tr("Install").into_owned())];
            if offer.is_some() {
                buttons.push((101, tr("Read the terms first").into_owned()));
            }
            let (pressed, same) = aether_shell_core::takeover::to_windows::dialog(&title, &text, &buttons, Some(&tr("The same for the other apps in this list")));
            match pressed {
                100 => {
                    self.terms_ok = same;
                    break;
                }
                101 => {
                    model::open(offer.map_or("", |o| o.terms));
                }
                _ => return,
            }
        }
        let said = model::run_action(a);
        self.set_status(said, true);
    }

    /// Settings > Workspaces.
    fn space(&mut self, a: model::Act) {
        use model::{spaces, Act};
        let tr = crate::lang::tr;
        let here = spaces::now(&self.store);
        let mine = here.clone().unwrap_or_default();
        let ask = |now: &str| crate::app_frame::prompt_text(self.h, &tr("Workspace"), &tr("Name"), now).map(|n| n.trim().to_string()).filter(|n| !n.is_empty());
        let r = match a {
            Act::SpaceGo(i) => match spaces::names().get(i) {
                Some(n) => spaces::go(&self.store, n),
                None => return,
            },
            Act::SpaceReady(i) => match spaces::READY.get(i) {
                Some((n, colors, _)) => spaces::add(&self.store, &tr(n), colors),
                None => return,
            },
            Act::SpaceNew => match ask("") {
                Some(n) => spaces::add(&self.store, &n, ""),
                None => return,
            },
            Act::SpaceName => match ask(&mine) {
                Some(n) => spaces::rename(&self.store, &n),
                None => return,
            },
            Act::SpaceDelete => {
                let others: Vec<String> = spaces::names().into_iter().filter(|n| Some(n) != here.as_ref()).collect();
                let buttons: Vec<(i32, String)> = others.iter().enumerate().map(|(i, n)| (100 + i as i32, n.clone())).collect();
                let pressed = aether_shell_core::takeover::to_windows::dialog(&tr("Which workspace shall be deleted?"), &tr("Its look, widgets, and list of apps are gone then. Your files and the apps themselves stay."), &buttons, None).0;
                match others.get(usize::try_from(pressed - 100).unwrap_or(usize::MAX)) {
                    Some(n) if spaces::delete(&self.store, n) => Ok(format!("Deleted: {n}")),
                    Some(_) => Err("The workspace could not be deleted".into()),
                    None => return,
                }
            }
            Act::SpaceApp => match model::pick_program(self.h) {
                Some(p) if spaces::add_app(&mine, &p) => Ok("It opens with this workspace from now on".into()),
                Some(_) => Err("It is on the list already, or the list is full".into()),
                None => return,
            },
            Act::SpaceAppRemove(i) => {
                spaces::remove_app(&mine, i);
                Ok("Removed from the list".into())
            }
            _ => {
                spaces::set_opens_apps(&mine, !spaces::opens_apps(&mine));
                Ok(String::new())
            }
        };
        self.store.clear_cache();
        if let Some(p) = self.pages.iter().position(|p| p.id == "workspaces") {
            self.pages[p].items = spaces::items();
        }
        match r {
            Ok(s) if s.is_empty() => {}
            Ok(s) => self.changed(&s),
            Err(s) => self.set_status(s, false),
        }
        self.wallpaper.invalidate();
        self.rebuild_keep_scroll();
    }

    /// The rows of the page, or what the search found.
    fn arranged(&self) -> Vec<Entry> {
        let mut out = Vec::new();
        let mut last = String::new();
        if self.searching() {
            for (p, pg) in self.pages.iter().enumerate().filter(|(_, pg)| !model::HUBS.iter().any(|h| h.id == pg.id)) {
                for (i, it) in pg.items.iter().enumerate() {
                    if model::matches(pg, it, &self.search) {
                        if last != pg.title {
                            last = pg.title.to_string();
                            out.push(Entry::Head(last.clone()));
                        }
                        out.push(Entry::Row(p, i));
                    }
                }
            }
        } else {
            let pg = &self.pages[self.page];
            if self.setting_up() {
                let only = self.apps_only();
                if self.step.staged(only) {
                    out.push(Entry::Stage);
                }
                for (p, i) in self.step.entries(only, &self.pages) {
                    let g = self.pages[p].items[i].group;
                    if self.step == Step::Apps && g != last {
                        last = g.to_string();
                        out.push(Entry::Head(last.clone()));
                    }
                    out.push(Entry::Row(p, i));
                }
                out.push(Entry::Steps);
                return out;
            }
            if pg.id == "home" {
                out.push(Entry::Hero);
            } else if pg.id == "installed" {
                out.push(Entry::AppMgrBar);
            } else if STAGED.contains(&pg.id) {
                out.push(Entry::Stage);
            }
            let mut last = String::new();
            let mut added_table_head = false;
            for (i, it) in pg.items.iter().enumerate() {
                if pg.id == "installed" && it.group == "Aether App Manager" {
                    continue;
                }
                if !it.group.is_empty() && it.group != last {
                    last = it.group.to_string();
                    out.push(Entry::Head(last.clone()));
                    if pg.id == "installed" && last == "Installed applications" && !added_table_head {
                        out.push(Entry::AppTableHead);
                        added_table_head = true;
                    }
                }
                out.push(Entry::Row(self.page, i));
            }
        }
        out
    }

    /// Where every row stands, and how high it is.
    fn measure(&mut self) {
        // A page whose first rows have no heading needs some room under the small desktop.
        let pg_starts_plain = matches!(self.entries.get(1), Some(Entry::Row(..)));
        let mut y = 0.0;
        let mut tops = Vec::with_capacity(self.entries.len());
        let mut heights = Vec::with_capacity(self.entries.len());
        for (n, e) in self.entries.iter().enumerate() {
            let (h, after) = match e {
                Entry::Hero => (HERO_H - 14.0, 0.0),
                Entry::Stage => (STAGE_H, if pg_starts_plain { 14.0 } else { 0.0 }),
                Entry::AppMgrBar => (76.0, 0.0),
                Entry::AppTableHead => (32.0, 0.0),
                // The first heading sits right under the page title; on Installed apps keep it tight right below AppMgrBar.
                Entry::Head(t) => {
                    let tight = n == 0 || (t == "Installed applications" && matches!(self.entries.get(n.saturating_sub(1)), Some(Entry::AppMgrBar)));
                    (if tight { HEAD_H - 14.0 } else { HEAD_H }, 0.0)
                }
                Entry::Row(p, i) => {
                    let it = &self.pages[*p].items[*i];
                    match (&it.kind, it.look) {
                        (Kind::SmartPreset, _) => (MODES_H, 0.0),
                        (Kind::HotspotCard, _) => (258.0, 0.0),
                        (Kind::AccountHero, _) => (116.0, 0.0),
                        (_, Look::SwitchTiles) => (ROW_H + TILE_H + 42.0, 0.0),
                        (Kind::Action(model::Act::ApplyTheme(_)), _) => (LOOK_H, 0.0),
                        (Kind::Action(model::Act::Uninstall(_)), _) if self.pages[*p].id == "installed" && !self.searching() => (54.0, 0.0),
                        (k @ (Kind::Gallery | Kind::Videos), _) => (ROW_H + self.shelf(k).len().div_ceil(model::gallery::ACROSS) as f32 * (PIC_H + PIC_GAP) + 8.0, 0.0),
                        (k, _) if nearby::in_list(k) && self.near_page() => (self.near.height(k), 0.0),
                        _ => (ROW_H, 0.0),
                    }
                }
                Entry::Reset => (RESET_H, 0.0),
                Entry::Steps => (0.0, 0.0),
            };
            tops.push(y);
            heights.push(h);
            y += h + after;
        }
        self.tops = tops;
        self.heights = heights;
        self.total_h = y;
    }

    /// Something changed in Settings > Updates: new rows, same place on the page.
    /// The list of all settings of Windows is there (model::winlist).
    fn windows_list_changed(&mut self) {
        let Some(p) = self.pages.iter().position(|p| p.id == model::winlist::PAGE) else { return };
        self.pages[p].items = model::winlist::items();
        if self.page != p && !self.searching() {
            return;
        }
        let (scroll, focus) = (self.scroll, self.focus);
        self.rebuild();
        self.scroll = scroll.min(self.max_scroll());
        self.scroll_to = self.scroll;
        self.focus = focus.filter(|&f| f < self.entries.len());
    }

    fn updates_changed(&mut self) {
        let mut need_rebuild = false;
        if let Some(p) = self.pages.iter().position(|p| p.id == "updates") {
            let items = model::update_items();
            let old = &self.pages[p].items;
            let act = |i: &Item| if let Kind::Action(a) = i.kind { Some(a) } else { None };
            let same = old.len() == items.len() && old.iter().zip(&items).all(|(a, b)| a.title == b.title && act(a) == act(b));
            self.pages[p].items = items;
            if !same && (self.page == p || self.searching()) {
                need_rebuild = true;
            }
        }
        if let Some(p) = self.pages.iter().position(|p| p.id == "update_history") {
            let items = model::update_history_items();
            let old = &self.pages[p].items;
            let same = old.len() == items.len() && old.iter().zip(&items).all(|(a, b)| a.title == b.title && a.desc == b.desc);
            self.pages[p].items = items;
            if !same && (self.page == p || self.searching()) {
                need_rebuild = true;
            }
        }
        if !need_rebuild {
            return;
        }
        let (scroll, focus) = (self.scroll, self.focus);
        self.rebuild();
        self.scroll = scroll.min(self.max_scroll());
        self.scroll_to = self.scroll;
        self.focus = focus.filter(|&f| f < self.entries.len());
    }

    /// Keys pressed while a shortcut is being chosen. true = used.
    fn record_keys(&mut self, vk: u16) -> bool {
        use aether_shell_core::personal_cfg::{keys_allowed, keys_text};
        let Some(e) = self.recording else { return false };
        let held = |k: VIRTUAL_KEY| unsafe { GetKeyState(k.0 as i32) } < 0;
        if matches!(VIRTUAL_KEY(vk), VK_CONTROL | VK_MENU | VK_SHIFT | VK_LWIN | VK_RWIN) {
            return true; // more is coming
        }
        self.recording = None;
        let Some(Entry::Row(p, i)) = self.entries.get(e).cloned() else { return true };
        let it = self.item(p, i);
        let (sec, key, title) = (it.sec, it.key, it.title);
        let mods = [(VK_LWIN, 8), (VK_RWIN, 8), (VK_CONTROL, 2), (VK_MENU, 1), (VK_SHIFT, 4)].into_iter().filter(|k| held(k.0)).fold(0u32, |m, k| m | k.1);
        if mods == 0 && VIRTUAL_KEY(vk) == VK_ESCAPE {
            return true;
        }
        let value = if mods == 0 && matches!(VIRTUAL_KEY(vk), VK_BACK | VK_DELETE) {
            None
        } else {
            match keys_text(mods, u32::from(vk)).filter(|_| keys_allowed(mods, u32::from(vk))) {
                Some(t) => Some(t),
                None => {
                    self.set_status("Use the Windows key, or two of Ctrl, Alt, and Shift with another key".into(), false);
                    return true;
                }
            }
        };
        // The same keys can only do one thing (compare normalized chords).
        let norm_val = value.as_ref().map(|v| aether_schema::shortcuts::normalize_chord(v));
        let twin = norm_val.as_ref().and_then(|nv| {
            self.pages
                .iter()
                .flat_map(|p| &p.items)
                .find(|o| {
                    matches!(o.kind, Kind::Keys)
                        && o.key != key
                        && self
                            .store
                            .get(o.sec, o.key)
                            .is_some_and(|cur| aether_schema::shortcuts::normalize_chord(&cur).eq_ignore_ascii_case(nv))
                })
                .map(|o| o.title)
        });
        if let Some(o) = twin {
            self.set_status(format!("Already used for: {}", crate::lang::tr(o)), false);
            return true;
        }
        if value.is_some() {
            if let Some(msg) = aether_shell_core::personal_cfg::shortcut_conflict(mods, u32::from(vk)) {
                self.set_status(msg, false);
                return true;
            }
        }
        let stored = norm_val.as_deref().filter(|s| !s.is_empty()).or(value.as_deref());
        aether_shell_core::personal_cfg::shortcuts_set(key, stored);
        if self.store.set(sec, key, stored) {
            self.changed(&format!("{title}: {}", stored.unwrap_or("None")));
        }
        true
    }

    /// Settings > Windows & shortcuts, and the accent color: rows that need a dialog or the list of rules.
    fn own(&mut self, a: model::Act) {
        use aether_shell_core::personal_cfg::{rules_load, rules_save};
        match a {
            model::Act::ConvertIconTheme => match model::themes::convert_icon_theme_dialog(self.h) {
                Ok(msg) if !msg.is_empty() => {
                    self.set_status(msg, true);
                    if let Some(pg) = self.pages.iter().position(|pg| pg.id == "themes") {
                        self.pages[pg].items = model::themes::theme_items();
                    }
                    self.rebuild();
                }
                Ok(_) => {}
                Err(e) => self.set_status(e, false),
            },
            model::Act::AddonRemove(i) => {
                let file = aether_shell_core::addons::file();
                let all = aether_shell_core::addons::programs(&file);
                if let Some(p) = all.get(i) {
                    let _ = aether_shell_core::addons::remove(&file, &p.path);
                    let _ = self.store.set(aether_shell_core::addons::SECTION, &p.key(), None);
                    self.changed(&format!("Removed add-on: {}", p.name));
                }
                if let Some(pg) = self.pages.iter().position(|pg| pg.id == "addons") {
                    self.pages[pg].items = model::addon_items();
                }
                self.rebuild();
            }
            model::Act::StoreInstallCatalog(i) => {
                if let Some(item) = aether_shell_core::addons::addon_store::STORE_CATALOG.get(i) {
                    match aether_shell_core::addons::addon_store::apply_catalog_item(item) {
                        Ok(res) if res.starts_with("theme:") => {
                            let name = &res["theme:".len()..];
                            match model::themes::apply_theme_by_name(&self.store, name) {
                                Ok(say) if !say.is_empty() => self.changed(&say),
                                Ok(_) => {}
                                Err(e) => self.set_status(e, false),
                            }
                        }
                        Ok(msg) => {
                            self.store.clear_cache();
                            self.changed(&msg);
                            if let Some(pg) = self.pages.iter().position(|pg| pg.id == "addons") {
                                self.pages[pg].items = model::addon_items();
                            }
                            self.rebuild();
                        }
                        Err(e) => self.set_status(e, false),
                    }
                }
            }
            model::Act::StoreInstallFile => {
                use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
                use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
                use windows::Win32::UI::Shell::{FileOpenDialog, IFileOpenDialog, FOS_FORCEFILESYSTEM, SIGDN_FILESYSPATH};
                let picked: Option<std::path::PathBuf> = unsafe {
                    let dlg: IFileOpenDialog = match CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER) {
                        Ok(d) => d,
                        Err(_) => {
                            self.set_status("Could not open file picker".into(), false);
                            return;
                        }
                    };
                    let _ = dlg.SetOptions(FOS_FORCEFILESYSTEM);
                    let _ = dlg.SetTitle(w!("Install AetherRS Add-on (.aetheraddon)"));
                    let spec = [
                        COMDLG_FILTERSPEC { pszName: w!("AetherRS Add-on (*.aetheraddon)"), pszSpec: w!("*.aetheraddon") },
                        COMDLG_FILTERSPEC { pszName: w!("All files (*.*)"), pszSpec: w!("*.*") },
                    ];
                    let _ = dlg.SetFileTypes(&spec);
                    if dlg.Show(Some(self.h)).is_ok() {
                        dlg.GetResult().ok().and_then(|it| {
                            let p = it.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
                            let s = p.to_string().ok();
                            windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as _));
                            s.map(std::path::PathBuf::from)
                        })
                    } else {
                        None
                    }
                };
                if let Some(path) = picked {
                    match std::fs::read(&path) {
                        Ok(bytes) => {
                            match aether_shell_core::addons::addon_store::install_package_into(&bytes, &aether_shell_core::addons::addon_store::addons_root(), false) {
                                Ok(m) => {
                                    self.changed(&format!("Installed {} v{} ({})", m.name, m.version, m.kind.label()));
                                    if let Some(pg) = self.pages.iter().position(|pg| pg.id == "addons") {
                                        self.pages[pg].items = model::addon_items();
                                    }
                                    self.rebuild();
                                }
                                Err(e) => self.set_status(e, false),
                            }
                        }
                        Err(e) => self.set_status(format!("Cannot read package: {e}"), false),
                    }
                }
            }
            model::Act::StoreUninstallPkg(i) => {
                let root = aether_shell_core::addons::addon_store::addons_root();
                let list = aether_shell_core::addons::addon_store::list_installed_in(&root);
                if let Some((m, _)) = list.get(i) {
                    match aether_shell_core::addons::addon_store::uninstall_addon_in(&m.id, &root) {
                        Ok(()) => {
                            self.changed(&format!("Uninstalled {}", m.name));
                            if let Some(pg) = self.pages.iter().position(|pg| pg.id == "addons") {
                                self.pages[pg].items = model::addon_items();
                            }
                            self.rebuild();
                        }
                        Err(e) => self.set_status(e, false),
                    }
                }
            }
            model::Act::StoreRollbackPkg(i) => {
                let root = aether_shell_core::addons::addon_store::addons_root();
                let list = aether_shell_core::addons::addon_store::list_installed_in(&root);
                if let Some((m, _)) = list.get(i) {
                    match aether_shell_core::addons::addon_store::rollback_addon_in(&m.id, &root) {
                        Ok(prev) => {
                            self.changed(&format!("Rolled back {} to v{}", prev.name, prev.version));
                            if let Some(pg) = self.pages.iter().position(|pg| pg.id == "addons") {
                                self.pages[pg].items = model::addon_items();
                            }
                            self.rebuild();
                        }
                        Err(e) => self.set_status(e, false),
                    }
                }
            }
            model::Act::StoreReportPkg(i) => {
                let root = aether_shell_core::addons::addon_store::addons_root();
                let list = aether_shell_core::addons::addon_store::list_installed_in(&root);
                if let Some((m, _)) = list.get(i) {
                    let url = aether_shell_core::addons::addon_store::report_issue_url(&m.id, &m.version);
                    let wurl = crate::wide::to_wide_z(&url);
                    unsafe {
                        let _ = windows::Win32::UI::Shell::ShellExecuteW(
                            Some(self.h),
                            w!("open"),
                            PCWSTR(wurl.as_ptr()),
                            PCWSTR::null(),
                            PCWSTR::null(),
                            SW_SHOWNORMAL,
                        );
                    }
                    self.set_status("Opened report page in your browser (no personal data sent)".into(), true);
                }
            }
            model::Act::RuleToggle(i) => {
                let path = aether_shell_core::addons::addon_store::rules_path();
                let rules = aether_shell_core::addons::addon_store::load_rules(&path);
                if let Some(r) = rules.get(i) {
                    if let Some(on) = aether_shell_core::addons::addon_store::toggle_rule(&r.id) {
                        self.changed(&format!("{}: {}", r.name, if on { "Active" } else { "Off" }));
                        if let Some(pg) = self.pages.iter().position(|pg| pg.id == "addons") {
                            self.pages[pg].items = model::addon_items();
                        }
                        self.rebuild();
                    }
                }
            }
            model::Act::AddonSafeModeToggle => {
                let next = !aether_shell_core::addons::is_safe_mode();
                let _ = aether_shell_core::addons::set_safe_mode(next);
                self.changed(if next {
                    "Add-ons Safe Mode enabled — all external add-ons paused"
                } else {
                    "Add-ons Safe Mode disabled — external add-ons resumed"
                });
                if let Some(pg) = self.pages.iter().position(|pg| pg.id == "addons") {
                    self.pages[pg].items = model::addon_items();
                }
                self.rebuild();
            }
            model::Act::AddonSandboxProbe => {
                let p = aether_shell_core::addons::addon_sandbox::probe_appcontainer();
                self.set_status(
                    format!(
                        "AppContainer sandbox: {} ({})",
                        if p.supported && p.profile_created && p.sid_derived { "Available" } else { "Unavailable" },
                        p.notes
                    ),
                    p.supported && p.profile_created,
                );
            }
            model::Act::KeysReset => {
                for (id, _) in aether_shell_core::personal_cfg::ACTIONS {
                    let _ = self.store.set("keys", id, None);
                    aether_shell_core::personal_cfg::shortcuts_set(id, None);
                }
                for n in 1..=aether_shell_core::personal_cfg::APP_SLOTS {
                    let k = format!("app{n}");
                    let _ = self.store.set("keys", &k, None);
                    aether_shell_core::personal_cfg::shortcuts_set(&k, None);
                }
                self.changed("All custom shortcuts reset to default");
            }
            model::Act::RuleRemove(i) => {
                let mut r = rules_load();
                if i < r.len() {
                    let name = r.remove(i).exe;
                    if rules_save(&r) {
                        self.changed(&format!("Removed: {name}"));
                    }
                }
                if let Some(p) = self.pages.iter().position(|p| p.id == "windows") {
                    self.pages[p].items = model::window_items();
                }
                self.rebuild();
            }
            model::Act::NeverSlowAdd | model::Act::NeverSlowRemove(_) => {
                let mut v = model::never_slow();
                if let model::Act::NeverSlowRemove(i) = a {
                    if i < v.len() {
                        v.remove(i);
                    }
                } else if let Some(p) = model::pick_program(self.h) {
                    let link = p.to_ascii_lowercase().ends_with(".lnk");
                    let p = if link { aether_shell_core::files::file_ops::shell_link_target(&p).unwrap_or_default() } else { p };
                    let n = crate::gov_logic::never_name(&p);
                    if !n.is_empty() && !v.contains(&n) {
                        v.push(n);
                    }
                } else {
                    return;
                }
                if self.store.set("governor", "never", Some(&v.join("|"))) {
                    self.changed("Saved");
                }
                if let Some(p) = self.pages.iter().position(|p| p.id == "performance") {
                    self.pages[p].items = model::performance_items();
                }
                self.rebuild();
            }
            model::Act::WindowsAppRemove(i) => {
                if let Some(t) = aether_shell_core::takeover::to_windows::always_list().get(i) {
                    if aether_shell_core::takeover::to_windows::set_always(t, false) {
                        self.changed(&format!("Removed: {}", aether_shell_core::takeover::to_windows::always_name(t)));
                    }
                }
                if let Some(p) = self.pages.iter().position(|p| p.id == "windows") {
                    self.pages[p].items = model::window_items();
                }
                self.rebuild();
            }
            model::Act::KeyApp(n) => {
                if let Some(p) = model::pick_program(self.h) {
                    if self.store.set("keys", &format!("app{n}path"), Some(&p)) {
                        self.changed(&format!("App {n}: {}", p.rsplit('\\').next().unwrap_or(&p)));
                    }
                }
            }
            model::Act::NetForgetProfile(idx) => {
                let profiles = model::net_info::snapshot().wifi_known;
                let Some(p) = profiles.get(idx) else {
                    self.set_status("Wi-Fi profile list changed — refreshing".into(), true);
                    model::net_info::refresh_async(true);
                    return;
                };
                match model::net_info::forget_wifi_profile(p) {
                    Ok(msg) => {
                        self.set_status(msg, true);
                        for id in ["net_wifi", "net_wifi_known"] {
                            if let Some(pg) = self.pages.iter().position(|pg| pg.id == id) {
                                self.pages[pg].items = if id == "net_wifi" {
                                    model::wifi_page_items()
                                } else {
                                    model::wifi_known_items()
                                };
                            }
                        }
                        self.rebuild();
                        self.near_opened();
                    }
                    Err(e) => self.set_status(e, false),
                }
            }
            model::Act::EthEditIp => {
                let s = model::net_info::snapshot();
                let cur = if s.ethernet_dhcp || s.ethernet_ipv4.is_empty() {
                    "dhcp".to_string()
                } else {
                    format!("{} {} {}", s.ethernet_ipv4, s.ethernet_subnet, s.ethernet_gateway).trim().to_string()
                };
                if let Some(spec) = crate::app_frame::prompt_text(
                    self.h,
                    "Edit IP assignment",
                    "Enter \"dhcp\" for Automatic, or \"<IPv4> <SubnetMask> [Gateway]\":",
                    &cur,
                ) {
                    let msg = model::net_info::apply_ethernet_ip(&spec);
                    self.set_status(msg, true);
                }
            }
            model::Act::EthEditDns => {
                let s = model::net_info::snapshot();
                let cur = if s.ethernet_dns.is_empty() { "dhcp".to_string() } else { s.ethernet_dns };
                if let Some(spec) = crate::app_frame::prompt_text(
                    self.h,
                    "Edit DNS server assignment",
                    "Enter \"dhcp\" for Automatic, or \"<PrimaryDNS> [SecondaryDNS]\" (e.g. 1.1.1.1 1.0.0.1):",
                    &cur,
                ) {
                    let msg = model::net_info::apply_ethernet_dns(&spec);
                    self.set_status(msg, true);
                }
            }
            model::Act::NetForgetWifi => {
                let profiles = model::net_info::snapshot().wifi_known;
                if profiles.is_empty() {
                    self.set_status("No saved Wi-Fi network profiles found".into(), true);
                    return;
                }
                let Ok(menu) = (unsafe { CreatePopupMenu() }) else { return };
                for (i, p) in profiles.iter().enumerate() {
                    let w = crate::wide::to_wide_z(&format!("Forget {p}"));
                    let _ = unsafe { AppendMenuW(menu, MF_STRING, 1 + i, crate::wide::pcw(&w)) };
                }
                let mut pt = POINT::default();
                let _ = unsafe { GetCursorPos(&mut pt) };
                let cmd = unsafe { TrackPopupMenu(menu, TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RETURNCMD, pt.x, pt.y, Some(0), self.h, None) }.0 as usize;
                let _ = unsafe { DestroyMenu(menu) };
                if let Some(p) = cmd.checked_sub(1).and_then(|i| profiles.get(i)) {
                    match model::net_info::forget_wifi_profile(p) {
                        Ok(msg) => self.set_status(msg, true),
                        Err(e) => self.set_status(e, false),
                    }
                }
            }
            model::Act::HotspotConfig => {
                let h = aether_shell_core::quick::hotspot::hotspot();
                let Some(ssid) = crate::app_frame::prompt_text(
                    self.h,
                    "Mobile Hotspot network name",
                    "Enter Wi-Fi hotspot SSID (1–32 characters):",
                    &h.name,
                ) else {
                    return;
                };
                let Some(pass) = crate::app_frame::prompt_text(
                    self.h,
                    "Mobile Hotspot password",
                    "Enter Wi-Fi hotspot password (8–63 characters):",
                    &h.password,
                ) else {
                    return;
                };
                aether_shell_core::quick::hotspot::hotspot_name(ssid, pass);
                self.set_status("Updating Mobile Hotspot credentials\u{2026}".into(), true);
            }
            model::Act::ProxySetScript => {
                let cur = model::net_info::snapshot().proxy_script;
                if let Some(url) = crate::app_frame::prompt_text(
                    self.h,
                    "Proxy setup script",
                    "Enter PAC script URL (leave empty to clear):",
                    &cur,
                ) {
                    let msg = model::net_info::set_proxy_script(&url);
                    self.set_status(msg, true);
                }
            }
            model::Act::ProxySetManual => {
                let cur = model::net_info::snapshot().proxy_server;
                if let Some(srv) = crate::app_frame::prompt_text(
                    self.h,
                    "Manual proxy server",
                    "Enter proxy address and port (e.g. 127.0.0.1:8080):",
                    &cur,
                ) {
                    let on = !srv.trim().is_empty();
                    let msg = model::net_info::set_proxy_manual(on, Some(&srv), None);
                    self.set_status(msg, true);
                }
            }
            model::Act::ProxySetBypass => {
                let cur = model::net_info::snapshot().proxy_bypass;
                if let Some(list) = crate::app_frame::prompt_text(
                    self.h,
                    "Proxy bypass list",
                    "Semicolon-separated hosts to bypass proxy (e.g. localhost;127.0.0.1;<local>):",
                    &cur,
                ) {
                    let on = model::net_info::snapshot().proxy_manual_on;
                    let msg = model::net_info::set_proxy_manual(on, None, Some(&list));
                    self.set_status(msg, true);
                }
            }
            model::Act::AboutRenamePc => {
                let cur = crate::about_info::snapshot()
                    .map(|s| s.device_name)
                    .unwrap_or_default();
                if let Some(name) = crate::app_frame::prompt_text(
                    self.h,
                    "Rename this PC",
                    "Enter a new PC name (1–15 letters, numbers, or hyphens; restart required):",
                    &cur,
                ) {
                    match crate::about_info::rename_pc(self.h, &name) {
                        Ok(msg) => self.set_status(msg, true),
                        Err(e) => self.set_status(e, false),
                    }
                }
            }
            model::Act::AboutCopy => {
                if let Some(s) = crate::about_info::snapshot() {
                    let net = model::net_info::snapshot().adapters_short;
                    let text = crate::about_info::copyable_summary(&s, &net);
                    if crate::about_info::copy_to_clipboard(&text) {
                        self.set_status("Copied device and Windows specifications to clipboard".into(), true);
                    } else {
                        self.set_status("Could not copy specifications to clipboard".into(), false);
                    }
                } else {
                    crate::about_info::refresh_async(true);
                    self.set_status("Still loading device specifications\u{2026}".into(), true);
                }
            }
            model::Act::InstallAppWinget => {
                if let Some(pkg) = crate::app_frame::prompt_text(
                    self.h,
                    "Install application (WinGet)",
                    "Enter an exact WinGet package ID (e.g. Mozilla.Firefox, 7zip.7zip, Git.Git):",
                    "",
                ) {
                    let pkg = pkg.trim().to_string();
                    if !pkg.is_empty() {
                        let ask = crate::wide::to_wide_z(&format!(
                            "Install '{pkg}' from Windows Package Manager (WinGet)?\n\nBy continuing you accept the publisher's package terms."
                        ));
                        let yes = unsafe {
                            MessageBoxW(Some(self.h), PCWSTR(ask.as_ptr()), w!("Aether App Manager"), MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2)
                        } == IDYES;
                        if yes {
                            self.set_status(format!("Installing {pkg} via WinGet\u{2026}"), true);
                            crate::updates::installed::install_winget(pkg, |said| crate::log::log(&format!("app manager: {said}")));
                        }
                    }
                }
            }
            model::Act::Uninstall(name) => {
                use crate::updates::installed;
                let Some(app) = installed::list().and_then(|l| l.into_iter().find(|a| a.name == name)) else { return };
                let Ok(menu) = (unsafe { CreatePopupMenu() }) else { return };
                const CMD_UNINST: usize = 1;
                const CMD_MODIFY: usize = 2;
                const CMD_REPAIR: usize = 3;
                const CMD_TERM: usize = 4;
                const CMD_LOC: usize = 5;
                const CMD_WIN_ADV: usize = 6;
                let add = |id: usize, txt: &str| {
                    let w = crate::wide::to_wide_z(&crate::lang::tr(txt));
                    let _ = unsafe { AppendMenuW(menu, MF_STRING, id, crate::wide::pcw(&w)) };
                };
                if app.modify_cmd.is_some() {
                    add(CMD_MODIFY, "Modify");
                }
                if app.can_repair {
                    add(CMD_REPAIR, if app.is_packaged() { "Repair / Reset (Windows Settings)" } else { "Repair" });
                }
                if app.is_running() {
                    add(CMD_TERM, "Terminate running process");
                }
                if !app.location.is_empty() && std::path::Path::new(&app.location).is_dir() {
                    add(CMD_LOC, "Open installation location");
                }
                if app.is_packaged() {
                    add(CMD_WIN_ADV, "Advanced options / Move / Background permissions");
                }
                add(CMD_UNINST, "Uninstall");
                let mut pt = POINT::default();
                let _ = unsafe { GetCursorPos(&mut pt) };
                let cmd = unsafe { TrackPopupMenu(menu, TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RETURNCMD, pt.x, pt.y, Some(0), self.h, None) }.0 as usize;
                let _ = unsafe { DestroyMenu(menu) };
                match cmd {
                    CMD_UNINST => {
                        let ask = crate::wide::to_wide_z(&crate::lang::tr("Remove {}?\n\nIts own uninstaller does the work. Save your work in the app first.").replace("{}", name));
                        let yes = unsafe { MessageBoxW(Some(self.h), PCWSTR(ask.as_ptr()), w!("AetherRS"), MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2) } == IDYES;
                        if yes {
                            self.set_status(crate::lang::tr("Removing: {}").replace("{}", name), true);
                            installed::remove(app, |said| crate::log::log(&format!("installed apps: {said}")));
                        }
                    }
                    CMD_MODIFY => {
                        self.set_status(crate::lang::tr("Starting Modify for {}\u{2026}").replace("{}", name), true);
                        installed::modify(app, |said| crate::log::log(&format!("installed apps: {said}")));
                    }
                    CMD_REPAIR => {
                        self.set_status(crate::lang::tr("Starting Repair for {}\u{2026}").replace("{}", name), true);
                        installed::repair(app, |said| crate::log::log(&format!("installed apps: {said}")));
                    }
                    CMD_TERM => {
                        let ask = crate::wide::to_wide_z(&format!("Terminate running processes for {name}? Unsaved work in the app may be lost."));
                        let yes = unsafe { MessageBoxW(Some(self.h), PCWSTR(ask.as_ptr()), w!("Aether App Manager"), MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2) } == IDYES;
                        if yes {
                            match installed::terminate(&app) {
                                Ok(n) => self.set_status(format!("Terminated {n} process(es) for {name}"), true),
                                Err(e) => self.set_status(e, false),
                            }
                        }
                    }
                    CMD_LOC => {
                        model::open(&app.location);
                        self.set_status(format!("Opened folder for {name}"), true);
                    }
                    CMD_WIN_ADV => {
                        model::open("ms-settings:appsfeatures");
                        self.set_status(format!("Opened Windows Settings for {name}"), true);
                    }
                    _ => {}
                }
            }
            model::Act::NotchAccent | model::Act::NotchColor => {
                let ground = a == model::Act::NotchColor;
                let key = if ground { "notchcolor" } else { "notchaccent" };
                let now = self.store.get("shell", key).unwrap_or_default();
                if let Some(c) = model::pick_color(self.h, &now) {
                    // A background of one's own also needs the style that uses it.
                    let ok = self.store.set("shell", key, Some(&c)) && (!ground || self.store.set("shell", "notchstyle", Some("4")));
                    if ok {
                        let _ = self.store.set("shell", aether_schema::notch_look::OWN, Some("1"));
                        self.changed(&format!("Notch: {c}"));
                    }
                }
            }
            model::Act::AddPrinterScan => {
                self.trigger_printer_scan();
                self.set_status("Searching USB, Wi-Fi, Bluetooth, and 3D printers…".into(), true);
            }
            model::Act::AddPrinterIp => {
                if let Some(ip) = crate::app_frame::prompt_text(
                    self.h,
                    "Add printer by IP address",
                    "Enter the printer's IP address (for example 192.168.1.50)",
                    "",
                ) {
                    let ip = ip.trim().to_string();
                    if !ip.is_empty() {
                        match aether_shell_core::devices::printers::add_network_printer_ip(&ip, "") {
                            Ok(msg) => {
                                self.refresh_printers_now();
                                self.set_status(msg, true);
                            }
                            Err(e) => self.set_status(e, false),
                        }
                    }
                }
            }
            model::Act::ToggleWinWidgets => {
                use crate::win_widgets_policy::{self, PolicyState};
                match win_widgets_policy::state() {
                    PolicyState::ManagedByOrg(_) => {
                        self.set_status("Windows Widgets is managed by your administrator or organization.".into(), false);
                    }
                    PolicyState::TurnedOffByAether => match win_widgets_policy::set_via_uac(self.h, false) {
                        Ok(()) => self.set_status("Windows built-in widgets turned back on (sign out and back in if needed)".into(), true),
                        Err(e) => self.set_status(e, false),
                    },
                    PolicyState::WindowsOn => match win_widgets_policy::set_via_uac(self.h, true) {
                        Ok(()) => self.set_status("Windows built-in widgets turned off for all accounts on this PC".into(), true),
                        Err(e) => self.set_status(e, false),
                    },
                }
            }
            model::Act::PrinterVendorApps => {
                let apps = aether_shell_core::devices::printers::detect_vendor_apps();
                let prev = aether_shell_core::devices::printers::list_previous_printers();
                if apps.is_empty() && prev.is_empty() {
                    self.set_status("No printer vendor apps (Epson, HP, Canon, Brother) or disconnected printers detected".into(), true);
                } else if !apps.is_empty() {
                    let Ok(menu) = (unsafe { CreatePopupMenu() }) else { return };
                    for (idx, (name, _)) in apps.iter().enumerate() {
                        let w = crate::wide::to_wide_z(name);
                        let _ = unsafe { AppendMenuW(menu, MF_STRING, idx + 1, crate::wide::pcw(&w)) };
                    }
                    if !prev.is_empty() {
                        let _ = unsafe { AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null()) };
                        let lbl = crate::wide::to_wide_z(&format!("Previously used (disconnected): {}", prev.len()));
                        let _ = unsafe { AppendMenuW(menu, MF_STRING | MF_GRAYED, 900, crate::wide::pcw(&lbl)) };
                        for (p_name, p_mfg) in prev.iter().take(6) {
                            let txt = if p_mfg.is_empty() { p_name.clone() } else { format!("{p_name} ({p_mfg})") };
                            let w = crate::wide::to_wide_z(&txt);
                            let _ = unsafe { AppendMenuW(menu, MF_STRING | MF_GRAYED, 901, crate::wide::pcw(&w)) };
                        }
                    }
                    let mut pt = POINT::default();
                    let _ = unsafe { GetCursorPos(&mut pt) };
                    let cmd = unsafe { TrackPopupMenu(menu, TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RETURNCMD, pt.x, pt.y, Some(0), self.h, None) }.0 as usize;
                    let _ = unsafe { DestroyMenu(menu) };
                    if cmd >= 1 && cmd <= apps.len() {
                        let (ref name, ref path) = apps[cmd - 1];
                        let pw = crate::wide::to_wide_z(&path.to_string_lossy());
                        let _ = unsafe {
                            windows::Win32::UI::Shell::ShellExecuteW(
                                Some(self.h),
                                w!("open"),
                                crate::wide::pcw(&pw),
                                PCWSTR::null(),
                                PCWSTR::null(),
                                SW_SHOWNORMAL,
                            )
                        };
                        self.set_status(format!("Opened {name}"), true);
                    }
                } else {
                    let names: Vec<String> = prev.iter().take(5).map(|(n, _)| n.clone()).collect();
                    self.set_status(format!("Previously used (disconnected): {}", names.join(", ")), true);
                }
            }
            model::Act::TaskMgrIfeo => {
                let dir = model::install_dir();
                let said = aether_shell_core::takeover::apps_triggers::toggle_taskmgr_ifeo_with_uac(self.h, &dir);
                let ok = !said.starts_with("Cancelled") && !said.starts_with("Administrator permission was");
                self.set_status(said, ok);
            }
            model::Act::PickDefaultTerminal => {
                let list = aether_shell_core::programs::terminal_shell::detect_all();
                let cur = aether_shell_core::programs::terminal_shell::selected_external_id();
                let Ok(menu) = (unsafe { CreatePopupMenu() }) else { return };
                let auto_w = crate::wide::to_wide_z(&crate::lang::tr("Automatic"));
                let auto_f = if cur.is_empty() { MF_STRING | MF_CHECKED } else { MF_STRING };
                let _ = unsafe { crate::lang::AppendMenuW(menu, auto_f, 1, crate::wide::pcw(&auto_w)) };
                for (i, t) in list.iter().enumerate() {
                    let w = crate::wide::to_wide_z(&t.label);
                    let f = if cur.eq_ignore_ascii_case(&t.id) { MF_STRING | MF_CHECKED } else { MF_STRING };
                    let _ = unsafe { AppendMenuW(menu, f, 2 + i, crate::wide::pcw(&w)) };
                }
                let mut pt = POINT::default();
                let _ = unsafe { GetCursorPos(&mut pt) };
                let cmd = unsafe {
                    TrackPopupMenu(menu, TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RETURNCMD, pt.x, pt.y, Some(0), self.h, None)
                };
                let _ = unsafe { DestroyMenu(menu) };
                if cmd.0 == 1 {
                    let _ = self.store.set("files", "ext_terminal", None);
                    self.changed(&format!("Default terminal: {}", aether_shell_core::programs::terminal_shell::selected_external_label()));
                } else if cmd.0 >= 2 {
                    if let Some(t) = list.get((cmd.0 - 2) as usize) {
                        let _ = self.store.set("files", "ext_terminal", Some(&t.id));
                        self.changed(&format!("Default terminal: {}", t.label));
                    }
                }
            }
            model::Act::AddCustomTerminal => {
                if let Some(exe) = model::pick_program(self.h) {
                    let def_name = std::path::Path::new(&exe)
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("Custom Terminal")
                        .to_string();
                    if let Some(name) = crate::app_frame::prompt_text(
                        self.h,
                        "Add custom terminal",
                        "Display name for this terminal:",
                        &def_name,
                    ) {
                        let args = crate::app_frame::prompt_text(
                            self.h,
                            "Terminal arguments (optional)",
                            "Optional startup arguments (use {dir} for the folder path):",
                            "",
                        )
                        .unwrap_or_default();
                        match aether_shell_core::programs::terminal_shell::add_custom_terminal(&name, &exe, &args) {
                            Ok(id) => {
                                let _ = self.store.set("files", "ext_terminal", Some(&id));
                                self.changed(&format!("Default terminal: {}", name.trim()));
                            }
                            Err(e) => self.set_status(e, false),
                        }
                    }
                }
            }
            model::Act::NotchEditEnter => {
                model::notch_editor::begin_edit(&self.store);
                let _ = model::notch_editor::trigger_live_edit();
                if let Some(p) = self.pages.iter().position(|p| p.id == "notch_edit") {
                    self.set_page(p);
                }
                self.set_status("The notch is open for editing at the top of the screen".into(), true);
            }
            model::Act::NotchEditApply => {
                model::notch_editor::apply_edit();
                self.changed("Saved");
                if let Some(p) = self.pages.iter().position(|p| p.id == "notch") {
                    self.set_page(p);
                }
            }
            model::Act::NotchEditCancel => {
                let reverted = model::notch_editor::discard_edit(&self.store);
                self.store.clear_cache();
                if reverted {
                    self.changed("The notch is as it was before");
                } else {
                    self.set_status("Nothing to undo".into(), true);
                }
                if let Some(p) = self.pages.iter().position(|p| p.id == "notch") {
                    self.set_page(p);
                }
            }
            model::Act::NotchPageReorder => {
                let order = model::notch_editor::page_order(&self.store);
                let Ok(menu) = (unsafe { CreatePopupMenu() }) else { return };
                for (idx, id) in order.iter().enumerate() {
                    let lbl = model::notch_editor::PAGE_IDS.iter().find(|(k, _)| k == id).map_or(id.as_str(), |(_, l)| *l);
                    let up = crate::wide::to_wide_z(&format!("Move '{lbl}' earlier"));
                    let dn = crate::wide::to_wide_z(&format!("Move '{lbl}' later"));
                    if idx > 0 {
                        let _ = unsafe { AppendMenuW(menu, MF_STRING, 100 + idx, crate::wide::pcw(&up)) };
                    }
                    if idx + 1 < order.len() {
                        let _ = unsafe { AppendMenuW(menu, MF_STRING, 200 + idx, crate::wide::pcw(&dn)) };
                    }
                }
                let mut pt = POINT::default();
                let _ = unsafe { GetCursorPos(&mut pt) };
                let cmd = unsafe { TrackPopupMenu(menu, TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RETURNCMD, pt.x, pt.y, Some(0), self.h, None) }.0 as usize;
                let _ = unsafe { DestroyMenu(menu) };
                if cmd >= 100 && cmd < 100 + order.len() {
                    let id = &order[cmd - 100];
                    if model::notch_editor::move_page(&self.store, id, -1).is_some() {
                        self.changed("Moved Notch page earlier");
                    }
                } else if cmd >= 200 && cmd < 200 + order.len() {
                    let id = &order[cmd - 200];
                    if model::notch_editor::move_page(&self.store, id, 1).is_some() {
                        self.changed("Moved Notch page later");
                    }
                }
            }
            model::Act::NotchPageRename => {
                let names = model::notch_editor::parse_page_names(&self.store.get("shell", "notchpage_names").unwrap_or_default());
                let Ok(menu) = (unsafe { CreatePopupMenu() }) else { return };
                for (idx, &(id, def)) in model::notch_editor::PAGE_IDS.iter().enumerate() {
                    let cur = names.get(id).map(String::as_str).unwrap_or(def);
                    let w = crate::wide::to_wide_z(cur);
                    let _ = unsafe { AppendMenuW(menu, MF_STRING, 1 + idx, crate::wide::pcw(&w)) };
                }
                let mut pt = POINT::default();
                let _ = unsafe { GetCursorPos(&mut pt) };
                let cmd = unsafe { TrackPopupMenu(menu, TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RETURNCMD, pt.x, pt.y, Some(0), self.h, None) }.0 as usize;
                let _ = unsafe { DestroyMenu(menu) };
                if let Some(&(id, def)) = cmd.checked_sub(1).and_then(|i| model::notch_editor::PAGE_IDS.get(i)) {
                    let cur = names.get(id).map(String::as_str).unwrap_or(def);
                    if let Some(new_name) = crate::app_frame::prompt_text(
                        self.h,
                        "Rename Notch page",
                        "Enter a new tab label (leave empty to restore default):",
                        cur,
                    ) {
                        if model::notch_editor::rename_page(&self.store, id, &new_name) {
                            self.changed("Updated Notch page name");
                        }
                    }
                }
            }
            model::Act::NotchPageAdd | model::Act::NotchPageRemove => {
                let want_enable = a == model::Act::NotchPageAdd;
                let candidates: Vec<(&str, &str)> = model::notch_editor::PAGE_IDS
                    .iter()
                    .copied()
                    .filter(|(id, _)| {
                        let on = self.store.get("shell", &format!("npage_{id}")).map_or(true, |v| v.trim() != "0");
                        if want_enable { !on } else { on }
                    })
                    .collect();
                if candidates.is_empty() {
                    self.set_status(
                        if want_enable { "All Notch pages are already enabled".into() } else { "No removable Notch pages left".into() },
                        true,
                    );
                    return;
                }
                let Ok(menu) = (unsafe { CreatePopupMenu() }) else { return };
                for (idx, &(_, lbl)) in candidates.iter().enumerate() {
                    let w = crate::wide::to_wide_z(lbl);
                    let _ = unsafe { AppendMenuW(menu, MF_STRING, 1 + idx, crate::wide::pcw(&w)) };
                }
                let mut pt = POINT::default();
                let _ = unsafe { GetCursorPos(&mut pt) };
                let cmd = unsafe { TrackPopupMenu(menu, TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RETURNCMD, pt.x, pt.y, Some(0), self.h, None) }.0 as usize;
                let _ = unsafe { DestroyMenu(menu) };
                if let Some(&(id, lbl)) = cmd.checked_sub(1).and_then(|i| candidates.get(i)) {
                    let val = if want_enable { "1" } else { "0" };
                    if self.store.set("shell", &format!("npage_{id}"), Some(val)) {
                        self.changed(&format!("{lbl}: {}", if want_enable { "added" } else { "removed" }));
                    }
                }
            }
            model::Act::NotchResetDefault => {
                model::notch_editor::reset_defaults(&self.store);
                self.store.clear_cache();
                self.changed("Notch settings reset to defaults");
                self.rebuild();
            }
            model::Act::Parity("reset_dock_mag") => {
                for (k, v) in [
                    ("barzoom", "1"),
                    ("bariconsize", "100"),
                    ("barzoom_max", "160"),
                    ("barzoom_radius", "26"),
                    ("barzoom_curve", "0"),
                    ("barzoom_speed", "100"),
                    ("barzoom_lift", "0"),
                    ("barzoom_neighbor", "100"),
                    ("barzoom_len", "1"),
                    ("barzoom_sens", "100"),
                ] {
                    let _ = self.store.set("shell", k, Some(v));
                }
                self.store.clear_cache();
                self.changed("Dock magnification restored to defaults");
                self.rebuild();
            }
            model::Act::DefaultAppsPick(target) => {
                if target.starts_with('.') {
                    match model::default_apps::show_default_app_picker(self.h, target) {
                        Ok(Some(msg)) => {
                            if let Some(pg) = self.pages.iter().position(|pg| pg.id == "default_apps") {
                                self.pages[pg].items = model::default_apps_items();
                            }
                            self.rebuild();
                            self.set_status(msg, true);
                        }
                        Ok(None) => {}
                        Err(e) => self.set_status(e, false),
                    }
                } else if target.eq_ignore_ascii_case("https") || target.eq_ignore_ascii_case("http") {
                    match model::default_apps::show_default_browser_picker(self.h) {
                        Ok(Some(msg)) => {
                            if let Some(pg) = self.pages.iter().position(|pg| pg.id == "default_apps") {
                                self.pages[pg].items = model::default_apps_items();
                            }
                            self.rebuild();
                            self.set_status(msg, true);
                        }
                        Ok(None) => {}
                        Err(e) => self.set_status(e, false),
                    }
                } else {
                    if !aether_shell_core::links::shell_ipc::ask_shell_open("ms-settings:defaultapps") {
                        let wuri = crate::wide::to_wide_z("ms-settings:defaultapps");
                        unsafe {
                            let _ = windows::Win32::UI::Shell::ShellExecuteW(
                                Some(self.h),
                                w!("open"),
                                PCWSTR(wuri.as_ptr()),
                                PCWSTR::null(),
                                PCWSTR::null(),
                                SW_SHOWNORMAL,
                            );
                        }
                    }
                    self.set_status(format!("Opened Windows Default Apps to change {target}"), true);
                }
            }
            model::Act::DefaultAppsCustomExt => {
                if let Some(raw) = crate::app_frame::prompt_text(
                    self.h,
                    "Choose file extension",
                    "Enter a file extension (for example .md, .svg, .log, .docx):",
                    ".md",
                ) {
                    let ext = model::default_apps::normalize_ext(&raw);
                    if ext.len() >= 2 && ext[1..].chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
                        match model::default_apps::show_default_app_picker(self.h, &ext) {
                            Ok(Some(msg)) => {
                                if let Some(pg) = self.pages.iter().position(|pg| pg.id == "default_apps") {
                                    self.pages[pg].items = model::default_apps_items();
                                }
                                self.rebuild();
                                self.set_status(msg, true);
                            }
                            Ok(None) => {}
                            Err(e) => self.set_status(e, false),
                        }
                    } else {
                        self.set_status("Please enter a valid extension such as .md or .svg".into(), false);
                    }
                }
            }
            model::Act::UpdHistoryRefresh => {
                crate::updates::system::refresh_history();
                self.set_status("Refreshing Windows Update history\u{2026}".into(), true);
            }
            model::Act::UpdHistoryItem(idx) => {
                let info = crate::updates::state::with(|s| s.win_history.get(idx).cloned());
                if let Some(h) = info {
                    let details = format!(
                        "{}\n\nDate: {}\nStatus: {}",
                        h.title,
                        if h.date.is_empty() { "Unknown" } else { h.date.as_str() },
                        h.status
                    );
                    let w_msg = crate::wide::to_wide_z(&details);
                    unsafe {
                        let _ = MessageBoxW(Some(self.h), PCWSTR(w_msg.as_ptr()), w!("Update details"), MB_OK | MB_ICONINFORMATION);
                    }
                }
            }
            model::Act::NotifSoundPick => {
                use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER};
                use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
                use windows::Win32::UI::Shell::{FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH};
                let mut picked: Option<String> = None;
                // SAFETY: standard COM FileOpenDialog on STA UI thread.
                unsafe {
                    if let Ok(dlg) = CoCreateInstance::<_, IFileOpenDialog>(&FileOpenDialog, None, CLSCTX_INPROC_SERVER) {
                        let filt = [COMDLG_FILTERSPEC { pszName: w!("WAV audio (*.wav)"), pszSpec: w!("*.wav") }];
                        let _ = dlg.SetFileTypes(&filt);
                        let _ = dlg.SetTitle(w!("Choose notification sound (.wav)"));
                        if dlg.Show(Some(self.h)).is_ok() {
                            if let Ok(si) = dlg.GetResult() {
                                if let Ok(p) = si.GetDisplayName(SIGDN_FILESYSPATH) {
                                    if !p.0.is_null() {
                                        let mut n = 0usize;
                                        while *p.0.add(n) != 0 {
                                            n += 1;
                                        }
                                        picked = Some(String::from_utf16_lossy(std::slice::from_raw_parts(p.0, n)));
                                        CoTaskMemFree(Some(p.0 as *const std::ffi::c_void));
                                    }
                                }
                            }
                        }
                    }
                }
                if let Some(path) = picked {
                    let valid = std::fs::read(&path).ok().and_then(|b| aether_shell_core::media::tones::quieter(b, 100)).is_some();
                    if !valid {
                        self.set_status("Could not read WAV file (only valid PCM WAV files are supported).".into(), false);
                        return;
                    }
                    if self.store.set("shell", "notifsound_custom", Some(&path)) {
                        let name = path.rsplit('\\').next().unwrap_or(&path);
                        self.changed(&format!("Custom notification sound: {name}"));
                    }
                }
            }
            model::Act::NotifSoundReset => {
                aether_shell_core::media::tones::stop();
                let _ = self.store.set("shell", "notifsound", Some("1"));
                let _ = self.store.set("shell", "soundvol", Some("60"));
                let _ = self.store.set("shell", "sounds", Some("windows"));
                for k in ["notifsound_general", "notifsound_msg", "notifsound_mail", "notifsound_alert", "notifsound_custom"] {
                    let _ = self.store.set("shell", k, None);
                }
                self.changed("Notification sounds reset to defaults");
            }
            model::Act::StorageOverview(1) => {
                if let Some(p) = self.pages.iter().position(|p| p.id == "installed") {
                    self.set_page(p);
                }
            }
            model::Act::StorageClean => {
                let Some((cnt, bytes, files, summary)) = model::storage::preview_selected() else {
                    self.set_status("Scan storage and select at least one cleanup category first.".into(), false);
                    return;
                };
                let est = aether_shell_core::files::cleanup_scan::fmt_bytes(bytes);
                let ask = format!(
                    "Clean {cnt} selected categories (~{est} across {files} files)?\n\n{summary}\n\nPersonal documents, photos, and application configurations are never deleted. Files currently in use will be skipped safely."
                );
                let ask_w = crate::wide::to_wide_z(&ask);
                // SAFETY: our own window; text lives for the duration of MessageBoxW.
                let yes = unsafe {
                    MessageBoxW(
                        Some(self.h),
                        PCWSTR(ask_w.as_ptr()),
                        w!("Storage & Disk Cleanup"),
                        MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2,
                    )
                } == IDYES;
                if yes {
                    if model::storage::clean_confirmed_async() {
                        self.set_status("Cleaning selected temporary files\u{2026}".into(), true);
                    } else {
                        self.set_status("A storage scan or cleanup is already running.".into(), false);
                    }
                }
            }
            model::Act::RemoveCustomTerminal => {
                let custom = aether_shell_core::programs::terminal_shell::load_custom_terminals();
                if custom.is_empty() {
                    self.set_status("No custom terminals have been added yet.".into(), false);
                    return;
                }
                let Ok(menu) = (unsafe { CreatePopupMenu() }) else { return };
                for (i, t) in custom.iter().enumerate() {
                    let w = crate::wide::to_wide_z(&t.label);
                    let _ = unsafe { AppendMenuW(menu, MF_STRING, 1 + i, crate::wide::pcw(&w)) };
                }
                let mut pt = POINT::default();
                let _ = unsafe { GetCursorPos(&mut pt) };
                let cmd = unsafe {
                    TrackPopupMenu(menu, TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RETURNCMD, pt.x, pt.y, Some(0), self.h, None)
                };
                let _ = unsafe { DestroyMenu(menu) };
                if cmd.0 >= 1 {
                    if let Some(t) = custom.get((cmd.0 - 1) as usize) {
                        if aether_shell_core::programs::terminal_shell::remove_custom_terminal(&t.label) {
                            if aether_shell_core::programs::terminal_shell::selected_external_id().eq_ignore_ascii_case(&t.id) {
                                let _ = self.store.set("files", "ext_terminal", None);
                            }
                            self.changed(&format!("Removed custom terminal: {}", t.label));
                        }
                    }
                }
            }
            _ => {
                let now = self.store.get("shell", "accent").unwrap_or_default();
                if let Some(c) = model::pick_color(self.h, &now) {
                    if self.store.set("shell", "accent", Some(&c)) {
                        self.changed(&format!("Accent color: {c}"));
                    }
                }
            }
        }
    }

    /// Use, save, or open a theme, then show the list as it is now.
    fn theme(&mut self, a: model::Act) {
        self.shown = None;
        let r = match a {
            model::Act::ApplyTheme(i) if self.setting_up() => model::themes::use_whole(&self.store, i),
            model::Act::ApplyTheme(i) => model::apply_theme(&self.store, i),
            model::Act::SaveTheme => model::save_theme(&self.store),
            model::Act::ExportThemePreset => model::themes::export_current_preset(&self.store),
            model::Act::DuplicateThemePreset => model::themes::duplicate_preset_dialog(self.h),
            model::Act::DeleteThemePreset => model::themes::delete_preset_dialog(self.h),
            model::Act::RestorePrevTheme => model::themes::restore_previous_look(&self.store),
            model::Act::ResetThemeDefault => model::themes::reset_to_default_look(&self.store),
            _ => {
                match model::open_theme() {
                    Ok(None) => {}
                    Ok(Some((said, i))) => {
                        self.themes_opened();
                        self.rebuild(); // from the top: that is where it is seen
                        self.shown = Some(i);
                        self.set_status(said, true);
                    }
                    Err(s) => self.set_status(s, false),
                }
                return;
            }
        };
        match r {
            Ok(s) if s.is_empty() => {} // the file dialog was closed
            Ok(s) => self.changed(&s),
            Err(s) => self.set_status(s, false),
        }
        self.thumbs.forget(); // "Previous look" may have another picture now
        self.themes_opened();
        if let Some(pg) = self.pages.iter().position(|pg| pg.id == "addons") {
            self.pages[pg].items = model::addon_items();
        }
        self.rebuild();
        self.scroll = self.scroll.min(self.max_scroll());
        self.scroll_to = self.scroll;
        self.focus = self.focus.filter(|&f| f < self.entries.len());
    }

    /// The rows of the Themes page come from files.
    fn themes_opened(&mut self) {
        if let Some(p) = self.pages.iter().position(|p| p.id == "themes") {
            self.pages[p].items = model::theme_items();
        }
    }

    /// The list of apps came, or is sorted in another way.
    fn installed_changed(&mut self) {
        let Some(p) = self.pages.iter().position(|p| p.id == "installed") else { return };
        let items = model::installed_items();
        let same = items.len() == self.pages[p].items.len() && items.iter().zip(&self.pages[p].items).all(|(a, b)| a.title == b.title && a.desc == b.desc);
        self.pages[p].items = items;
        if !same && (self.page == p || self.searching()) {
            let at = self.scroll;
            self.rebuild();
            self.scroll = at.min(self.max_scroll());
            self.scroll_to = self.scroll;
        }
    }

    /// The Updates page was opened: look once, without a click.
    fn updates_opened(&mut self) {
        if matches!(self.pages[self.page].id, "installed" | "updates") && crate::updates::installed::list().is_none() {
            crate::updates::installed::look();
        }
        if self.pages[self.page].id == "update_history" {
            crate::updates::system::load_history();
            if let Some(p) = self.pages.iter().position(|p| p.id == "update_history") {
                self.pages[p].items = model::update_history_items();
            }
        }
        if self.pages[self.page].id == "updates" {
            use crate::updates::programs::check_apps;
            use crate::updates::kinds::Phase;
            use crate::updates::state::with;
            use crate::updates::system::check_windows;
            let (apps, win) = with(|s| (s.apps == Phase::Idle, s.win == Phase::Idle && s.win_result.is_none()));
            if apps {
                check_apps();
            }
            if win {
                check_windows();
            }
        }
    }

    /// Make sure the canvas matches the client size.
    fn ensure_canvas(&mut self) {
        let mut rc = RECT::default();
        // SAFETY: the window handle is valid while App lives.
        unsafe {
            let _ = GetClientRect(self.h, &mut rc);
        }
        let (w, h) = (rc.right.max(1), rc.bottom.max(1));
        let fits = self.cv.as_mut().is_some_and(|c| (c.w == w && c.h == h) || c.resize(w, h));
        if !fits {
            self.cv = None;
            self.cv = Canvas::new(self.h, w, h, self.scale);
        }
    }

    /// Client size in DIP.
    fn size(&self) -> (f32, f32) {
        let mut rc = RECT::default();
        // SAFETY: valid window handle.
        unsafe {
            let _ = GetClientRect(self.h, &mut rc);
        }
        (rc.right as f32 / self.scale, rc.bottom as f32 / self.scale)
    }

    fn view_h(&self) -> f32 {
        let bottom_bar = if self.setting_up() {
            STEPS_H
        } else if self.guide_open {
            132.0
        } else {
            0.0
        };
        (self.size().1 - self.top0() - 16.0 - bottom_bar).max(1.0)
    }

    fn at_home(&self) -> bool {
        self.pages[self.page].id == "home" && !self.searching()
    }

    /// Where the first entry begins when nothing is scrolled.
    fn top0(&self) -> f32 {
        if self.at_home() { 0.0 } else { CONTENT_TOP }
    }

    /// Someone can see the sky: Home, in front, not scrolled away.
    fn sky_seen(&self) -> bool {
        self.at_home() && self.active && self.scroll < HERO_H - TITLE_H && self.cv.is_some()
    }

    /// Start or stop looking after the sky, and let it go when Home is left.
    fn sky_clock(&mut self) {
        let home = self.at_home() && self.active;
        if !self.at_home() {
            self.hero = None;
        }
        self.sky_since = match self.sky_since {
            t @ Some(_) if home => t,
            _ => home.then(std::time::Instant::now),
        };
        if !home {
            (self.flies, self.sky_moving) = (false, false);
        }
        // SAFETY: timer owned by this window.
        unsafe {
            if home {
                let _ = SetTimer(Some(self.h), T_SKY, SKY_MS, None);
            } else {
                let _ = KillTimer(Some(self.h), T_SKY);
            }
        }
    }

    fn sky_check(&mut self) {
        // The cheap questions first: this is asked four times a second.
        self.flies = self.shell_ok
            && self.sky_seen()
            && aether_core::anim::is_enabled()
            && (self.sky_since.is_some_and(|t| t.elapsed() < SKY_FLIES) || self.mouse_in_sky())
            && scene::may_move();
    }

    /// True when the window is narrow (half-screen or smaller) so the sidebar collapses to an icon rail.
    fn narrow(&self) -> bool {
        self.size().0 < NAV_COMPACT_BELOW
    }

    /// Layout gutter reserved for the sidebar (`NAV_SLIM` when narrow, `NAV_W` when wide).
    fn rail_w(&self) -> f32 {
        if self.narrow() { NAV_SLIM } else { NAV_W }
    }

    /// Drawn sidebar width (`NAV_W` when wide or expanded overlay drawer, `NAV_SLIM` when collapsed).
    fn nav_w(&self) -> f32 {
        if self.narrow() && !self.nav_expanded { NAV_SLIM } else { NAV_W }
    }

    fn mouse_in_sky(&self) -> bool {
        let mut p = POINT::default();
        // SAFETY: a local variable and our own window.
        let there = unsafe { GetCursorPos(&mut p).is_ok() && WindowFromPoint(p) == self.h && windows::Win32::Graphics::Gdi::ScreenToClient(self.h, &mut p).as_bool() };
        there && p.x as f32 / self.scale > self.rail_w() && (p.y as f32 / self.scale) < HERO_H - self.scroll
    }

    /// Whether the next picture is wanted right away: `Some(true)` as fast as the screen, `Some(false)` for the sky alone.
    fn wants_picture(&self) -> Option<bool> {
        if self.cv.is_none() {
            None
        } else if self.running {
            Some(true)
        } else {
            (self.sky_moving || self.flies).then_some(false)
        }
    }

    /// The next picture of what moves.
    fn picture(&mut self) {
        let more = self.anim_step();
        self.paint();
        self.running = more || self.moving.get();
    }

    /// A value that glides to `to`; `rate` = how briskly. The first time it is there at once.
    fn ease(&self, key: Key, to: f32, rate: f32) -> f32 {
        self.ease_from(key, to, to, rate)
    }

    /// The same, coming from `start` the first time.
    fn ease_from(&self, key: Key, start: f32, to: f32, rate: f32) -> f32 {
        if !aether_core::anim::is_enabled() {
            return to;
        }
        let mut all = self.eased.borrow_mut();
        let v = all.entry(key).or_insert(start);
        *v = aether_core::anim::exp_smooth(*v, to, rate, self.dt.get());
        // Half a hundredth is less than anyone sees, also of a position on the screen.
        if (*v - to).abs() < 0.005 * to.abs().max(1.0).min(40.0) {
            *v = to;
        } else {
            self.moving.set(true);
        }
        *v
    }

    /// 0..1: how much something is lit by the pointer.
    fn heat(&self, h: Hit) -> f32 {
        let (a, b) = match h {
            Hit::Nav(i) => (i, 1),
            Hit::NavToggle => (0, 19),
            Hit::NavClose => (0, 20),
            Hit::CrumbOverflow => (0, 21),
            Hit::CrumbClose => (0, 22),
            Hit::Link(i) => (i, 2),
            Hit::Drop(e) => (e, 3),
            Hit::DropItem(o) => (o, 4),
            Hit::Slider(e, ..) => (e, 5),
            Hit::Opt(e, o) => (e, 100 + o),
            Hit::Search => (0, 6),
            Hit::Update => (0, 7),
            Hit::Studio => (0, 19),
            Hit::AppMgrOpt(c, o) => (c as usize, 2030 + o as usize),
            Hit::Reset => (0, 8),
            Hit::Step(n) => (n, 17),
            Hit::Help => (0, 18),
            Hit::Min => (0, 9),
            Hit::Max => (0, 10),
            Hit::Close => (0, 11),
            Hit::Bar => (0, 12),
            Hit::Status => (0, 13),
            Hit::Toast => (0, 14),
            Hit::Row(e) => (e, 15),
            Hit::DropClose => (0, 16),
            Hit::Near(e, id) => (e, 1000 + id),
            Hit::NumStep(e, dir) => (e, if dir < 0 { 2001 } else { 2002 }),
            Hit::NumEdit(e) => (e, 2003),
            Hit::NumReset(e) => (e, 2004),
            Hit::HotspotField(f) => (f as usize, 2010),
            Hit::HotspotEye => (0, 2011),
            Hit::StageScene(s) => (s as usize, 2020),
            Hit::HotspotBand(b) => (b as usize, 2012),
            Hit::HotspotSave => (0, 2013),
            Hit::HotspotRefresh => (0, 2014),
            Hit::GuidePrev => (0, 2015),
            Hit::GuideNext => (0, 2016),
            Hit::GuideClose => (0, 2017),
        };
        let on = match (h, self.hot) {
            (Hit::Slider(e, ..), Some(Hit::Slider(j, ..))) => e == j,
            (h, hot) => hot == Some(h),
        };
        self.ease((HOT, a, b), f32::from(on), 20.0)
    }

    /// Things start to move.
    fn kick_anim(&mut self) {
        if !aether_core::anim::is_enabled() {
            self.scroll = self.scroll_to;
            self.page_t0 = None;
            self.drop_t = None;
            redraw_soon(self.h);
            return;
        }
        self.running = true;
    }

    fn max_scroll(&self) -> f32 {
        (self.total_h + 40.0 - self.view_h()).max(0.0)
    }

    fn scroll_by(&mut self, d: f32) {
        self.drop = None;
        self.scroll_to = (self.scroll_to + d).clamp(0.0, self.max_scroll());
        self.kick_anim();
    }

    /// Scrolling and what comes in, one step on. Returns false when it has arrived.
    fn anim_step(&mut self) -> bool {
        let now = std::time::Instant::now();
        // After a pause the first step is a small one.
        let dt = self.anim_t.map_or(1.0, |p| now.duration_since(p).as_secs_f32());
        let dt = if dt > 0.12 { 0.008 } else { dt.clamp(0.001, 0.05) };
        self.anim_t = Some(now);
        let mut active = false;
        let d = self.scroll_to - self.scroll;
        if d.abs() < 0.25 {
            self.scroll = self.scroll_to;
        } else {
            self.scroll = aether_core::anim::exp_smooth(self.scroll, self.scroll_to, 14.0, dt);
            active = true;
        }
        for t in [&mut self.page_t0, &mut self.drop_t] {
            if t.is_some_and(|t0| now.duration_since(t0).as_secs_f32() * 1000.0 >= COME_IN_MS) {
                *t = None;
            }
            active |= t.is_some();
        }
        // The tick of a message is drawn while one watches.
        active |= self.toast_on && now.duration_since(self.toast_at).as_secs_f32() < 0.8;
        let flies = self.flies && self.sky_seen();
        self.sky_moving = self.hero.as_mut().is_some_and(|k| k.tick(flies, dt));
        active
    }

    fn set_page(&mut self, i: usize) {
        if i >= self.pages.len() {
            return;
        }
        let changed = i != self.page || self.searching();
        if i != self.page && self.pages[self.page].id == "notch_edit" {
            model::notch_editor::apply_edit(); // what was changed there stays; the next visit starts a new Undo
        }
        self.page = i;
        self.shown = None;
        match self.pages[i].id {
            "themes" => self.themes_opened(),
            "background" => self.background_opened(),
            "performance" => {
                aether_shell_core::programs::gamebar::refresh_async();
                model::perf_stats::refresh_async();
            }
            "notch_edit" => model::notch_editor::begin_edit(&self.store),
            "storage" => {
                model::storage::ensure_drives();
                if !model::storage::snapshot().scanned {
                    model::storage::scan_async();
                }
            }
            "network" | "net_wifi" | "net_wifi_known" | "net_ethernet" | "net_bluetooth" | "net_vpn" | "net_hotspot" | "net_proxy" => {
                model::net_info::refresh_async(true);
                aether_shell_core::quick::hotspot::hotspot_refresh();
                if let Some(pg) = self.pages.iter().position(|pg| pg.id == "net_wifi") {
                    self.pages[pg].items = model::wifi_page_items();
                }
                if let Some(pg) = self.pages.iter().position(|pg| pg.id == "net_wifi_known") {
                    self.pages[pg].items = model::wifi_known_items();
                }
            }
            "about" => {
                crate::about_info::refresh_async(false);
                model::net_info::refresh_async(false);
            }
            model::setup::PAGE => self.setup_opened(),
            _ => self.thumbs.forget(),
        }
        self.search.clear();
        self.caret_on = false;
        self.crumb_open = false;
        if changed {
            self.rebuild();
            self.hot = None;
            self.page_t0 = Some(std::time::Instant::now());
            self.kick_anim();
            self.sky_clock();
            self.updates_opened();
            self.near_opened();
        }
    }

    fn set_status(&mut self, s: String, ok: bool) {
        if s.is_empty() {
            return; // a dialog was closed: nothing happened
        }
        // A slider says the same thing with another number many times: the message stays and only its number changes.
        let same = self.toast_on && self.status_ok == ok && s.split(": ").next() == self.status.split(": ").next();
        self.status = s;
        self.status_ok = ok;
        self.toast_on = true;
        if !same {
            self.toast_at = std::time::Instant::now();
            self.eased.borrow_mut().retain(|k, _| k.0 != TOAST);
        }
        // SAFETY: timer owned by this window.
        unsafe {
            let _ = SetTimer(Some(self.h), T_STATUS, if ok { 3600 } else { 7000 }, None);
        }
        self.kick_anim();
    }

    /// Rebuild the active page while keeping the current scroll offset and focus when possible.
    fn rebuild_keep_scroll(&mut self) {
        let (scroll, focus) = (self.scroll, self.focus);
        self.rebuild();
        self.scroll = scroll.min(self.max_scroll());
        self.scroll_to = self.scroll;
        self.focus = focus.filter(|&f| f < self.entries.len());
    }

    /// Refresh gallery items, thumbnail cache, and desktop preview immediately after any background change.
    fn refresh_background(&mut self, forget_thumbs: bool) {
        self.store.clear_cache();
        self.wallpaper.invalidate();
        let next_gallery = model::gallery();
        let next_in_use = next_gallery.iter().position(|p| model::in_use(p));
        let next_videos = model::videos();
        let changed = next_gallery != self.gallery || next_in_use != self.in_use || next_videos != self.videos;
        self.videos = next_videos;
        self.look_for_videos();
        if forget_thumbs || changed {
            if forget_thumbs {
                self.thumbs.forget();
            }
            self.gallery = next_gallery;
            self.in_use = next_in_use;
            self.measure();
            self.scroll = self.scroll.min(self.max_scroll());
            self.scroll_to = self.scroll;
        }
    }

    /// After writing settings.ini: apply live locally and notify the shell and all open AetherRS apps.
    fn changed(&mut self, what: &str) {
        self.changed_from(None, what);
    }

    /// Like `changed()`, but also knows the owning page of the modified item (essential when
    /// editing a setting from Search while `self.page` still points to another page).
    fn changed_from(&mut self, source_page: Option<&str>, what: &str) {
        if let Some(ap) = self.store.get("shell", "animpreset") {
            aether_core::anim::set_preset_str(&ap);
        }
        let old_corners = aether_core::corners::part();
        aether_core::corners::set_str(&self.store.get("shell", "corners").unwrap_or_default());
        let corners_changed = aether_core::corners::part() != old_corners;
        crate::app_frame::publish_accent_choice(&self.store.get("shell", "accent").unwrap_or_default());
        let lang_changed = crate::lang::start();
        if lang_changed {
            crate::lang::title(self.h, "AetherRS");
            self.rebuild_keep_scroll();
        }
        let active_id = self.pages[self.page].id;
        let touch_installed = active_id == "installed" || source_page == Some("installed") || self.search_has_page("installed");
        let touch_bg = active_id == "background" || source_page == Some("background") || self.search_has_page("background");
        let touch_themes = active_id == "themes" || source_page == Some("themes") || self.search_has_page("themes");
        if touch_installed {
            self.installed_changed();
        }
        if touch_bg {
            self.refresh_background(false);
        }
        if touch_themes {
            self.themes_opened();
        }
        model::sync_apps_only_runtime(&self.store);
        self.shell_ok = model::notify_shell();
        let msg = if self.shell_ok || aether_shell_core::programs::apps::apps_only_mode() {
            crate::lang::tr(what).into_owned()
        } else {
            format!("{}. {}", crate::lang::tr(what), crate::lang::tr("Takes effect when AetherRS is running"))
        };
        self.set_status(msg, true);
        let dark = want_dark(&self.store);
        if dark != self.dark || corners_changed {
            self.dark = dark;
            self.pal = palette(dark);
            apply_frame(self.h, dark, &self.pal);
        }
        // Rows that only now do something come, others go.
        if self.arranged() != self.entries {
            self.rebuild_keep_scroll();
        }
    }

    /// Why a row is locked, e.g. "Only applies when Notch is on".
    fn req_reason(&self, it: &Item) -> String {
        let Some(r) = it.req else { return String::new() };
        let dep = self.pages.iter().flat_map(|p| p.items.iter()).find(|d| d.sec == r.sec && d.key == r.key);
        match dep {
            Some(d) => match &d.kind {
                Kind::Choice { opts, .. } => {
                    if let Some(not) = r.want.strip_prefix('!') {
                        let label = opts.iter().find(|(v, _)| *v == not).map_or(not, |(_, l)| *l);
                        return format!("Not used while {} is {}", d.title, label);
                    }
                    let label = opts.iter().find(|(v, _)| *v == r.want).map_or(r.want, |(_, l)| *l);
                    format!("Set {} to {} to use this", d.title, label)
                }
                _ => format!("Turn {} {} to use this", if r.want == "1" { "on" } else { "off" }, d.title),
            },
            None => "Not available".into(),
        }
    }

    /// Activate entry `e` (toggle flipped, action run). `opt` = the clicked choice option.
    fn activate(&mut self, e: usize, opt: Option<usize>) {
        let (p, i) = match self.entries.get(e) {
            Some(Entry::Row(p, i)) => (*p, *i),
            Some(Entry::Reset) => return self.reset(),
            Some(Entry::Steps) => return self.step_to(STEP_NEXT),
            _ => return,
        };
        if self.store.req_ok(self.item(p, i)) && !self.confirmed(e, p, i, opt) {
            return;
        }
        let target_page_id = self.pages[p].id;
        let was_on = self.switch_on(p, i);
        let mut bg_refresh: Option<bool> = None;
        // Ok(Some(text)) = saved; Ok(None) = unchanged; Err((text, ok)) = status only.
        let res: Result<Option<String>, (String, bool)> = {
            let it = self.item(p, i);
            let title = it.title;
            if !self.store.req_ok(it) {
                Err((self.req_reason(it), false))
            } else {
                match &it.kind {
                    Kind::Toggle { .. } | Kind::ListMember { .. } => {
                        let cur = self.store.toggle(it);
                        let on = match opt {
                            Some(100) => true,
                            Some(101) => false,
                            _ => !cur,
                        };
                        if on == cur {
                            Ok(None)
                        } else if self.store.set_toggle(it, on) {
                            match it.sec {
                                "apps" => aether_shell_core::programs::apps::sync(),
                                // Another list of names is needed.
                                "search" => crate::pcindex::build_aside(),
                                _ => {}
                            }
                            Ok(Some(format!("{title}: {}", if on { "on" } else { "off" })))
                        } else {
                            Err((format!("Could not write {}", self.store.ini.display()), false))
                        }
                    }
                    Kind::LiveToggle(sw) => {
                        let cur = model::live_switch_state(*sw);
                        let next = match opt {
                            Some(100) => true,
                            Some(101) => false,
                            _ => !cur,
                        };
                        if next == cur {
                            Ok(None)
                        } else {
                            let (msg, ok) = model::set_live_switch(*sw, next);
                            Err((msg, ok))
                        }
                    }
                    Kind::SmartModule(m) => {
                        let (cur_on, _) = model::module_state(&self.store, *m);
                        match opt {
                            Some(0 | 1) => {
                                let mode = model::ModuleMode::from_index(opt.unwrap_or(0));
                                Err((model::set_module_mode(&self.store, *m, mode), true))
                            }
                            Some(100) => {
                                if cur_on { Ok(None) } else { Err((model::set_module_enabled(&self.store, *m, true), true)) }
                            }
                            Some(101) => {
                                if !cur_on { Ok(None) } else { Err((model::set_module_enabled(&self.store, *m, false), true)) }
                            }
                            _ => Err((model::set_module_enabled(&self.store, *m, !cur_on), true)),
                        }
                    }
                    Kind::SmartPreset => {
                        let cur = model::smart_preset_state(&self.store);
                        let next = opt.unwrap_or((cur + 1) % MODE_CARDS.len());
                        Err((model::apply_smart_preset(&self.store, next), true))
                    }
                    Kind::Choice { opts, .. } => {
                        let cur = self.store.choice(it);
                        let next = opt.unwrap_or((cur + 1) % opts.len());
                        if next == cur {
                            Ok(None)
                        } else if self.store.set_choice(it, next) {
                            Ok(Some(format!("{title}: {}", opts[next].1)))
                        } else {
                            Err((format!("Could not write {}", self.store.ini.display()), false))
                        }
                    }
                    Kind::Place { .. } | Kind::Zone => return self.open_picker(e),
                    // Found by the search: the list itself is on its page.
                    Kind::Folders(_) | Kind::WifiList | Kind::BtList | Kind::VpnList | Kind::OutList | Kind::PrinterList | Kind::PrinterFoundList => return self.set_page(p),
                    Kind::Videos => {
                        let Some(file) = opt.and_then(|o| self.videos.get(o)).cloned() else { return };
                        let (said, ok) = (model::use_video(&file), file.is_file());
                        self.refresh_background(false);
                        self.shell_ok = model::shell_running();
                        if self.arranged() != self.entries {
                            self.rebuild_keep_scroll();
                        }
                        return self.set_status(said, ok);
                    }
                    Kind::Gallery => {
                        let Some(file) = opt.and_then(|o| self.gallery.get(o)).cloned() else { return };
                        let said = model::use_gallery_picture(&file);
                        let ok = file.is_file();
                        // The order stays while the page is open, so nothing jumps under the mouse.
                        self.wallpaper.invalidate();
                        if !ok {
                            self.refresh_background(true);
                        } else {
                            self.in_use = self.gallery.iter().position(|p| model::in_use(p));
                        }
                        self.shell_ok = model::shell_running();
                        if self.arranged() != self.entries {
                            self.rebuild_keep_scroll();
                        }
                        return self.set_status(said, ok);
                    }
                    Kind::LiveChoice { id, opts } => {
                        let id = *id;
                        let cur = model::live_choice_state(id);
                        let next = opt.unwrap_or((cur + 1) % opts.len());
                        let said = model::set_live_choice(id, next);
                        if matches!(
                            id,
                            model::LiveChoiceId::BackgroundType
                                | model::LiveChoiceId::WallpaperFit
                                | model::LiveChoiceId::SolidBgColor
                                | model::LiveChoiceId::SlideshowInterval
                        ) {
                            bg_refresh = Some(false);
                        }
                        let ok = !said.starts_with("Invalid ") && !said.starts_with("Could not ");
                        Err((if matches!(id, model::LiveChoiceId::Power(_)) { format!("{title}: {said}") } else { said }, ok))
                    }
                    Kind::Slider { min, max, unit, .. } => {
                        let cur = self.store.slider(it);
                        let next = opt.map(|v| v as i32).unwrap_or(cur).clamp(*min, *max);
                        if next == cur {
                            Ok(None)
                        } else if self.store.set_slider(it, next) {
                            Ok(Some(format!("{title}: {next}{unit}")))
                        } else {
                            Err((format!("Could not write {}", self.store.ini.display()), false))
                        }
                    }
                    Kind::Action(model::Act::OpenPage(id)) => {
                        let id = *id;
                        if let Some(p) = self.pages.iter().position(|p| p.id == id) {
                            self.set_page(p);
                        }
                        return;
                    }
                    Kind::Action(a @ (model::Act::ApplyTheme(_) | model::Act::SaveTheme | model::Act::OpenTheme | model::Act::ExportThemePreset | model::Act::DuplicateThemePreset | model::Act::DeleteThemePreset | model::Act::RestorePrevTheme | model::Act::ResetThemeDefault)) => return self.theme(*a),
                    Kind::Action(a @ (model::Act::KeyApp(_) | model::Act::RuleRemove(_) | model::Act::WindowsAppRemove(_) | model::Act::NeverSlowAdd | model::Act::NeverSlowRemove(_) | model::Act::AccentPick | model::Act::NotchAccent | model::Act::NotchColor | model::Act::Uninstall(_) | model::Act::AddPrinterScan | model::Act::AddPrinterIp | model::Act::TaskMgrIfeo | model::Act::ToggleWinWidgets | model::Act::PrinterVendorApps | model::Act::PickDefaultTerminal | model::Act::AddCustomTerminal | model::Act::RemoveCustomTerminal | model::Act::StorageClean | model::Act::StorageOverview(1) | model::Act::NotifSoundPick | model::Act::NotifSoundReset | model::Act::NotchEditEnter | model::Act::NotchEditApply | model::Act::NotchEditCancel | model::Act::NotchPageReorder | model::Act::NotchPageRename | model::Act::NotchPageAdd | model::Act::NotchPageRemove | model::Act::NotchResetDefault | model::Act::Parity("reset_dock_mag") | model::Act::DefaultAppsPick(_) | model::Act::DefaultAppsCustomExt | model::Act::UpdHistoryRefresh | model::Act::UpdHistoryItem(_) | model::Act::InstallAppWinget | model::Act::NetForgetWifi | model::Act::NetForgetProfile(_) | model::Act::EthEditIp | model::Act::EthEditDns | model::Act::HotspotConfig | model::Act::ProxySetScript | model::Act::ProxySetManual | model::Act::ProxySetBypass | model::Act::AboutRenamePc | model::Act::AboutCopy | model::Act::KeysReset | model::Act::AddonRemove(_) | model::Act::ConvertIconTheme | model::Act::StoreInstallCatalog(_) | model::Act::StoreInstallFile | model::Act::StoreUninstallPkg(_) | model::Act::StoreRollbackPkg(_) | model::Act::StoreReportPkg(_) | model::Act::RuleToggle(_) | model::Act::AddonSafeModeToggle | model::Act::AddonSandboxProbe)) => return self.own(*a),
                    Kind::Action(a @ (model::Act::GetApp(_) | model::Act::OldApps)) if opt != Some(CANCEL) => return self.get_app(*a),
                    Kind::Action(a @ (model::Act::SpaceGo(_) | model::Act::SpaceReady(_) | model::Act::SpaceNew | model::Act::SpaceName | model::Act::SpaceDelete | model::Act::SpaceApp | model::Act::SpaceAppRemove(_) | model::Act::SpaceOpens)) => return self.space(*a),
                    Kind::Action(model::Act::ShowGuide(i)) => {
                        if let Some(g) = aether_shell_core::guide::ALL.get(*i) {
                            aether_shell_core::guide::show(self.h, g.id);
                        }
                        return;
                    }
                    Kind::Keys => {
                        // The next keys pressed are the shortcut (`key`). A second click gives up.
                        self.recording = if self.recording == Some(e) { None } else { Some(e) };
                        return;
                    }
                    Kind::HotspotCard | Kind::AccountHero => Ok(None),
                    Kind::Action(a) => {
                        let act = if opt == Some(CANCEL) { cancel_of(*a).unwrap_or(*a) } else { *a };
                        let said = model::run_action(act);
                        if matches!(
                            act,
                            model::Act::ChooseWallpaper
                                | model::Act::ChooseSlideshowFolder
                                | model::Act::ChooseLiveVideo
                                | model::Act::NextBackground
                                | model::Act::NextVideo
                        ) {
                            bg_refresh = Some(true);
                        }
                        let ok = !said.starts_with("Could not ")
                            && !said.starts_with("Windows Security blocks")
                            && !said.contains("did not open")
                            && !said.starts_with("Windows could not ")
                            && !said.starts_with("Switch background to ")
                            && !said.starts_with("Turn on the AetherRS desktop");
                        Err((said, ok))
                    }
                }
            }
        };
        if let Some(forget_thumbs) = bg_refresh {
            self.refresh_background(forget_thumbs);
        }
        match res {
            Ok(Some(s)) => self.changed_from(Some(target_page_id), &s),
            Ok(None) => {}
            Err((s, ok)) => {
                self.store.clear_cache();
                if ok && bg_refresh.is_none() && (target_page_id == "background" || self.search_has_page("background")) {
                    self.refresh_background(false);
                }
                let dark = want_dark(&self.store);
                if dark != self.dark {
                    self.dark = dark;
                    self.pal = palette(dark);
                    apply_frame(self.h, dark, &self.pal);
                }
                self.shell_ok = model::shell_running();
                if matches!(self.item(p, i).kind, Kind::SmartPreset | Kind::SmartModule(ModuleId::Shell)) {
                    self.rebuild();
                } else if self.arranged() != self.entries {
                    self.rebuild_keep_scroll();
                }
                self.set_status(s, ok);
            }
        }
        if was_on.is_some() && self.switch_on(p, i) != was_on {
            self.kick_anim();
        }
    }

    /// State of the row's On/Off switch, if it has one.
    fn switch_on(&self, p: usize, i: usize) -> Option<bool> {
        let it = self.item(p, i);
        match &it.kind {
            Kind::Toggle { .. } | Kind::ListMember { .. } => Some(self.store.toggle(it)),
            Kind::LiveToggle(sw) => Some(model::live_switch_state(*sw)),
            Kind::SmartModule(m) => Some(model::module_state(&self.store, *m).0),
            _ => None,
        }
    }

    /// Turning AetherRS off, and actions that remove something, need a second click within 4 seconds.
    fn confirmed(&mut self, e: usize, p: usize, i: usize, opt: Option<usize>) -> bool {
        let (key, msg) = match &self.item(p, i).kind {
            Kind::Action(a) if needs_confirm(*a) => ((e, 0), "Click again to confirm"),
            Kind::SmartPreset => {
                let cur = model::smart_preset_state(&self.store);
                let next = opt.unwrap_or((cur + 1) % MODE_CARDS.len());
                if next != 3 || cur == 3 {
                    self.arm = None;
                    return true;
                }
                ((e, 3), "Click again to turn AetherRS off")
            }
            Kind::SmartModule(ModuleId::Shell) if !matches!(opt, Some(0 | 1 | 100)) && self.switch_on(p, i) == Some(true) => {
                ((e, 101), "Click again to turn the AetherRS desktop off")
            }
            _ => {
                self.arm = None;
                return true;
            }
        };
        if self.arm.take() == Some(key) {
            return true;
        }
        self.arm = Some(key);
        self.set_status(msg.into(), false);
        // SAFETY: timer owned by this window.
        unsafe {
            let _ = SetTimer(Some(self.h), T_ARM, 4000, None);
        }
        false
    }

    /// Open the search list of a place row; a second click closes it.
    fn open_picker(&mut self, e: usize) {
        let Some(Entry::Row(p, i)) = self.entries.get(e).cloned() else { return };
        let (def, off, zones) = match self.item(p, i).kind {
            Kind::Place { def, off } => (def, off, false),
            Kind::Zone => ("", false, true),
            _ => return,
        };
        if self.drop.is_some_and(|d| d.0 == e) {
            self.drop = None;
            self.picker = None;
            return;
        }
        let it = self.item(p, i);
        let now = self.store.get(it.sec, it.key).unwrap_or_else(|| def.to_string());
        let now = if zones { model::clock::zone_key() } else { now };
        let mut pk = Picker { q: String::new(), off, now, rows: Vec::new(), zones, all: if zones { None } else { aether_shell_core::places::Places::load() } };
        pk.fill();
        self.picker = Some(pk);
        self.drop = Some((e, 0));
        self.drop_t = Some(std::time::Instant::now());
        self.kick_anim();
    }

    /// `WM_WIFI`: other networks, or an attempt to join has ended.
    fn wifi_changed(&mut self) {
        use aether_shell_core::devices::wifi::Outcome::*;
        match aether_shell_core::devices::wifi::take_outcome() {
            Some(Connected(n)) => self.set_status(format!("Connected: {n}"), true),
            Some(WrongPassword(n)) => self.set_status(format!("Wrong password: {n}"), false),
            Some(Failed(n)) => self.set_status(format!("Could not connect: {n}"), false),
            None => {}
        }
        self.near_changed();
    }

    fn pick_place(&mut self, o: usize) {
        let zones = self.picker.as_ref().is_some_and(|p| p.zones);
        let Some((e, _)) = self.drop.take() else { return };
        let Some(value) = self.picker.take().and_then(|p| p.rows.into_iter().nth(o)).map(|r| r.value) else { return };
        if zones {
            let said = model::clock::set_zone(&value);
            return self.set_status(said, true);
        }
        let Some(Entry::Row(p, i)) = self.entries.get(e).cloned() else { return };
        let it = self.item(p, i);
        let title = it.title;
        if !self.store.set(it.sec, it.key, (!value.is_empty()).then_some(value.as_str())) {
            let msg = format!("Could not write {}", self.store.ini.display());
            self.set_status(msg, false);
            return;
        }
        self.changed(&format!("{title}: {}", place_label(&value)));
        if value == aether_shell_core::places::AUTO {
            // Look right away, so the row can show the place.
            let h = self.h.0 as isize;
            let _ = std::thread::Builder::new().name("locate".into()).spawn(move || {
                aether_shell_core::places::locate();
                redraw(HWND(h as *mut _));
            });
        }
    }

    fn picker_key(&mut self, vk: u16) -> bool {
        let Some((e, o)) = self.drop else { return false };
        let Some(pk) = &mut self.picker else { return false };
        let n = pk.rows.len();
        match VIRTUAL_KEY(vk) {
            VK_DOWN => self.drop = Some((e, (o + 1).min(n.saturating_sub(1)))),
            VK_UP => self.drop = Some((e, o.saturating_sub(1))),
            VK_RETURN if n > 0 => self.pick_place(o),
            VK_ESCAPE | VK_TAB => {
                self.drop = None;
                self.picker = None;
            }
            _ => {
                let old = pk.q.clone();
                let used = crate::text_edit::key(PLACE_BOX, &mut pk.q, vk, 60);
                if pk.q != old {
                    pk.fill();
                    self.drop = Some((e, 0));
                }
                return used;
            }
        }
        true
    }

    fn open_drop(&mut self, e: usize) {
        if matches!(self.entries.get(e), Some(Entry::Row(p, i)) if matches!(self.item(*p, *i).kind, Kind::Place { .. } | Kind::Zone)) {
            return self.open_picker(e);
        }
        self.picker = None;
        self.drop = match self.drop {
            Some((j, _)) if j == e => None,
            _ => self.drop_items(e).map(|(l, cur)| (e, cur.min(l.len() - 1))),
        };
        if self.drop.is_some() {
            self.drop_t = Some(std::time::Instant::now());
            self.kick_anim();
        }
    }

    fn pick_drop(&mut self, o: usize) {
        if self.picker.is_some() {
            return self.pick_place(o);
        }
        if let Some((e, _)) = self.drop.take() {
            self.activate(e, Some(o));
        }
    }

    /// Reset the page to defaults: the first click asks for confirmation, the second click (<= 4 s) runs it.
    fn reset(&mut self) {
        let pg = &self.pages[self.page];
        let title = pg.title;
        let custom = pg.items.iter().filter(|it| self.store.is_custom(it)).count();
        if custom == 0 {
            self.reset_armed = false;
            self.set_status(format!("{title} is already set to defaults"), true);
            return;
        }
        if !self.reset_armed {
            self.reset_armed = true;
            // SAFETY: timer owned by this window.
            unsafe {
                let _ = SetTimer(Some(self.h), T_ARM, 4000, None);
            }
            return;
        }
        self.reset_armed = false;
        let n = self.store.reset_page(&self.pages[self.page]);
        if self.pages[self.page].id == "apps" {
            aether_shell_core::programs::apps::sync();
        }
        self.changed(&format!("{title} was reset ({n} changed)"));
    }

    fn step_choice(&mut self, e: usize, delta: i32) {
        if self.entries.get(e) == Some(&Entry::Steps) {
            return self.step_to(if delta < 0 { STEP_BACK } else { STEP_NEXT });
        }
        let Some(Entry::Row(p, i)) = self.entries.get(e).cloned() else { return };
        match &self.item(p, i).kind {
            Kind::Choice { opts, .. } => {
                if opts.is_empty() { return; }
                let n = opts.len() as i32;
                let cur = self.store.choice(self.item(p, i)) as i32;
                let next = aether_core::clamp_i32_safe(cur + delta, 0, n - 1) as usize;
                self.activate(e, Some(next));
            }
            Kind::LiveChoice { id, opts } => {
                if opts.is_empty() { return; }
                let n = opts.len() as i32;
                let cur = model::live_choice_state(*id) as i32;
                let next = aether_core::clamp_i32_safe(cur + delta, 0, n - 1) as usize;
                self.activate(e, Some(next));
            }
            Kind::SmartModule(m) => {
                let (_, mode) = model::module_state(&self.store, *m);
                let next = aether_core::clamp_i32_safe(mode.as_index() as i32 + delta, 0, 1) as usize;
                self.activate(e, Some(next));
            }
            Kind::SmartPreset => {
                if MODE_CARDS.is_empty() { return; }
                let cur = model::smart_preset_state(&self.store) as i32;
                let next = aether_core::clamp_i32_safe(cur + delta, 0, (MODE_CARDS.len() - 1) as i32) as usize;
                self.activate(e, Some(next));
            }
            Kind::Slider { min, max, .. } => {
                let cur = self.store.slider(self.item(p, i));
                let next = aether_core::clamp_i32_safe(cur + delta * 5, *min, *max) as usize;
                self.activate(e, Some(next));
            }
            _ => {}
        }
    }

    fn focusable(&self, e: usize) -> bool {
        matches!(self.entries.get(e), Some(Entry::Row(..) | Entry::Reset | Entry::Steps))
    }

    /// Toggle search caret focus and run `T_CARET` only while the search box is actually active.
    fn set_caret(&mut self, on: bool) {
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
    fn move_focus(&mut self, down: bool) {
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

    /// Scroll so entry `e` is visible.
    fn reveal(&mut self, e: usize) {
        let top = self.tops[e];
        let bottom = top + self.heights[e];
        let vh = self.view_h();
        let mut s = self.scroll_to;
        if top < s {
            s = (top - HEAD_H).max(0.0);
        } else if bottom > s + vh {
            s = bottom - vh + 8.0;
        }
        self.scroll_by(s - self.scroll_to);
    }

    fn type_char(&mut self, unit: u16) {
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

    /// The pages in the sidebar, and the one of them that is open or holds the open page.
    /// In `Apps only` mode, desktop-shell-only hubs/pages stay hidden while Personalization, Apps, and Files stay accessible.
    fn nav(&self) -> (Vec<usize>, usize) {
        let apps_only = model::smart_preset_state(&self.store) == 2;
        let hide_in_apps_only = |id: &str| matches!(id, "dock" | "notch" | "notch_edit" | "widgets");
        let all: Vec<usize> = (0..self.pages.len())
            .filter(|i| model::hub_of(self.pages[*i].id).is_none() && !(apps_only && hide_in_apps_only(self.pages[*i].id)))
            .collect();
        let here = model::sidebar_root(self.pages[self.page].id);
        let at = all.iter().position(|i| self.pages[*i].id == here).unwrap_or(0);
        (all, at)
    }

    /// Full ancestor page-index chain from top-level sidebar category down to current page (Part H1).
    fn breadcrumb_chain(&self) -> Vec<usize> {
        if self.searching() {
            return Vec::new();
        }
        let mut chain = vec![self.page];
        let mut cur = self.pages[self.page].id;
        for _ in 0..6 {
            let Some(parent) = model::hub_of(cur) else { break };
            if let Some(pi) = self.pages.iter().position(|p| p.id == parent) {
                chain.push(pi);
                cur = parent;
            } else {
                break;
            }
        }
        chain.reverse();
        chain
    }

    /// The page this one was opened from.
    fn up(&self) -> Option<usize> {
        let hub = model::hub_of(self.pages[self.page].id).filter(|_| !self.searching())?;
        self.pages.iter().position(|p| p.id == hub)
    }

    /// F1, or the question mark beside the title: toggle the docked bottom Guide panel.
    fn help(&mut self) {
        self.guide_open = !self.guide_open;
        if self.guide_open {
            self.guide_step = 0;
            if let Some(e) = self.guide_target_entry() {
                self.reveal(e);
            }
        }
        self.kick_anim();
    }

    /// Guide steps built from the real controls on the active Settings page so highlights always match live controls.
    fn guide_steps(&self) -> Vec<(usize, String, String)> {
        let mut steps = Vec::new();
        for (idx, ent) in self.entries.iter().enumerate() {
            let Entry::Row(p, i) = *ent else { continue };
            let it = self.item(p, i);
            let title = crate::lang::tr(it.title).into_owned();
            let desc = {
                let d = self.row_desc(it);
                let t = d.trim();
                if t.is_empty() {
                    format!("Use this control to configure {title} directly from Settings.")
                } else if t.ends_with('.') || t.ends_with('!') || t.ends_with('?') {
                    t.to_string()
                } else {
                    format!("{t}.")
                }
            };
            let action_hint = match &it.kind {
                Kind::Toggle { .. } | Kind::LiveToggle(_) | Kind::ListMember { .. } => "Toggle the switch on or off to apply immediately.",
                Kind::Slider { min, max, unit, .. } => {
                    steps.push((
                        idx,
                        title,
                        format!("{desc} Use − / +, click the number to type directly ({min}–{max}{unit}), or drag the slider."),
                    ));
                    continue;
                }
                Kind::Choice { .. } | Kind::LiveChoice { .. } => "Choose an option from the selector to switch modes immediately.",
                Kind::HotspotCard => "Scan the QR code on the left, or edit Network name, Password, and Band on the right then click Save changes.",
                Kind::AccountHero => "Displays your active Windows user identity, computer name, and privilege level.",
                _ => "Click this row to open or run the corresponding action.",
            };
            steps.push((idx, title, format!("{desc} {action_hint}")));
            if steps.len() >= 8 {
                break;
            }
        }
        if steps.is_empty() {
            let pg = &self.pages[self.page];
            steps.push((usize::MAX, crate::lang::tr(pg.title).into_owned(), crate::lang::tr(pg.subtitle).into_owned()));
        }
        steps
    }

    fn guide_target_entry(&self) -> Option<usize> {
        if !self.guide_open {
            return None;
        }
        let steps = self.guide_steps();
        let idx = self.guide_step.min(steps.len().saturating_sub(1));
        let e = steps[idx].0;
        (e != usize::MAX && e < self.entries.len()).then_some(e)
    }

    fn commit_num_edit(&mut self) {
        let Some((e, raw)) = self.num_edit.take() else { return };
        let Some(&Entry::Row(p, i)) = self.entries.get(e) else { return };
        let Kind::Slider { min, max, unit, .. } = self.item(p, i).kind else { return };
        let title = self.item(p, i).title;
        match raw.trim().parse::<i32>() {
            Ok(v) => {
                let clamped = v.clamp(min, max);
                self.activate(e, Some(clamped as usize));
                if clamped != v {
                    self.set_status(format!("{title} clamped to valid range ({min}–{max}{unit}): {clamped}{unit}"), true);
                }
            }
            Err(_) => {
                self.set_status(format!("Invalid number for {title} (expected {min}–{max}{unit})"), false);
            }
        }
    }

    fn sync_hotspot_draft(&mut self) {
        let h = aether_shell_core::quick::hotspot::hotspot();
        let key = (h.name.clone(), h.password.clone(), h.band);
        if !self.hs_dirty || self.hs_synced != key {
            if !self.hs_dirty {
                self.hs_ssid = h.name;
                self.hs_pass = h.password;
                self.hs_band = h.band;
            }
            self.hs_synced = key;
        }
    }

    fn save_hotspot_draft(&mut self) {
        let ssid = self.hs_ssid.trim().to_string();
        let pass = self.hs_pass.clone();
        if ssid.is_empty() || ssid.len() > 32 {
            self.set_status("Network name (SSID) must be 1 to 32 characters.".into(), false);
            return;
        }
        if !(8..=63).contains(&pass.chars().count()) {
            self.set_status("Hotspot password must be 8 to 63 characters.".into(), false);
            return;
        }
        self.hs_dirty = false;
        self.hs_field = 0;
        aether_shell_core::quick::hotspot::hotspot_configure(ssid, pass, Some(self.hs_band));
        self.set_status("Saving Mobile Hotspot configuration\u{2026}".into(), true);
    }

    /// Space goes to the search box or inline text fields while typing.
    fn space_types(&self) -> bool {
        self.hs_field != 0 || self.num_edit.is_some() || (self.caret_on && self.searching()) || self.near_types() || (self.drop.is_some() && self.picker.is_some())
    }

    fn key(&mut self, vk: u16) -> bool {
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

    fn hit(&self, x: f32, y: f32) -> Option<Hit> {
        // Choice options are registered after their row, so search from the end.
        self.hits.borrow().iter().rev().find(|(_, r)| inside(r, x, y)).map(|(h, _)| *h)
    }

    fn click(&mut self, x: f32, y: f32) {
        self.kb_focus = false;
        let h = self.hit(x, y);
        if h != Some(Hit::Search) {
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
    fn drag_to(&mut self, y: f32) {
        let (Some(grab), (base, way)) = (self.drag_bar, self.bar_at.get()) else { return };
        self.scroll = ((y - grab - base) / way.max(1.0)).clamp(0.0, 1.0) * self.max_scroll();
        self.scroll_to = self.scroll;
    }

    fn preview_slider_x(&mut self, e: usize, l: f32, r: f32, x: f32) {
        let Some(&Entry::Row(p, i)) = self.entries.get(e) else { return };
        let Kind::Slider { min, max, .. } = self.item(p, i).kind else { return };
        let t = ((x - l) / (r - l).max(1.0)).clamp(0.0, 1.0);
        let val = (min as f32 + t * (max - min) as f32).round() as i32;
        self.drag_val = Some((e, val.clamp(min, max)));
    }

    fn commit_slider_drag(&mut self) {
        if let Some((e, val)) = self.drag_val.take() {
            self.activate(e, Some(val as usize));
        }
    }

    fn wheel_slider(&mut self, e: usize, dir: i32, shift: bool) -> bool {
        let Some(&Entry::Row(p, i)) = self.entries.get(e) else { return false };
        let Kind::Slider { min, max, .. } = self.item(p, i).kind else { return false };
        let cur = self.store.slider(self.item(p, i));
        let span = (max - min).max(1);
        let step = if shift {
            if span >= 80 { 10 } else { 5 }
        } else if span >= 80 {
            5
        } else {
            1
        };
        let next = (cur + dir * step).clamp(min, max);
        if next != cur {
            self.activate(e, Some(next as usize));
        }
        true
    }

    /// Hand cursor only over clickable elements.
    fn hot_clickable(&self) -> bool {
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

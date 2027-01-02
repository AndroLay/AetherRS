//! The card of the mobile hotspot: name, password, and the switch.

use super::*;

impl App {
    pub(super) fn draw_hotspot_card(&self, e: usize, x0: f32, x1: f32, y: f32) {
        let p = self.pal;
        let rh = self.heights[e];
        let card_r = rf(x0, y, x1, y + rh);
        if self.guide_target_entry() == Some(e) {
            self.stroke(rf(card_r.left + 2.0, card_r.top + 2.0, card_r.right - 2.0, card_r.bottom - 2.0), 12.0, p.accent, 2.0);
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
        if ssid_hot {
            let end = if ssid_val.is_empty() { 0.0 } else { self.text_w(ssid_val, &self.fonts.body) };
            let x = (ssid_r.left + 10.0 + end).min(ssid_r.right - 10.0);
            aether_core::ime::here(x * self.scale, (ssid_r.top + 4.0) * self.scale, (ssid_r.bottom - 4.0) * self.scale);
        }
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
            let bw = (self.text_w(blbl, &self.fonts.pill) + 22.0).max(56.0);
            let br = rf(bx, ry + 2.0, bx + bw, ry + 30.0);
            let sel = band_val == bid;
            let hk = self.heat(Hit::HotspotBand(bid));
            if sel {
                self.glow(br, 7.0, 1.0);
                self.stroke(rf(br.left + 0.5, br.top + 0.5, br.right - 0.5, br.bottom - 0.5), 6.5, alpha(p.on_accent, 0.22), 1.0);
            } else {
                self.fill(br, 7.0, mix(p.btn, p.btn_hot, hk));
                self.stroke(rf(br.left + 0.5, br.top + 0.5, br.right - 0.5, br.bottom - 0.5), 6.5, mix(p.line, alpha(p.accent, 0.45), hk), 1.0);
            }
            self.text(blbl, if sel { &self.fonts.pill } else { &self.fonts.center }, br, if sel { p.on_accent } else { p.text });
            self.push_hit(Hit::HotspotBand(bid), br);
            bx += bw + 6.0;
        }

        let save_w = 112.0;
        let ref_w = 78.0;
        let save_r = rf(rx1 - save_w, ry + 2.0, rx1, ry + 30.0);
        let ref_r = rf(save_r.left - ref_w - 6.0, ry + 2.0, save_r.left - 6.0, ry + 30.0);
        let rk = self.heat(Hit::HotspotRefresh);
        self.fill(ref_r, 7.0, mix(p.btn, p.btn_hot, rk));
        self.stroke(rf(ref_r.left + 0.5, ref_r.top + 0.5, ref_r.right - 0.5, ref_r.bottom - 0.5), 6.5, mix(p.line, alpha(p.accent, 0.45), rk), 1.0);
        self.text("Refresh", &self.fonts.center, ref_r, p.text);
        self.push_hit(Hit::HotspotRefresh, ref_r);

        let sk = self.heat(Hit::HotspotSave);
        self.glow(save_r, 8.0, 1.0);
        self.fill(save_r, 8.0, D2D1_COLOR_F { a: 0.12 * sk, ..p.on_accent });
        self.stroke(rf(save_r.left + 0.5, save_r.top + 0.5, save_r.right - 0.5, save_r.bottom - 0.5), 7.5, alpha(p.on_accent, 0.22), 1.0);
        self.text("Save changes", &self.fonts.pill, save_r, p.on_accent);
        self.push_hit(Hit::HotspotSave, save_r);
    }

    pub(super) fn sync_hotspot_draft(&mut self) {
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

    pub(super) fn save_hotspot_draft(&mut self) {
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
}

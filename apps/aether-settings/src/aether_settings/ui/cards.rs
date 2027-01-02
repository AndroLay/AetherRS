//! Large cards: the account, the first page, the list of installed programs.

use super::*;

impl App {
    /// Inline Mobile Hotspot card: local Wi-Fi QR (~25% left) + inline editable SSID, Password, Band & Save (~75% right).
    /// Windows 11-style Account Profile Hero Card inside `Accounts > Your info`.
    pub(super) fn draw_account_hero(&self, e: usize, x0: f32, x1: f32, y: f32) {
        let p = self.pal;
        let rh = self.heights[e];
        let card_r = rf(x0, y, x1, y + rh);
        if self.guide_target_entry() == Some(e) {
            self.stroke(rf(card_r.left + 2.0, card_r.top + 2.0, card_r.right - 2.0, card_r.bottom - 2.0), 12.0, p.accent, 2.0);
        }

        let acc = model::win_parity::query_account();
        let initial: String = acc
            .username
            .chars()
            .find(|c| c.is_alphanumeric())
            .map(|c| c.to_uppercase().to_string())
            .unwrap_or_else(|| "U".into());

        // Circular Obsidian avatar on the left
        let av_s = 68.0;
        let av_l = card_r.left + 20.0;
        let av_t = card_r.top + (card_r.bottom - card_r.top - av_s) * 0.5;
        let av_r = rf(av_l, av_t, av_l + av_s, av_t + av_s);
        self.glow(av_r, av_s * 0.5, 1.0);
        self.stroke(rf(av_l + 0.5, av_t + 0.5, av_l + av_s - 0.5, av_t + av_s - 0.5), av_s * 0.5 - 0.5, alpha(p.on_accent, 0.28), 1.5);
        let iw = self.text_w(&initial, &self.fonts.title);
        let ix = av_l + ((av_s - iw) * 0.5).max(0.0);
        self.text(&initial, &self.fonts.title, rf(ix, av_t, av_l + av_s, av_t + av_s), p.on_accent);

        // Identity details on the right
        let tx = av_l + av_s + 20.0;
        let tr = card_r.right - 20.0;
        self.text(&acc.username, &self.fonts.title, rf(tx, card_r.top + 16.0, tr, card_r.top + 48.0), p.text);
        let sub = format!("{} \\ {}  \u{00B7}  Local account", acc.computer, acc.username);
        self.text(&sub, &self.fonts.small, rf(tx, card_r.top + 48.0, tr, card_r.top + 68.0), p.sub);

        // Privilege badge pill (Administrator vs Standard user)
        let (role_lbl, role_col) = if acc.is_admin {
            ("Administrator", p.ok)
        } else {
            ("Standard user", p.accent)
        };
        let bw = self.text_w(role_lbl, &self.fonts.center) + 22.0;
        let br = rf(tx, card_r.top + 74.0, tx + bw, card_r.top + 96.0);
        self.fill(br, 11.0, alpha(role_col, if self.dark { 0.16 } else { 0.12 }));
        self.stroke(rf(br.left + 0.5, br.top + 0.5, br.right - 0.5, br.bottom - 0.5), 10.5, alpha(role_col, 0.35), 1.0);
        self.text(role_lbl, &self.fonts.center, br, role_col);
    }

    /// Rows that sit on a shared card (everything except the mode cards on Home).
    pub(super) fn on_card(&self, e: usize) -> bool {
        match self.entries.get(e) {
            Some(Entry::AppTableHead) => true,
            Some(Entry::Row(p, i)) => !matches!(self.item(*p, *i).kind, Kind::SmartPreset),
            _ => false,
        }
    }

    /// Home: a greeting and how AetherRS is doing, on the sky.
    pub(super) fn draw_hero(&self, x0: f32, x1: f32, y: f32) {
        let p = self.pal;
        // SAFETY: only reads the clock.
        let hour = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() }.wHour;
        let hello = aether_core::local_time::greeting(hour);
        let (first, second) = match (self.shell_ok, model::smart_preset_state(&self.store)) {
            (false, 2) => (
                "AetherRS apps are active on the Windows desktop",
                if aether_shell_core::takeover::apps_triggers::is_running() {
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
    pub(super) fn draw_app_mgr_bar(&self, x0: f32, x1: f32, y: f32) {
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
        self.glow(br, 9.0, 1.0);
        self.fill(br, 9.0, D2D1_COLOR_F { a: 0.12 * k, ..p.on_accent });
        self.stroke(rf(br.left + 0.5, br.top + 0.5, br.right - 0.5, br.bottom - 0.5), 8.5, alpha(p.on_accent, 0.22), 1.0);
        self.text("+ Install (WinGet)", &self.fonts.pill, br, p.on_accent);
        self.push_hit(hit, br);
    }

    /// Column header bar inside the Installed applications table card.
    pub(super) fn draw_app_table_head(&self, x0: f32, x1: f32, y: f32) {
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

    pub(super) fn installed_cols(x0: f32, x1: f32) -> ((f32, f32), (f32, f32), (f32, f32), (f32, f32), (f32, f32), (f32, f32)) {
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
    pub(super) fn draw_installed_table_row(&self, e: usize, p_idx: usize, i_idx: usize, x0: f32, x1: f32, y: f32) {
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
        self.stroke(rf(br.left + 0.5, br.top + 0.5, br.right - 0.5, br.bottom - 0.5), 7.5, mix(p.line, alpha(p.accent, 0.45), warm), 1.0);
        self.text("Uninstall", &self.fonts.pill, br, p.text);
    }
}

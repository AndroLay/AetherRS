//! Small pictures of how the desktop will look.

use super::*;

impl App {
    pub(super) fn val(&self, key: &str, def: &str) -> String {
        self.val_in("shell", key, def)
    }

    /// A setting as the small desktop shows it: from the theme that is looked at, or as it is.
    pub(super) fn val_in(&self, sec: &str, key: &str, def: &str) -> String {
        if let Some(v) = self.over.borrow().as_ref().and_then(|t| t.value(&self.store, sec, key).map(|v| v.unwrap_or(def).to_string())) {
            return v;
        }
        self.store.get(sec, key).map(|v| v.trim().to_string()).filter(|v| !v.is_empty()).unwrap_or_else(|| def.to_string())
    }

    /// Theme under the mouse or the keyboard on this page, or the one that was opened.
    pub(super) fn looked_at(&self) -> Option<usize> {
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
    pub(super) fn draw_look(&self, i: usize, x: f32, y: f32) {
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
    pub(super) fn draw_look_name(&self, i: usize, r: D2D_RECT_F) {
        let Some(look) = model::look(i) else { return };
        let w = self.text_w(&look.name, &self.fonts.pill).min(260.0) + 44.0;
        let q = rf(r.right - w - 12.0, r.top + 8.0, r.right - 12.0, r.top + 32.0);
        self.fill(q, 12.0, D2D1_COLOR_F { r: 0.05, g: 0.05, b: 0.09, a: 0.78 });
        let c = rgb(243, 244, 250);
        self.text("\u{E7B3}", &self.fonts.icon_s, rf(q.left + 6.0, q.top, q.left + 30.0, q.bottom), c);
        self.text(&look.name, &self.fonts.pill, rf(q.left + 28.0, q.top, q.right - 8.0, q.bottom), c);
    }

    /// The desktop as it looks with these settings: background, taskbar, notch, widgets, and a window in the theme.
    pub(super) fn draw_stage(&self, r: D2D_RECT_F, clip: D2D_RECT_F) {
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
            let aside = if self.bar_stands() == 1 { 52.0 } else { 0.0 };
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
        if matches!(page, "themes" | "notch" | "notch_edit") {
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
        let stands = self.bar_stands();
        if stands != 0 {
            // At the side: everything in one column. With an upper bar, the clock is there.
            let whole = r;
            let mut r = r;
            if split {
                r.top += high;
                self.fill(rf(r.left, whole.top, r.right, r.top), 0.0, bar);
                if clock {
                    self.text(&time, &self.fonts.pill, rf(r.right - last - 16.0, whole.top, r.right - 16.0, r.top), on_bar);
                }
            }
            let clock = clock && !split;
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
            let r = whole;
            self.stroke(rf(r.left + 0.5, r.top + 0.5, r.right - 0.5, r.bottom - 0.5), 13.5, p.line, 1.0);
            return;
        }
        let (top, cy) = (bottom - high, bottom - high * 0.5);
        // Live interactive Dock Magnification computation for the preview Dock (Zero config writes).
        let zm = self.val("barzoom", "1").parse::<i32>().unwrap_or(1).clamp(0, 2);
        let num = |key: &str, usual: f32, low: f32, high: f32| self.val(key, "").parse::<f32>().unwrap_or(usual).clamp(low, high);
        let zm_max = num("barzoom_max", 160.0, 110.0, 200.0);
        let zm_lift = num("barzoom_lift", 0.0, 0.0, 24.0);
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
                    // The same rules as on the real dock.
                    use aether_schema::dock_wave::{Cell, Spread, Wave};
                    let wave = Wave {
                        peak: (zm_max - 100.0) / 100.0,
                        reach: num("barzoom_radius", 26.0, 15.0, 40.0) / 10.0,
                        curve: num("barzoom_curve", 0.0, 0.0, 2.0) as i32,
                        beside: num("barzoom_neighbor", 100.0, 20.0, 100.0) / 100.0,
                    };
                    let cells = (0..5).map(|i| Cell { at: base_x_apps + step * i as f32, len: step, grows: true }).collect();
                    for (i, g) in Spread::new(cells, px, step, &wave).grown().enumerate() {
                        mag_scales[i] = 1.0 + g.by;
                        if zm_dyn {
                            mag_extra_w += step * g.by;
                            mag_shifts[i] = g.at + g.len * 0.5 - (base_x_apps + step * (i as f32 + 0.5));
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
                let on_stage_accent = if accent.r * 0.299 + accent.g * 0.587 + accent.b * 0.114 > 0.58 {
                    rgb(18, 18, 28)
                } else {
                    rgb(255, 255, 255)
                };
                let fg = if active { on_stage_accent } else { ink };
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

    /// Does the taskbar (or the dock below an upper bar) stand at the left (1) or right (2) side?
    pub(super) fn bar_stands(&self) -> i32 {
        let split = self.val("mode", "1") == "3";
        match (split, self.val(if split { "dockside" } else { "barpos" }, "0").as_str()) {
            (true, "1") | (false, "2") => 1,
            (true, "2") | (false, "3") => 2,
            _ => 0,
        }
    }

    /// A notification and the volume on the small desktop, where the settings put them outside the notch.
    pub(super) fn draw_pops(&self, r: D2D_RECT_F, ui: D2D1_COLOR_F, ink: D2D1_COLOR_F, accent: D2D1_COLOR_F, push: f32) {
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
        let side = self.bar_stands();
        // The room between the taskbars.
        let low = if side != 0 || on("barpos", "0") && self.val("mode", "1") != "3" { 10.0 } else { 58.0 };
        let (top, bottom) = (r.top + push + 10.0, r.bottom - low);
        if on("notchnotif", "1") && (on("notifstyle", "0") || !notch) {
            let at = self.val("notifpos", "0");
            let (w, h) = (136.0, 36.0);
            let l = if matches!(at.as_str(), "2" | "3") { r.left + 14.0 + if side == 1 { 46.0 } else { 0.0 } } else { r.right - 14.0 - w - if side == 2 { 46.0 } else { 0.0 } };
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
                let (l, m) = (r.right - 40.0 - if side == 2 { 46.0 } else { 0.0 }, (top + bottom) * 0.5 - 14.0);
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

    /// The backgrounds to choose from; the one in use has a frame.
    pub(super) fn draw_gallery(&self, e: usize, kind: &Kind, x0: f32, x1: f32, y: f32) {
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
            let gone = films && self.videos_gone.contains(file);
            if gone {
                self.fill(r, 9.0, alpha(p.field, 0.78));
                let mid = (r.left + r.right) * 0.5;
                self.text("\u{E7BA}", &self.fonts.icon, rf(mid - 14.0, r.top + 6.0, mid + 14.0, r.bottom - 36.0), p.bad);
            }
            if films {
                // Which video this is: its name, and how long and large it is.
                let c = rgb(243, 244, 250);
                self.fill(rf(r.left, r.bottom - 36.0, r.right, r.bottom), 9.0, D2D1_COLOR_F { r: 0.05, g: 0.05, b: 0.09, a: 0.72 });
                let _own = crate::lang::raw();
                let name = file.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                self.text(&name, &self.fonts.small, rf(r.left + 8.0, r.bottom - 35.0, r.right - 6.0, r.bottom - 19.0), c);
                drop(_own);
                self.text(if gone { "File not found" } else { small.as_ref().map_or("", |s| &s.note) }, &self.fonts.small, rf(r.left + 8.0, r.bottom - 19.0, r.right - 6.0, r.bottom - 2.0), alpha(c, 0.75));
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

    /// Previews under the row text.
    pub(super) fn draw_tiles(&self, e: usize, it: &Item, x0: f32, x1: f32, y: f32, enabled: bool) {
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
    pub(super) fn switch_preview(&self, v: &str, r: D2D_RECT_F) {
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
    pub(super) fn mode_picture(&self, o: usize, r: D2D_RECT_F) {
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
    pub(super) fn draw_mode_cards(&self, e: usize, x0: f32, x1: f32, y: f32) {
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
}

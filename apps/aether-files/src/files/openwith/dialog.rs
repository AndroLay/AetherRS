// ============================================================================
// Windows 11-style "Open with" dialog ("Always" / "Just once")
// ============================================================================

const DLG_CLASS: &str = "AetherRSOpenWithDlg";
const FOOTER_H: f32 = 72.0;
/// Icon sizes in DIPs: the file icon beside the file name, and the app icons in the list.
const FILE_ICON_DIP: f32 = 16.0;
const APP_ICON_DIP: f32 = 24.0;

struct RowEntry {
    /// None = section header or link row; Some(idx) = index into `apps`.
    app_idx: Option<usize>,
    label: String,
    /// Link rows: 2 = Choose an app on your PC, 5 = Browse apps in the Microsoft Store,
    /// 6 = Clear the search filter, 7 = Choose the file to open (Windows passed no file).
    action: i32,
}

struct DlgState {
    hwnd: HWND,
    owner: HWND,
    file_path: PathBuf,
    /// False when Windows started Open With without saying which file it is for.
    has_file: bool,
    file_name: String,
    ext_label: String,
    file_icon: Option<HICON>,
    apps: Vec<AssocApp>,
    default_idx: Option<usize>,
    icons: Vec<Option<HICON>>,
    data_obj: Option<IDataObject>,
    filter: String,
    rows: Vec<RowEntry>,
    selected: Option<usize>,
    hover_row: Option<usize>,
    hover_btn: i32, // 0=none, 1=caption close, 3=always, 4=once, 5=store, 6=clear search, 8=footer close
    hover_sb: bool,
    drag_sb: Option<(f32, f32)>, // (start_y_dip, start_scroll)
    scroll: f32,
    dark: bool,
    accent: Color,
    scale: f32,
    w_dip: f32,
    h_dip: f32,
    done: bool,
    tracking: bool,
}

impl Drop for DlgState {
    fn drop(&mut self) {
        if let Some(h) = self.file_icon.take() {
            let _ = unsafe { DestroyIcon(h) };
        }
        for h in self.icons.drain(..).flatten() {
            let _ = unsafe { DestroyIcon(h) };
        }
    }
}

thread_local! {
    static ACTIVE_DLG: RefCell<Option<Box<DlgState>>> = const { RefCell::new(None) };
}

fn c_rgba(r: u8, g: u8, b: u8, a: f32) -> Color {
    Color { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a }
}

fn accent_color() -> Color {
    let (r, g, b) = crate::app_frame::adaptive_accent(crate::app_frame::want_dark());
    c_rgba(r, g, b, 1.0)
}

fn icon_px(dip: f32, scale: f32) -> i32 {
    (dip * scale).round() as i32
}

/// File name and ".ext" label shown in the dialog header.
fn file_labels(path: &Path) -> (String, String) {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("File").to_string();
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .filter(|e| !e.is_empty())
        .map(|e| format!(".{e}"))
        .unwrap_or_default();
    (name, ext)
}

/// Handler list for `path`, the matching list icons, and the index of the current default app.
fn load_apps(path: &Path, ext_label: &str, scale: f32) -> (Vec<AssocApp>, Vec<Option<HICON>>, Option<usize>) {
    let apps = enumerate_handlers(path);
    let px = icon_px(APP_ICON_DIP, scale);
    let icons = apps.iter().map(|a| load_app_hicon(a, px)).collect();
    let default_idx =
        default_app_name(ext_label).and_then(|n| apps.iter().position(|a| a.ui_name.eq_ignore_ascii_case(&n)));
    (apps, icons, default_idx)
}

/// Bring an AetherRS "Open with" dialog that is already open to the front.
/// Returns false when none is open.
pub fn focus_existing_dialog() -> bool {
    let cls = to_wide_z(DLG_CLASS);
    let Ok(h) = (unsafe { FindWindowW(pcw(&cls), PCWSTR::null()) }) else { return false };
    if h.0.is_null() || !unsafe { IsWindowVisible(h) }.as_bool() {
        return false;
    }
    let _ = unsafe { SetForegroundWindow(h) };
    true
}

impl DlgState {
    fn rebuild_rows(&mut self) {
        self.rows.clear();
        let header = |label: String| RowEntry { app_idx: None, label, action: 0 };
        let link = |label: &str, action: i32| RowEntry { app_idx: None, label: label.to_string(), action };
        // With nothing to pick, the footer already offers "Browse Microsoft Store", so the list
        // doesn't repeat it.
        if !self.has_file {
            self.rows.push(link("Choose the file to open...", 7));
            self.selected = None;
            self.scroll = 0.0;
            return;
        }
        let app_row = |i: usize, apps: &[AssocApp]| RowEntry { app_idx: Some(i), label: apps[i].ui_name.clone(), action: 0 };
        let mut rec = Vec::new();
        let mut oth = Vec::new();
        for (i, a) in self.apps.iter().enumerate() {
            if Some(i) == self.default_idx || !matches_app_filter(&a.ui_name, &a.subtitle, &self.filter) {
                continue;
            }
            if a.recommended {
                rec.push(i);
            } else {
                oth.push(i);
            }
        }
        if let Some(d) = self.default_idx {
            if matches_app_filter(&self.apps[d].ui_name, &self.apps[d].subtitle, &self.filter) {
                self.rows.push(header("Current default".into()));
                self.rows.push(app_row(d, &self.apps));
            }
        }
        if !rec.is_empty() {
            self.rows.push(header("Suggested apps".into()));
            for i in rec {
                self.rows.push(app_row(i, &self.apps));
            }
        }
        if !oth.is_empty() {
            self.rows.push(header("More apps".into()));
            for i in oth {
                self.rows.push(app_row(i, &self.apps));
            }
        }
        let filtering = !self.filter.trim().is_empty();
        let has_apps = self.rows.iter().any(|r| r.app_idx.is_some());
        if has_apps {
            self.rows.push(header("Other options".into()));
        } else {
            self.rows.push(header(if filtering {
                format!("No apps match \"{}\"", self.filter.trim())
            } else if !self.ext_label.is_empty() {
                format!("No installed app opens {} files", self.ext_label)
            } else {
                "No installed app opens this file".into()
            }));
            if filtering {
                self.rows.push(link("Clear search", 6));
            }
        }
        self.rows.push(link("Choose an app on your PC", 2));
        if has_apps {
            self.rows.push(link("Browse apps in the Microsoft Store", 5));
        }

        let sel_ok = self.selected.is_some_and(|s| self.rows.iter().any(|r| r.app_idx == Some(s)));
        if !sel_ok {
            self.selected = self.rows.iter().find_map(|r| r.app_idx);
        }
        self.scroll = self.scroll.clamp(0.0, self.max_scroll());
    }

    fn is_empty_state(&self) -> bool {
        self.selected.is_none()
    }

    fn title(&self) -> String {
        if self.has_file && !self.ext_label.is_empty() {
            format!("Select an app to open this {} file", self.ext_label)
        } else {
            "Select an app to open this file".into()
        }
    }

    fn header_h(&self) -> f32 {
        if self.filter.is_empty() { 96.0 } else { 128.0 }
    }

    fn list_start_offset(&self) -> f32 {
        4.0
    }

    /// Caption-style close button in the top-right corner (turns red on hover, like Windows).
    fn close_rect(&self) -> Rect {
        Rect { left: self.w_dip - 46.0, top: 0.0, right: self.w_dip, bottom: 32.0 }
    }

    /// Filter box; only shown (and hit-tested) while the user is typing to filter apps.
    fn search_rect(&self) -> Rect {
        Rect { left: 24.0, top: 90.0, right: self.w_dip - 24.0, bottom: 120.0 }
    }

    fn clear_search_rect(&self) -> Rect {
        let sr = self.search_rect();
        Rect { left: sr.right - 28.0, top: sr.top + 3.0, right: sr.right - 4.0, bottom: sr.bottom - 3.0 }
    }

    fn list_rect(&self) -> Rect {
        Rect { left: 0.0, top: self.header_h(), right: self.w_dip, bottom: self.h_dip - FOOTER_H }
    }

    fn scrollbar_track_rect(&self) -> Rect {
        let lr = self.list_rect();
        Rect { left: self.w_dip - 14.0, top: lr.top + 6.0, right: self.w_dip - 2.0, bottom: lr.bottom - 6.0 }
    }

    fn scrollbar_thumb_rect(&self) -> Option<Rect> {
        let max_s = self.max_scroll();
        if max_s <= 0.0 {
            return None;
        }
        let tr = self.scrollbar_track_rect();
        let vh = (tr.bottom - tr.top).max(1.0);
        let total = self.content_height().max(vh);
        let th = (vh * (vh / total)).max(32.0).min(vh);
        let ty = tr.top + (self.scroll / max_s) * (vh - th);
        let w = if self.hover_sb || self.drag_sb.is_some() { 6.0 } else { 3.0 };
        Some(Rect { left: self.w_dip - 5.0 - w, top: ty, right: self.w_dip - 5.0, bottom: ty + th })
    }

    /// Right-aligned footer buttons: (secondary, primary). Primary is "Just once", or
    /// "Browse Microsoft Store" when there is nothing to pick.
    fn footer_rects(&self) -> (Rect, Rect) {
        let (pad, gap, bh) = (24.0, 8.0, 32.0);
        let top = self.h_dip - FOOTER_H + (FOOTER_H - bh) / 2.0;
        let rw = if self.is_empty_state() { 196.0 } else { 124.0 };
        let primary = Rect { left: self.w_dip - pad - rw, top, right: self.w_dip - pad, bottom: top + bh };
        let secondary = Rect { left: primary.left - gap - 124.0, top, right: primary.left - gap, bottom: top + bh };
        (secondary, primary)
    }

    fn row_height(r: &RowEntry) -> f32 {
        match (r.app_idx, r.action) {
            (Some(_), _) => 44.0,
            (None, 0) => 36.0,
            _ => 40.0,
        }
    }

    fn content_height(&self) -> f32 {
        self.list_start_offset() + self.rows.iter().map(Self::row_height).sum::<f32>() + 10.0
    }

    fn max_scroll(&self) -> f32 {
        let lr = self.list_rect();
        (self.content_height() - (lr.bottom - lr.top)).max(0.0)
    }

    fn ensure_selected_visible(&mut self) {
        let Some(sel) = self.selected else { return };
        let lr = self.list_rect();
        let vh = lr.bottom - lr.top;
        let mut y = self.list_start_offset();
        for r in &self.rows {
            let h = Self::row_height(r);
            if r.app_idx == Some(sel) {
                if y < self.scroll {
                    self.scroll = y;
                } else if y + h > self.scroll + vh {
                    self.scroll = (y + h - vh).max(0.0);
                }
                break;
            }
            y += h;
        }
        self.scroll = self.scroll.clamp(0.0, self.max_scroll());
    }

    fn move_sel(&mut self, delta: i32) {
        let items: Vec<usize> = self.rows.iter().filter_map(|r| r.app_idx).collect();
        if items.is_empty() {
            return;
        }
        let cur = self.selected.and_then(|s| items.iter().position(|&x| x == s)).unwrap_or(0) as i32;
        let next = (cur + delta).clamp(0, items.len() as i32 - 1) as usize;
        self.selected = Some(items[next]);
        self.ensure_selected_visible();
    }

    fn hit_test_row(&self, x: f32, y: f32) -> Option<usize> {
        let lr = self.list_rect();
        if x < 12.0 || x > self.w_dip - 16.0 || y < lr.top || y > lr.bottom {
            return None;
        }
        let mut ry = lr.top + self.list_start_offset() - self.scroll;
        for (i, r) in self.rows.iter().enumerate() {
            let h = Self::row_height(r);
            if y >= ry && y < ry + h {
                return (r.app_idx.is_some() || r.action != 0).then_some(i);
            }
            ry += h;
        }
        None
    }

    fn hit_test_btn(&self, x: f32, y: f32) -> i32 {
        let in_r = |r: Rect| x >= r.left && x <= r.right && y >= r.top && y <= r.bottom;
        if in_r(self.close_rect()) {
            return 1;
        }
        if !self.filter.is_empty() && in_r(self.clear_search_rect()) {
            return 6;
        }
        let (secondary, primary) = self.footer_rects();
        if in_r(secondary) {
            if self.is_empty_state() { 8 } else { 3 }
        } else if in_r(primary) {
            if self.is_empty_state() { 5 } else { 4 }
        } else {
            0
        }
    }

    fn paint(&self, hdc: HDC) {
        let pw = (self.w_dip * self.scale).round() as i32;
        let ph = (self.h_dip * self.scale).round() as i32;
        let Some(c) = Canvas::new(pw, ph, self.scale) else { return };
        c.set_mica(true);
        c.clear_transparent();

        let dark = self.dark;
        let white = c_rgba(255, 255, 255, 1.0);
        let body_bg = Color { a: 0.97, ..crate::files::chrome::surface(dark, 0.05) };
        let foot_bg = crate::files::chrome::surface(dark, 0.0);
        let hover_bg = if dark { c_rgba(255, 255, 255, 0.06) } else { c_rgba(0, 0, 0, 0.04) };
        let sel_bg = if dark { c_rgba(255, 255, 255, 0.09) } else { c_rgba(0, 0, 0, 0.06) };
        let btn_bg = if dark { c_rgba(255, 255, 255, 0.07) } else { c_rgba(255, 255, 255, 1.0) };
        let btn_hot = if dark { c_rgba(255, 255, 255, 0.11) } else { c_rgba(249, 249, 249, 1.0) };
        let border = if dark { c_rgba(255, 255, 255, 0.08) } else { c_rgba(0, 0, 0, 0.10) };
        let text = if dark { white } else { c_rgba(26, 26, 26, 1.0) };
        let sub = if dark { c_rgba(255, 255, 255, 0.64) } else { c_rgba(0, 0, 0, 0.61) };
        let faint = if dark { c_rgba(255, 255, 255, 0.40) } else { c_rgba(0, 0, 0, 0.40) };

        // Windows 11 uses a lighter accent shade in dark mode for links, pills and primary buttons.
        let acc = self.accent;
        let lift = |v: f32, k: f32| v + (1.0 - v) * k;
        let acc_ui = if dark { Color { r: lift(acc.r, 0.45), g: lift(acc.g, 0.45), b: lift(acc.b, 0.45), a: 1.0 } } else { acc };
        let acc_hov = Color { r: acc_ui.r * 0.9, g: acc_ui.g * 0.9, b: acc_ui.b * 0.9, a: 1.0 };
        let on_acc = if dark { c_rgba(0, 0, 0, 1.0) } else { white };

        let full = Rect { left: 0.0, top: 0.0, right: self.w_dip, bottom: self.h_dip };
        c.fill(full, 0.0, body_bg);

        let f_title = Font::new("Segoe UI Variable Display", 20.0, 600, false, self.scale);
        let f_file = Font::new("Segoe UI Variable Text", 12.0, 400, false, self.scale);
        let f_sec = Font::new("Segoe UI Variable Text", 12.0, 600, false, self.scale);
        let f_item = Font::new("Segoe UI Variable Text", 14.0, 400, false, self.scale);
        let f_btn = Font::new("Segoe UI Variable Text", 14.0, 400, true, self.scale);
        let f_cap = Font::new("Segoe Fluent Icons", 10.0, 400, true, self.scale);
        let f_glyph = Font::new("Segoe Fluent Icons", 16.0, 400, true, self.scale);
        let f_small_glyph = Font::new("Segoe Fluent Icons", 12.0, 400, true, self.scale);

        // Caption close button (unified icon-only semantic crimson hover, zero background box).
        let cr = self.close_rect();
        let (cr_r, cr_g, cr_b) = aether_ui::caption::CLOSE_HOVER_RGB;
        c.text(
            "\u{E8BB}",
            &f_cap,
            cr,
            if self.hover_btn == 1 { c_rgba(cr_r, cr_g, cr_b, 1.0) } else { text },
        );

        // Title and the file it is about.
        let tr = Rect { left: 24.0, top: 28.0, right: self.w_dip - 48.0, bottom: 58.0 };
        c.text(&self.title(), &f_title, tr, text);
        let fy = 62.0;
        if self.has_file {
            let mut fx = 24.0;
            if let Some(fi) = self.file_icon {
                c.icon(fi, 24.0, fy + 2.0, FILE_ICON_DIP);
                fx = 46.0;
            }
            c.text(crate::lang::keep(&self.file_name), &f_file, Rect { left: fx, top: fy, right: self.w_dip - 24.0, bottom: fy + 20.0 }, sub);
        } else {
            let note = "Windows didn't say which file to open. Choose it first.";
            c.text(note, &f_file, Rect { left: 24.0, top: fy, right: self.w_dip - 24.0, bottom: fy + 20.0 }, sub);
        }

        // Filter box, shown only while typing (Windows' dialog has no search box at rest).
        if !self.filter.is_empty() {
            let sr = self.search_rect();
            c.fill(sr, 4.0, btn_bg);
            c.stroke(sr, 4.0, border, 1.0);
            c.line(sr.left + 1.0, sr.bottom - 1.0, sr.right - 1.0, sr.bottom - 1.0, acc_ui, 2.0);
            c.text("\u{E721}", &f_small_glyph, Rect { left: sr.left + 6.0, top: sr.top, right: sr.left + 28.0, bottom: sr.bottom }, sub);
            let (caret, sel) = crate::text_edit::view("openwith", &self.filter);
            let (x0, x1) = (sr.left + 32.0, sr.right - 32.0);
            let x_of = |at: usize| (x0 + if at == 0 { 0.0 } else { c.text_w(&self.filter[..at], &f_file) }).min(x1);
            c.text_cursor(x_of(caret), sr.top + 5.0, sr.bottom - 5.0);
            if sel.is_empty() {
                c.line(x_of(caret) + 0.5, sr.top + 7.0, x_of(caret) + 0.5, sr.bottom - 7.0, text, 1.0);
            } else {
                c.fill(Rect { left: x_of(sel.start), top: sr.top + 5.0, right: x_of(sel.end), bottom: sr.bottom - 5.0 }, 2.0, Color { a: 0.4, ..acc_ui });
            }
            c.text(crate::lang::keep(&self.filter), &f_file, Rect { left: x0, top: sr.top, right: x1, bottom: sr.bottom }, text);
            let xr = self.clear_search_rect();
            if self.hover_btn == 6 {
                c.fill(xr, 3.0, hover_bg);
            }
            c.text("\u{E711}", &f_small_glyph, xr, sub);
        }

        // App list.
        let lr = self.list_rect();
        c.set_clip(Some(lr));
        let mut ry = lr.top + self.list_start_offset() - self.scroll;
        for (i, row) in self.rows.iter().enumerate() {
            let rh = Self::row_height(row);
            if ry + rh >= lr.top && ry <= lr.bottom {
                let rr = Rect { left: 12.0, top: ry + 2.0, right: self.w_dip - 16.0, bottom: ry + rh - 2.0 };
                let my = (rr.top + rr.bottom) * 0.5;
                let is_hov = self.hover_row == Some(i);
                match (row.app_idx, row.action) {
                    (Some(ai), _) => {
                        let is_sel = self.selected == Some(ai);
                        if is_sel {
                            c.fill(rr, 4.0, sel_bg);
                            c.fill(Rect { left: rr.left, top: my - 8.0, right: rr.left + 3.0, bottom: my + 8.0 }, 1.5, acc_ui);
                        } else if is_hov {
                            c.fill(rr, 4.0, hover_bg);
                        }
                        if let Some(Some(ic)) = self.icons.get(ai) {
                            c.icon(*ic, rr.left + 14.0, my - APP_ICON_DIP * 0.5, APP_ICON_DIP);
                        }
                        c.text(&row.label, &f_item, Rect { left: rr.left + 50.0, top: rr.top, right: rr.right - 12.0, bottom: rr.bottom }, text);
                    }
                    (None, 0) => {
                        c.text(&row.label, &f_sec, Rect { left: 24.0, top: ry + 10.0, right: self.w_dip - 24.0, bottom: ry + rh }, sub);
                    }
                    (None, action) => {
                        let primary = action == 7;
                        if primary {
                            c.fill(rr, 4.0, if is_hov { acc_hov } else { acc_ui });
                        } else if is_hov {
                            c.fill(rr, 4.0, hover_bg);
                        }
                        let glyph = match action {
                            2 => "\u{E8E5}",
                            5 => "\u{E719}",
                            6 => "\u{E711}",
                            _ => "\u{E8E5}",
                        };
                        let col = if primary { on_acc } else { acc_ui };
                        c.text(glyph, &f_glyph, Rect { left: rr.left + 14.0, top: rr.top, right: rr.left + 38.0, bottom: rr.bottom }, col);
                        c.text(&row.label, &f_item, Rect { left: rr.left + 50.0, top: rr.top, right: rr.right - 12.0, bottom: rr.bottom }, col);
                    }
                }
            }
            ry += rh;
        }
        if let Some(thumb) = self.scrollbar_thumb_rect() {
            let sc = if self.drag_sb.is_some() || self.hover_sb { sub } else { faint };
            c.fill(thumb, 3.0, sc);
        }
        c.set_clip(None);

        // Footer: secondary + primary buttons, right-aligned like Windows.
        let foot = Rect { left: 0.0, top: self.h_dip - FOOTER_H, right: self.w_dip, bottom: self.h_dip };
        c.fill(foot, 0.0, foot_bg);
        c.line(0.0, foot.top, self.w_dip, foot.top, border, 1.0);
        let (sec_r, pri_r) = self.footer_rects();
        let has_sel = self.selected.is_some();
        let (sec_lbl, pri_lbl) = footer_labels(has_sel);
        let (sec_id, pri_id) = if has_sel { (3, 4) } else { (8, 5) };
        c.fill(sec_r, 4.0, if self.hover_btn == sec_id { btn_hot } else { btn_bg });
        c.stroke(sec_r, 4.0, border, 1.0);
        c.text(sec_lbl, &f_btn, sec_r, text);
        // Without a file, "Choose the file to open" is the main action, so the Store button stays plain.
        if self.has_file {
            c.fill(pri_r, 4.0, if self.hover_btn == pri_id { acc_hov } else { acc_ui });
            c.text(pri_lbl, &f_btn, pri_r, on_acc);
        } else {
            c.fill(pri_r, 4.0, if self.hover_btn == pri_id { btn_hot } else { btn_bg });
            c.stroke(pri_r, 4.0, border, 1.0);
            c.text(pri_lbl, &f_btn, pri_r, text);
        }

        c.blit_items(hdc, 0.0, || self.places());
    }

    /// What can be used now, for screen readers and the Tab key.
    fn places(&self) -> Vec<Item> {
        let at = |r: Rect| [r.left, r.top, r.right, r.bottom];
        let mut all = vec![Item::new(1, Role::Button, at(self.close_rect())).named("Close")];
        if !self.filter.is_empty() {
            all.push(Item::new(6, Role::Button, at(self.clear_search_rect())).named("Clear search"));
        }
        let lr = self.list_rect();
        let mut y = lr.top + self.list_start_offset() - self.scroll;
        for (i, r) in self.rows.iter().enumerate() {
            let h = Self::row_height(r);
            let shown = y + h * 0.5 > lr.top && y + h * 0.5 < lr.bottom;
            if shown && (r.app_idx.is_some() || r.action != 0) {
                let chosen = r.app_idx.is_some() && r.app_idx == self.selected;
                let role = if r.app_idx.is_some() { Role::Choice(chosen) } else { Role::Button };
                let place = [12.0, y.max(lr.top), self.w_dip - 16.0, (y + h).min(lr.bottom)];
                all.push(Item { focused: chosen, ..Item::new(100 + i as i32, role, place) });
            }
            y += h;
        }
        let (secondary, primary) = self.footer_rects();
        all.push(Item::new(3, Role::Button, at(secondary)));
        all.push(Item::new(4, Role::Button, at(primary)));
        all
    }
}

/// Mark the dialog finished and wake its modal loop even when no further input arrives.
fn dlg_set_done() {
    ACTIVE_DLG.with(|c| {
        if let Ok(mut b) = c.try_borrow_mut() {
            if let Some(st) = b.as_mut() {
                st.done = true;
                let _ = unsafe { PostMessageW(Some(st.hwnd), WM_NULL, WPARAM(0), LPARAM(0)) };
            }
        }
    });
}

fn dlg_trigger_action(action: i32) {
    enum Choice {
        None,
        Browse(HWND),
        PickFile(HWND, f32),
        Store(String),
        Run { owner: HWND, idx: usize, always: bool },
    }
    let choice = ACTIVE_DLG.with(|cell| {
        let b = cell.borrow();
        let Some(st) = b.as_ref() else { return Choice::None };
        match action {
            2 if st.has_file => Choice::Browse(st.hwnd),
            7 => Choice::PickFile(st.hwnd, st.scale),
            5 => Choice::Store(st.ext_label.trim_start_matches('.').to_string()),
            3 | 4 => match st.selected {
                Some(idx) => Choice::Run { owner: st.owner, idx, always: action == 3 },
                None => Choice::None,
            },
            _ => Choice::None,
        }
    });
    // Every branch below runs with the RefCell released: pickers, Store and app launches pump messages.
    match choice {
        Choice::None => {}
        Choice::Store(ext) => {
            let uri = if ext.is_empty() {
                "ms-windows-store://home".to_string()
            } else {
                format!("ms-windows-store://assoc/?FileExt={ext}")
            };
            let uri = to_wide_z(&uri);
            let verb = to_wide_z("open");
            unsafe {
                let _ = ShellExecuteW(None, pcw(&verb), pcw(&uri), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
            }
            dlg_set_done();
        }
        Choice::Browse(dlg_hwnd) => {
            let Some(app) = browse_for_app(dlg_hwnd) else { return };
            ACTIVE_DLG.with(|c| {
                let Ok(mut b) = c.try_borrow_mut() else { return };
                let Some(st) = b.as_mut() else { return };
                let idx = match st.apps.iter().position(|a| a.raw_name.eq_ignore_ascii_case(&app.raw_name)) {
                    Some(i) => i,
                    None => {
                        st.icons.push(load_app_hicon(&app, icon_px(APP_ICON_DIP, st.scale)));
                        st.apps.push(app);
                        st.apps.len() - 1
                    }
                };
                st.filter.clear();
                st.rebuild_rows();
                st.selected = Some(idx);
                st.ensure_selected_visible();
                let _ = unsafe { InvalidateRect(Some(st.hwnd), None, false) };
            });
        }
        Choice::PickFile(dlg_hwnd, scale) => {
            let downloads = aether_core::folders::downloads().map(|p| p.to_string_lossy().into_owned());
            let Some(path) = pick_path(dlg_hwnd, "Choose the file to open", None, downloads.as_deref()) else { return };
            let (file_name, ext_label) = file_labels(&path);
            let (apps, icons, default_idx) = load_apps(&path, &ext_label, scale);
            let data_obj = data_object_for_path(&path);
            let file_icon = load_file_hicon(&path, icon_px(FILE_ICON_DIP, scale));
            ACTIVE_DLG.with(|c| {
                let Ok(mut b) = c.try_borrow_mut() else { return };
                let Some(st) = b.as_mut() else { return };
                if let Some(old) = st.file_icon.take() {
                    let _ = unsafe { DestroyIcon(old) };
                }
                for old in st.icons.drain(..).flatten() {
                    let _ = unsafe { DestroyIcon(old) };
                }
                st.file_path = path;
                st.has_file = true;
                st.file_name = file_name;
                st.ext_label = ext_label;
                st.file_icon = file_icon;
                st.apps = apps;
                st.icons = icons;
                st.default_idx = default_idx;
                st.data_obj = data_obj;
                st.filter.clear();
                st.selected = None;
                st.scroll = 0.0;
                st.rebuild_rows();
                let _ = unsafe { InvalidateRect(Some(st.hwnd), None, false) };
            });
        }
        Choice::Run { owner, idx, always } => {
            let job = ACTIVE_DLG.with(|c| {
                c.borrow().as_ref().and_then(|st| {
                    st.apps.get(idx).map(|app| (app.clone(), st.data_obj.clone(), st.file_path.clone()))
                })
            });
            let ok = match job {
                Some((app, data_obj, path)) => {
                    if always {
                        make_default_and_invoke(owner, &app, data_obj.as_ref(), &path)
                    } else {
                        invoke_handler(owner, &app, data_obj.as_ref(), &path)
                    }
                }
                None => false,
            };
            if ok {
                dlg_set_done();
            } else {
                let msg = to_wide_z("The selected app could not open this file. Choose another app.");
                let title = to_wide_z("Open with");
                unsafe {
                    let _ = crate::lang::MessageBoxW(None, pcw(&msg), pcw(&title), MB_OK | MB_ICONWARNING);
                }
            }
        }
    }
}

/// Longest text in the filter box.
const FILTER_MAX: usize = 48;

/// Edit the filter text; the list follows when it changed. True = the key was for the text.
fn dlg_filter(h: HWND, edit: impl FnOnce(&mut String) -> bool) -> bool {
    ACTIVE_DLG.with(|c| {
        let mut b = c.borrow_mut();
        let Some(st) = b.as_mut().filter(|st| st.has_file) else { return false };
        let old = st.filter.clone();
        let used = edit(&mut st.filter);
        if st.filter != old {
            st.scroll = 0.0;
            st.rebuild_rows();
        }
        if used {
            // SAFETY: our dialog window.
            let _ = unsafe { InvalidateRect(Some(h), None, false) };
        }
        used
    })
}

unsafe extern "system" fn dlg_wnd_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    crate::files::win::guard_wndproc(
        "openwith::dialog::dlg_wnd_proc",
        || unsafe { dlg_wnd_proc_inner(h, msg, wp, lp) },
        || unsafe { DefWindowProcW(h, msg, wp, lp) },
    )
}

unsafe fn dlg_wnd_proc_inner(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        0x02E0 /* WM_DPICHANGED */ => {
            let dpi = ((wp.0 & 0xFFFF) as u32).max(96);
            let scale = dpi as f32 / 96.0;
            if lp.0 != 0 {
                let rc = *(lp.0 as *const RECT);
                let _ = windows::Win32::UI::WindowsAndMessaging::SetWindowPos(
                    h,
                    None,
                    rc.left,
                    rc.top,
                    (rc.right - rc.left).max(320),
                    (rc.bottom - rc.top).max(360),
                    windows::Win32::UI::WindowsAndMessaging::SWP_NOZORDER
                        | windows::Win32::UI::WindowsAndMessaging::SWP_NOACTIVATE,
                );
            }
            ACTIVE_DLG.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    if (st.scale - scale).abs() > 0.01 {
                        st.scale = scale;
                        if let Some(old) = st.file_icon.take() {
                            let _ = DestroyIcon(old);
                        }
                        st.file_icon = load_file_hicon(&st.file_path, icon_px(FILE_ICON_DIP, scale));
                        for old in st.icons.drain(..).flatten() {
                            let _ = DestroyIcon(old);
                        }
                        let app_px = icon_px(APP_ICON_DIP, scale);
                        st.icons = st.apps.iter().map(|a| load_app_hicon(a, app_px)).collect();
                    }
                    let mut rc = RECT::default();
                    if GetClientRect(h, &mut rc).is_ok() {
                        st.w_dip = (rc.right - rc.left).max(320) as f32 / scale;
                        st.h_dip = (rc.bottom - rc.top).max(360) as f32 / scale;
                    }
                }
            });
            let _ = InvalidateRect(Some(h), None, false);
            return LRESULT(0);
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(h, &mut ps);
            ACTIVE_DLG.with(|c| {
                if let Some(st) = c.borrow().as_ref() {
                    st.paint(hdc);
                }
            });
            let _ = EndPaint(h, &ps);
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
            ACTIVE_DLG.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    let (x, y) = (px / st.scale, py / st.scale);
                    if let Some((sy, sscroll)) = st.drag_sb {
                        let tr = st.scrollbar_track_rect();
                        let max_s = st.max_scroll();
                        if let Some(th) = st.scrollbar_thumb_rect() {
                            let travel = ((tr.bottom - tr.top) - (th.bottom - th.top)).max(1.0);
                            st.scroll = (sscroll + ((y - sy) / travel) * max_s).clamp(0.0, max_s);
                            let _ = InvalidateRect(Some(h), None, false);
                        }
                        return;
                    }
                    if !st.tracking {
                        st.tracking = true;
                        let mut tme = TRACKMOUSEEVENT {
                            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE,
                            hwndTrack: h,
                            dwHoverTime: 0,
                        };
                        let _ = TrackMouseEvent(&mut tme);
                    }
                    let nr = st.hit_test_row(x, y);
                    let nb = st.hit_test_btn(x, y);
                    let tr = st.scrollbar_track_rect();
                    let nsb = st.max_scroll() > 0.0 && x >= tr.left && x <= tr.right && y >= tr.top && y <= tr.bottom;
                    if nr != st.hover_row || nb != st.hover_btn || nsb != st.hover_sb {
                        st.hover_row = nr;
                        st.hover_btn = nb;
                        st.hover_sb = nsb;
                        let _ = InvalidateRect(Some(h), None, false);
                    }
                }
            });
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            ACTIVE_DLG.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    st.tracking = false;
                    if st.hover_row.is_some() || st.hover_btn != 0 || st.hover_sb {
                        st.hover_row = None;
                        st.hover_btn = 0;
                        st.hover_sb = false;
                        let _ = InvalidateRect(Some(h), None, false);
                    }
                }
            });
            return LRESULT(0);
        }
        WM_MOUSEWHEEL => {
            let delta = ((wp.0 >> 16) as i16) as f32 / 120.0;
            ACTIVE_DLG.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    st.scroll = (st.scroll - delta * 62.0).clamp(0.0, st.max_scroll());
                    let _ = InvalidateRect(Some(h), None, false);
                }
            });
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
            let mut action = 0i32;
            let mut drag = false;
            ACTIVE_DLG.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    let (x, y) = (px / st.scale, py / st.scale);
                    let btn = st.hit_test_btn(x, y);
                    if btn == 1 || btn == 8 {
                        st.done = true;
                        return;
                    } else if btn == 6 {
                        st.filter.clear();
                        st.scroll = 0.0;
                        st.rebuild_rows();
                        let _ = InvalidateRect(Some(h), None, false);
                        return;
                    } else if btn == 3 || btn == 4 || btn == 5 {
                        action = btn;
                        return;
                    }
                    // Interactive scrollbar click / drag
                    let tr = st.scrollbar_track_rect();
                    if st.max_scroll() > 0.0 && x >= tr.left && x <= tr.right && y >= tr.top && y <= tr.bottom {
                        if let Some(th) = st.scrollbar_thumb_rect() {
                            if y < th.top || y > th.bottom {
                                let frac = ((y - tr.top) / (tr.bottom - tr.top).max(1.0)).clamp(0.0, 1.0);
                                st.scroll = frac * st.max_scroll();
                            }
                            st.drag_sb = Some((y, st.scroll));
                            let _ = SetCapture(h);
                            let _ = InvalidateRect(Some(h), None, false);
                            return;
                        }
                    }
                    if let Some(ri) = st.hit_test_row(x, y) {
                        let link = st.rows.get(ri).map_or(0, |r| r.action);
                        if link == 6 {
                            st.filter.clear();
                            st.scroll = 0.0;
                            st.rebuild_rows();
                            let _ = InvalidateRect(Some(h), None, false);
                        } else if link != 0 {
                            action = link;
                        } else if let Some(ai) = st.rows.get(ri).and_then(|r| r.app_idx) {
                            st.selected = Some(ai);
                            let _ = InvalidateRect(Some(h), None, false);
                        }
                    } else if y < 84.0 {
                        drag = true;
                    }
                }
            });
            if drag {
                let _ = ReleaseCapture();
                let _ = SendMessageW(h, WM_NCLBUTTONDOWN, Some(WPARAM(HTCAPTION as usize)), Some(LPARAM(0)));
            } else if action >= 2 {
                dlg_trigger_action(action);
            }
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            ACTIVE_DLG.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    if st.drag_sb.take().is_some() {
                        let _ = ReleaseCapture();
                        let _ = InvalidateRect(Some(h), None, false);
                    }
                }
            });
            return LRESULT(0);
        }
        WM_LBUTTONDBLCLK => {
            let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
            let clicked_app = ACTIVE_DLG.with(|c| {
                let mut b = c.borrow_mut();
                let st = b.as_mut()?;
                let ri = st.hit_test_row(px / st.scale, py / st.scale)?;
                let ai = st.rows.get(ri)?.app_idx?;
                st.selected = Some(ai);
                Some(())
            });
            if clicked_app.is_some() {
                dlg_trigger_action(4); // Just once
            }
            return LRESULT(0);
        }
        WM_CHAR => {
            dlg_filter(h, |f| crate::text_edit::typed("openwith", f, wp.0 as u16, FILTER_MAX));
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            let vk = wp.0 as u16;
            let ctrl = GetKeyState(VK_CONTROL.0 as i32) < 0;
            if dlg_filter(h, |f| crate::text_edit::key("openwith", f, vk, FILTER_MAX)) {
                return LRESULT(0);
            }
            if vk == VK_ESCAPE.0 {
                ACTIVE_DLG.with(|c| {
                    if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                        if !st.filter.is_empty() {
                            st.filter.clear();
                            st.scroll = 0.0;
                            st.rebuild_rows();
                            let _ = InvalidateRect(Some(h), None, false);
                        } else {
                            st.done = true;
                        }
                    }
                });
                return LRESULT(0);
            } else if vk == VK_RETURN.0 {
                dlg_trigger_action(if ctrl { 3 } else { 4 });
                return LRESULT(0);
            } else if matches!(vk, x if x == VK_UP.0 || x == VK_DOWN.0 || x == VK_PRIOR.0 || x == VK_NEXT.0 || x == VK_HOME.0 || x == VK_END.0) {
                let delta = if vk == VK_UP.0 {
                    -1
                } else if vk == VK_DOWN.0 {
                    1
                } else if vk == VK_PRIOR.0 {
                    -6
                } else if vk == VK_NEXT.0 {
                    6
                } else if vk == VK_HOME.0 {
                    -1000
                } else {
                    1000
                };
                ACTIVE_DLG.with(|c| {
                    if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                        st.move_sel(delta);
                        let _ = InvalidateRect(Some(h), None, false);
                    }
                });
                return LRESULT(0);
            }
        }
        WM_CLOSE => {
            ACTIVE_DLG.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    st.done = true;
                }
            });
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(h, msg, wp, lp)
}

/// Show the centered, DPI-aware Windows 11-style "Open with" dialog: app list with type-to-filter,
/// "Always" / "Just once", or "Close" / "Browse Microsoft Store" when there is nothing to pick.
pub fn show_dialog(owner: HWND, file_path: &Path, data_obj: Option<IDataObject>) {
    show_dialog_opts(owner, file_path, data_obj, false);
}

/// Same as `show_dialog`, with `force_empty = true` to preview/display the no-matching-app state.
pub fn show_dialog_opts(owner: HWND, file_path: &Path, data_obj: Option<IDataObject>, force_empty: bool) {
    let inst = unsafe { GetModuleHandleW(PCWSTR::null()) }.unwrap_or_default();
    let cls_w = to_wide_z(DLG_CLASS);
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: CS_DBLCLKS,
        lpfnWndProc: Some(dlg_wnd_proc),
        hInstance: inst.into(),
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default(),
        lpszClassName: pcw(&cls_w),
        ..Default::default()
    };
    let _ = unsafe { RegisterClassExW(&wc) };

    let mon = unsafe {
        if !owner.0.is_null() && IsWindow(Some(owner)).as_bool() {
            MonitorFromWindow(owner, MONITOR_DEFAULTTONEAREST)
        } else {
            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST)
        }
    };
    let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    let work = if unsafe { GetMonitorInfoW(mon, &mut mi) }.as_bool() {
        mi.rcWork
    } else {
        RECT {
            left: 0,
            top: 0,
            right: unsafe { GetSystemMetrics(SM_CXSCREEN) },
            bottom: unsafe { GetSystemMetrics(SM_CYSCREEN) },
        }
    };

    // Size for the monitor the dialog opens on. The system DPI can be stale (scaling changed since
    // sign-in), which made the dialog open at 100% on a 150% screen.
    let dpi = unsafe {
        let (mut dx, mut dy) = (0u32, 0u32);
        if windows::Win32::UI::HiDpi::GetDpiForMonitor(mon, windows::Win32::UI::HiDpi::MDT_EFFECTIVE_DPI, &mut dx, &mut dy).is_ok()
            && dx > 0
        {
            dx
        } else if !owner.0.is_null() {
            GetDpiForWindow(owner)
        } else {
            windows::Win32::UI::HiDpi::GetDpiForSystem()
        }
    }
    .max(96);
    let scale = dpi as f32 / 96.0;
    let w_dip = 460.0f32;
    let h_dip = 600.0f32;
    let ww = (work.right - work.left).max(320);
    let wh = (work.bottom - work.top).max(320);
    let pw = ((w_dip * scale).round() as i32).min(ww - 32);
    let ph = ((h_dip * scale).round() as i32).min(wh - 32);
    let w_dip = pw as f32 / scale;
    let h_dip = ph as f32 / scale;

    let (mut x, mut y) = (work.left + (ww - pw) / 2, work.top + (wh - ph) / 2);
    if !owner.0.is_null() && unsafe { IsWindowVisible(owner) }.as_bool() && !unsafe { IsIconic(owner) }.as_bool() {
        let mut orc = RECT::default();
        if unsafe { GetWindowRect(owner, &mut orc) }.is_ok() {
            x = orc.left + ((orc.right - orc.left) - pw) / 2;
            y = orc.top + ((orc.bottom - orc.top) - ph) / 2;
        }
    }
    x = x.clamp(work.left + 8, (work.right - pw - 8).max(work.left + 8));
    y = y.clamp(work.top + 8, (work.bottom - ph - 8).max(work.top + 8));

    let title_w = to_wide_z("Open with");
    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            pcw(&cls_w),
            pcw(&title_w),
            WS_POPUP | WS_CLIPCHILDREN,
            x,
            y,
            pw,
            ph,
            if owner.0.is_null() { None } else { Some(owner) },
            None,
            Some(inst.into()),
            None,
        )
    }) else {
        return;
    };

    let dark = want_dark();
    apply_frame(hwnd, dark, true);
    let pref = DWMWCP_ROUND;
    let border_col = COLORREF(aether_core::contrast::bgr(if dark { 0x0046_4852 } else { 0x00D0_D4DC }, |c| c.ink));
    let margins = MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 };
    unsafe {
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &pref as *const _ as _, 4);
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_BORDER_COLOR, &border_col as *const _ as _, 4);
        let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
    }

    let has_file = file_path.is_file();
    let (file_name, ext_label) = file_labels(file_path);
    let (apps, icons, default_idx) =
        if force_empty || !has_file { (Vec::new(), Vec::new(), None) } else { load_apps(file_path, &ext_label, scale) };
    let file_icon = if has_file { load_file_hicon(file_path, icon_px(FILE_ICON_DIP, scale)) } else { None };

    let mut state = Box::new(DlgState {
        hwnd,
        owner,
        file_path: file_path.to_path_buf(),
        has_file,
        file_name,
        ext_label,
        file_icon,
        apps,
        default_idx,
        icons,
        data_obj,
        filter: String::new(),
        rows: Vec::new(),
        selected: None,
        hover_row: None,
        hover_btn: 0,
        hover_sb: false,
        drag_sb: None,
        scroll: 0.0,
        dark,
        accent: accent_color(),
        scale,
        w_dip,
        h_dip,
        done: false,
        tracking: false,
    });
    state.rebuild_rows();
    ACTIVE_DLG.with(|c| *c.borrow_mut() = Some(state));

    let disabled_owner = !owner.0.is_null() && unsafe { IsWindow(Some(owner)) }.as_bool();
    if disabled_owner {
        let _ = unsafe { EnableWindow(owner, false) };
    }
    // First frame is painted while cloaked, so the dialog appears fully drawn.
    crate::app_frame::show_first(hwnd);
    unsafe {
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(Some(hwnd));
    }

    let mut msg = MSG::default();
    loop {
        let done = ACTIVE_DLG.with(|c| c.try_borrow().ok().as_ref().and_then(|g| g.as_ref()).map_or(true, |s| s.done));
        if done || !unsafe { IsWindow(Some(hwnd)) }.as_bool() {
            break;
        }
        let r = unsafe { GetMessageW(&mut msg, None, 0, 0) };
        if r.0 <= 0 {
            if r.0 == 0 {
                unsafe { PostQuitMessage(msg.wParam.0 as i32) };
            }
            break;
        }
        unsafe {
            let _ = TranslateMessage(&msg);
            let _ = DispatchMessageW(&msg);
        }
    }

    // Hide first so closing feels instant, then hand activation back to the owner.
    if unsafe { IsWindow(Some(hwnd)) }.as_bool() {
        let _ = unsafe { ShowWindow(hwnd, SW_HIDE) };
    }
    if disabled_owner {
        let _ = unsafe { EnableWindow(owner, true) };
        let _ = unsafe { SetForegroundWindow(owner) };
    }
    if unsafe { IsWindow(Some(hwnd)) }.as_bool() {
        let _ = unsafe { DestroyWindow(hwnd) };
    }
    ACTIVE_DLG.with(|c| *c.borrow_mut() = None);
}

/// Friendly name of the current default app for `ext` (".mp3"), if one is set.
/// Honors our reliable per-user override (`HKCU\Software\AetherRS\FileAssoc\.ext`) first.
fn default_app_name(ext: &str) -> Option<String> {
    if ext.is_empty() {
        return None;
    }
    if let Some(val) = crate::reg::get_string(USER_ASSOC_KEY, &ext.to_ascii_lowercase()) {
        let mut parts = val.splitn(4, '|');
        let exe = parts.next().unwrap_or("").trim();
        let ui = parts.next().unwrap_or("").trim();
        let aumid = parts.next().unwrap_or("").trim();
        let cmd = parts.next().unwrap_or("").trim();
        if !exe.is_empty() && Path::new(exe).is_file() {
            if !ui.is_empty() {
                return Some(ui.to_string());
            }
            return Some(friendly_name_for_exe(Path::new(exe)));
        }
        if (!aumid.is_empty() || !cmd.is_empty()) && !ui.is_empty() {
            return Some(ui.to_string());
        }
    }
    if let Some(s) = assoc_query_str(ext, windows::Win32::UI::Shell::ASSOCSTR_FRIENDLYAPPNAME) {
        return Some(s);
    }
    if let Some(pid) = user_choice_progid(ext)
        .or_else(|| reg_read_value_str(HKEY_CURRENT_USER, &format!(r"Software\Classes\{ext}"), None))
        .or_else(|| reg_read_value_str(windows::Win32::System::Registry::HKEY_CLASSES_ROOT, ext, None))
    {
        if let Some(s) = assoc_query_str(&pid, windows::Win32::UI::Shell::ASSOCSTR_FRIENDLYAPPNAME) {
            return Some(s);
        }
        if let Some(cmd) = resolve_progid_command(&pid) {
            if let Some(exe) = extract_exe_from_command(&cmd) {
                return Some(friendly_name_for_exe(Path::new(&exe)));
            }
        }
    }
    None
}

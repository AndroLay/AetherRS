//! The lists that open over the page: a choice, a place for the weather.

use super::*;

/// Box id of the place search for `text_edit`.
pub(super) const PLACE_BOX: &str = "settings-place";

/// The same for a Wi-Fi password: nothing is copied out of it.
pub(super) const WIFI_BOX: &str = "settings-wifi";

pub(super) struct PlaceRow {
    pub(super) name: String,
    pub(super) sub: String,
    /// What is stored; "" = off.
    pub(super) value: String,
}

pub(super) struct Picker {
    pub(super) q: String,
    pub(super) off: bool,
    pub(super) now: String,
    pub(super) rows: Vec<PlaceRow>,
    pub(super) all: Option<aether_shell_core::places::Places>,
    /// Time zones instead of places.
    pub(super) zones: bool,
}

impl Picker {
    /// Rows for the typed text. Without one: automatic, off, and the large cities of this country.
    pub(super) fn fill(&mut self) {
        use aether_shell_core::places::{AUTO, country, last};
        const MOST: usize = 8;
        self.rows.clear();
        if self.zones {
            let q = self.q.trim().to_lowercase();
            let all = model::clock::zones();
            let at = all.iter().position(|z| z.key == self.now).unwrap_or(0);
            // Without a word: the one in use and its neighbours.
            let from = if q.is_empty() { at.saturating_sub(3) } else { 0 };
            let hits = all.iter().skip(from).filter(|z| q.is_empty() || z.name.to_lowercase().contains(&q) || z.key.to_lowercase().contains(&q));
            self.rows = hits.take(MOST).map(|z| PlaceRow { name: z.name.clone(), sub: String::new(), value: z.key.clone() }).collect();
            return;
        }
        let q = self.q.trim().to_string();
        if q.is_empty() {
            let here = last().map_or(String::new(), |(p, _)| p.name);
            self.rows.push(PlaceRow { name: "Automatic".into(), sub: if here.is_empty() { "Where this PC is".into() } else { here }, value: AUTO.into() });
            if self.off {
                self.rows.push(PlaceRow { name: "Off".into(), sub: String::new(), value: String::new() });
            }
            if let Some(p) = aether_shell_core::places::Place::from_setting(&self.now) {
                self.rows.push(PlaceRow { name: p.name, sub: p.region, value: self.now.clone() });
            }
        }
        let Some(all) = &self.all else { return };
        let home = country();
        let found = if q.is_empty() { all.of_country(&home, MOST) } else { all.search(&q, &home, MOST) };
        for p in found {
            if self.rows.len() < MOST && !self.rows.iter().any(|r| r.name == p.name && r.sub == p.region) {
                self.rows.push(PlaceRow { value: p.to_setting(), name: p.name, sub: p.region });
            }
        }
    }
}

/// What the button of a place row shows.
pub(super) fn place_label(value: &str) -> String {
    use aether_shell_core::places::{AUTO, last, Place};
    let v = value.trim();
    if v == AUTO {
        let word = crate::lang::tr("Automatic");
        return last().map_or(word.to_string(), |(p, _)| format!("{word} \u{B7} {}", p.name));
    }
    Place::from_setting(v).map_or_else(|| if v.is_empty() { "Off".into() } else { "Choose".into() }, |p| p.name)
}

/// Choices with many or long options use a dropdown so the row text keeps its room.
pub(super) fn uses_dropdown(it: &Item) -> bool {
    match &it.kind {
        Kind::Choice { opts, .. } | Kind::LiveChoice { opts, .. } => {
            it.look == Look::Auto && (opts.len() > 3 || opts.iter().map(|(_, l)| l.len()).sum::<usize>() > 34)
        }
        _ => false,
    }
}

impl App {
    /// Open the search list of a place row; a second click closes it.
    pub(super) fn open_picker(&mut self, e: usize) {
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

    pub(super) fn pick_place(&mut self, o: usize) {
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

    pub(super) fn picker_key(&mut self, vk: u16) -> bool {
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

    pub(super) fn open_drop(&mut self, e: usize) {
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

    pub(super) fn pick_drop(&mut self, o: usize) {
        if self.picker.is_some() {
            return self.pick_place(o);
        }
        if let Some((e, _)) = self.drop.take() {
            self.activate(e, Some(o));
        }
    }

    /// The files a gallery shows.
    pub(super) fn shelf(&self, kind: &Kind) -> &[std::path::PathBuf] {
        if matches!(kind, Kind::Videos) { &self.videos } else { &self.gallery }
    }

    /// The picture or video at this place, for the right mouse button.
    pub(super) fn shelf_at(&self, x: f32, y: f32) -> Option<(aether_shell_core::media::wall_library::Of, std::path::PathBuf)> {
        let Some(Hit::Opt(e, o)) = self.hit(x, y) else { return None };
        let Some(Entry::Row(p, i)) = self.entries.get(e) else { return None };
        let kind = &self.item(*p, *i).kind;
        let of = match kind {
            Kind::Gallery => aether_shell_core::media::wall_library::Of::Pictures,
            Kind::Videos => aether_shell_core::media::wall_library::Of::Videos,
            _ => return None,
        };
        Some((of, self.shelf(kind).get(o)?.clone()))
    }

    /// Labels and selected index of the row whose dropdown is `e`.
    pub(super) fn drop_items(&self, e: usize) -> Option<(Vec<&'static str>, usize)> {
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
    pub(super) fn draw_picker(&self, h: f32) {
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
        aether_core::ime::here(x_of(caret).min(tx.right) * self.scale, (tx.top + 9.0) * self.scale, (tx.bottom - 9.0) * self.scale);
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
    pub(super) fn draw_drop(&self, h: f32) {
        let Some((e, focus)) = self.drop else { return };
        let Some((labels, cur)) = self.drop_items(e) else { return };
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

    pub(super) fn draw_list(&self, r: D2D_RECT_F, labels: &[&'static str], cur: usize, focus: usize) {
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
}

//! The "Disk map" tab: the same reading of a drive or a folder, looked at in four ways. Boxes show at a glance where the
//! room went, folders lead there step by step, and the largest files and the kinds of files answer the usual questions
//! directly. Typing filters. Files are shown in File Explorer; only extra copies of the same file can go to the Recycle Bin
//! from here.

use aether_core::few::SortFew;
use super::growth::{self, Change};
use super::map::{self, Kind};
use super::twins;
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum View {
    #[default]
    Boxes,
    Folders,
    Files,
    Kinds,
    Grown,
    Twins,
}

const VIEWS: [(View, &str); 6] = [(View::Boxes, "Map"), (View::Folders, "Folders"), (View::Files, "Largest files"), (View::Kinds, "Kinds"), (View::Grown, "What grew"), (View::Twins, "Duplicates")];
const ROW: f32 = 34.0;

/// What the tab shows and how.
#[derive(Default)]
pub struct DiskView {
    pub view: View,
    pub filter: String,
    /// Folders that are unfolded in the list, each as the way to it.
    pub open: std::collections::HashSet<Vec<usize>>,
    pub top: f32,
    /// The list as it was made last, with what it was made from: painting asks for it at every move of the mouse.
    pub rows: Option<(String, std::collections::HashSet<Vec<usize>>, Vec<Line>)>,
    /// A folder that was chosen instead of a whole drive.
    pub folder: Option<PathBuf>,
    /// What came of the last click among the duplicates.
    pub said: String,
}

/// One line of the folder list.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub way: Vec<usize>,
    pub depth: usize,
}

/// The unfolded folders and what is in them, from top to bottom. With a filter: every entry with that name, wherever it
/// is, each with its place.
pub fn lines(root: &map::Node, open: &std::collections::HashSet<Vec<usize>>, filter: &str) -> Vec<Line> {
    fn go(n: &map::Node, way: &mut Vec<usize>, open: &std::collections::HashSet<Vec<usize>>, filter: &str, out: &mut Vec<Line>) {
        for (i, k) in n.kids.iter().enumerate() {
            way.push(i);
            if filter.is_empty() || k.name.to_lowercase().contains(filter) {
                out.push(Line { way: way.clone(), depth: if filter.is_empty() { way.len() - 1 } else { 0 } });
            }
            if k.folder && (!filter.is_empty() || open.contains(way)) {
                go(k, way, open, filter, out);
            }
            way.pop();
        }
    }
    let mut out = Vec::new();
    go(root, &mut Vec::new(), open, &filter.to_lowercase(), &mut out);
    if !filter.is_empty() {
        out.sort_few_by_key(|l| std::cmp::Reverse(map::at(root, &l.way).map_or(0, |n| n.bytes)));
        out.truncate(500);
    }
    out
}

/// The files the filter leaves: by name or folder, or by kind when it begins with a dot.
pub fn files<'a>(all: &'a [(u64, String)], filter: &str) -> Vec<&'a (u64, String)> {
    let f = filter.to_lowercase();
    all.iter()
        .filter(|(_, p)| {
            let p = p.to_lowercase();
            f.is_empty() || if f.starts_with('.') { p.ends_with(&f) } else { p.contains(&f) }
        })
        .collect()
}

/// "1 file", "12 files"
fn how_many(n: u64) -> String {
    if n == 1 { "1 file".into() } else { format!("{} files", count(n)) }
}

pub fn count(n: u64) -> String {
    view::fmt_count(n)
}

struct Look {
    body: Font,
    small: Font,
    btn: Font,
    text: Color,
    sub: Color,
    quiet: Color,
    hot: Color,
}

impl AppState {
    pub(super) fn paint_disk(&mut self, c: &Canvas, r: Rect, text: Color, sub: Color, btn: (Color, Color)) {
        let look = Look {
            body: Font::new("Segoe UI Variable Text", 13.0, 600, false, self.scale),
            small: Font::new("Segoe UI Variable Text", 11.5, 400, false, self.scale),
            btn: Font::new("Segoe UI Variable Text", 12.5, 600, true, self.scale),
            text,
            sub,
            quiet: if self.dark { btn.0 } else { rgba(0, 0, 0, 0.05) },
            hot: if self.dark { btn.1 } else { rgba(0, 0, 0, 0.10) },
        };
        // The four ways to look, the filter, and another folder.
        let mut x = r.left + 12.0;
        let (t, b) = (r.top + 10.0, r.top + 38.0);
        for (v, label) in VIEWS {
            let w = c.text_w(label, &look.btn) + 20.0;
            let q = Rect { left: x, top: t, right: x + w, bottom: b };
            let on = self.disk.view == v;
            if on {
                c.fill(q, 6.0, self.accent);
            } else {
                c.fill(q, 6.0, if self.hover == Hit::DiskView(v) { look.hot } else { look.quiet });
            }
            let on_accent = view::on_accent(self.accent);
            c.text(label, &look.btn, q, if on { on_accent } else { text });
            self.hits.push((q, Hit::DiskView(v)));
            x = q.right + 6.0;
        }
        let pick_w = c.text_w("Choose a folder", &look.btn) + 22.0;
        let pick = Rect { left: r.right - 12.0 - pick_w, top: t, right: r.right - 12.0, bottom: b };
        c.fill(pick, 6.0, if self.hover == Hit::DiskPick { look.hot } else { look.quiet });
        c.text("Choose a folder", &look.btn, pick, text);
        self.hits.push((pick, Hit::DiskPick));
        let mut edge = pick.left;
        // P1 #5: Align `Open folder` on the exact same toolbar row as `Choose a folder` in Map view.
        if self.map.is_some() && self.disk.view == View::Boxes {
            let ow = c.text_w("Open folder", &look.btn) + 22.0;
            let show = Rect { left: pick.left - 6.0 - ow, right: pick.left - 6.0, ..pick };
            c.fill(show, 6.0, if self.hover == Hit::MapShow { look.hot } else { look.quiet });
            c.text("Open folder", &look.btn, show, text);
            self.hits.push((show, Hit::MapShow));
            edge = show.left;
        } else if self.map.is_some() && !matches!(self.disk.view, View::Boxes | View::Twins) {
            let w = c.text_w("Save the list", &look.btn) + 24.0;
            let save = Rect { left: pick.left - 6.0 - w, right: pick.left - 6.0, ..pick };
            c.fill(save, 6.0, if self.hover == Hit::DiskSave { look.hot } else { look.quiet });
            c.text("Save the list", &look.btn, save, text);
            self.hits.push((save, Hit::DiskSave));
            edge = save.left;
        }
        let find = Rect { left: x + 6.0, top: t, right: edge - 10.0, bottom: b };
        if find.right - find.left > 90.0 && self.disk.view != View::Boxes {
            c.stroke(find, 6.0, look.hot, 1.0);
            let inner = Rect { left: find.left + 10.0, top: find.top + 5.0, right: find.right - 8.0, bottom: find.bottom };
            let end = if self.disk.filter.is_empty() { 0.0 } else { c.text_w(&self.disk.filter, &look.small) };
            c.text_cursor((inner.left + end).min(inner.right), find.top + 4.0, find.bottom - 4.0);
            if self.disk.filter.is_empty() {
                c.text("Type to search", &look.small, inner, sub);
            } else {
                c.text(crate::lang::keep(&self.disk.filter), &look.small, inner, text);
                self.hits.push((find, Hit::DiskClear));
            }
        }
        let below = Rect { left: r.left, top: b, right: r.right, bottom: r.bottom };
        if self.map.is_none() {
            let got = scan::fmt_bytes(map::BYTES.load(std::sync::atomic::Ordering::Relaxed));
            let line = Rect { left: r.left + 16.0, top: b + 14.0, right: r.right - 16.0, bottom: b + 40.0 };
            return c.text(&format!("Reading the disk: {got} so far"), &look.body, line, sub);
        }
        match self.disk.view {
            View::Boxes => self.paint_map(c, below, text, sub, btn),
            View::Folders => self.paint_folders(c, below, &look),
            View::Files => self.paint_files(c, below, &look),
            View::Kinds => self.paint_kinds(c, below, &look),
            View::Grown => self.paint_grown(c, below, &look),
            View::Twins => self.paint_twins(c, below, &look),
        }
    }

    /// The rows of a list that can be seen: (number, top). Also keeps the scroll position within the list and draws a thin scrollbar.
    fn seen(&mut self, c: &Canvas, r: Rect, n: usize) -> Vec<(usize, f32)> {
        let room = r.bottom - r.top - 14.0;
        let max_s = (n as f32 * ROW - room).max(0.0);
        self.disk.top = self.disk.top.clamp(0.0, max_s);
        let at = c.glide(2, self.disk.top);
        view::paint_scrollbar(c, r, at, max_s, self.dark);
        let first = (at / ROW) as usize;
        (first..n).map(|i| (i, r.top + 8.0 + i as f32 * ROW - at)).take_while(|(_, y)| *y < r.bottom).collect()
    }

    /// Size at the right, and a bar for its part of the whole.
    fn size_at_right(&self, c: &Canvas, q: Rect, bytes: u64, whole: u64, more: &str, look: &Look) -> f32 {
        let size = scan::fmt_bytes(bytes);
        let right = q.right - 14.0;
        c.text(&size, &look.body, Rect { left: right - c.text_w(&size, &look.body) - 2.0, top: q.top + 7.0, right, bottom: q.bottom }, look.text);
        let bar = Rect { left: right - 196.0, top: q.top + 16.0, right: right - 86.0, bottom: q.top + 21.0 };
        c.fill(bar, 3.0, look.quiet);
        let part = (bytes as f64 / whole.max(1) as f64).clamp(0.0, 1.0) as f32;
        if part > 0.01 {
            c.fill(Rect { right: bar.left + (bar.right - bar.left) * part, ..bar }, 3.0, self.accent);
        }
        let left = bar.left - 14.0;
        let w = c.text_w(more, &look.small) + 2.0;
        c.text(more, &look.small, Rect { left: left - w, top: q.top + 8.0, right: left, bottom: q.bottom }, look.sub);
        left - w.max(70.0) - 10.0
    }

    fn row_back(&self, c: &Canvas, q: Rect, h: Hit, look: &Look) {
        if self.hover == h {
            c.fill(q, 6.0, look.quiet);
        }
    }

    fn nothing(&self, c: &Canvas, r: Rect, look: &Look) {
        c.text("Nothing found", &look.body, Rect { left: r.left + 16.0, top: r.top + 16.0, right: r.right - 16.0, bottom: r.top + 42.0 }, look.sub);
    }

    fn paint_folders(&mut self, c: &Canvas, r: Rect, look: &Look) {
        let Some(root) = self.map.take() else { return };
        let kept = self.disk.rows.take().filter(|(f, open, _)| *f == self.disk.filter && *open == self.disk.open);
        let l = kept.map_or_else(|| lines(&root, &self.disk.open, &self.disk.filter), |k| k.2);
        if l.is_empty() {
            self.nothing(c, r, look);
        }
        c.set_clip(Some(r));
        for (i, y) in self.seen(c, r, l.len()) {
            let Some(n) = map::at(&root, &l[i].way) else { continue };
            let whole = map::at(&root, &l[i].way[..l[i].way.len() - 1]).map_or(root.bytes, |p| p.bytes);
            let q = Rect { left: r.left + 8.0, top: y, right: r.right - 8.0, bottom: y + ROW - 2.0 };
            self.row_back(c, q, Hit::DiskRow(i), look);
            let more = if n.folder { how_many(n.files) } else { String::new() };
            let end = self.size_at_right(c, q, n.bytes, whole, &more, look);
            let x = q.left + 10.0 + l[i].depth as f32 * 18.0;
            let icon = Font::new("Segoe Fluent Icons", 10.0, 400, false, self.scale);
            if n.folder && !n.kids.is_empty() && self.disk.filter.is_empty() {
                let open = self.disk.open.contains(&l[i].way);
                c.text(if open { "\u{E70D}" } else { "\u{E76C}" }, &icon, Rect { left: x, top: q.top + 10.0, right: x + 14.0, bottom: q.bottom }, look.sub);
            }
            let (cr, cg, cb) = map::tone(n);
            c.fill(Rect { left: x + 20.0, top: q.top + 13.0, right: x + 30.0, bottom: q.top + 23.0 }, 3.0, rgba(cr, cg, cb, 1.0));
            let name = if self.disk.filter.is_empty() { n.name.clone() } else { map::path(&root, &l[i].way).to_string_lossy().into_owned() };
            c.text(crate::lang::keep(&name), &look.body, Rect { left: x + 38.0, top: q.top + 7.0, right: end, bottom: q.bottom }, look.text);
            self.hits.push((Rect { top: q.top.max(r.top), bottom: q.bottom.min(r.bottom), ..q }, Hit::DiskRow(i)));
        }
        self.disk.rows = Some((self.disk.filter.clone(), self.disk.open.clone(), l));
        self.map = Some(root);
    }

    fn paint_files(&mut self, c: &Canvas, r: Rect, look: &Look) {
        let Some(root) = self.map.take() else { return };
        let all = std::mem::take(&mut self.big);
        let l = files(&all, &self.disk.filter);
        if l.is_empty() {
            self.nothing(c, r, look);
        }
        let most = l.first().map_or(1, |f| f.0);
        c.set_clip(Some(r));
        for (i, y) in self.seen(c, r, l.len()) {
            let (bytes, path) = l[i];
            let q = Rect { left: r.left + 8.0, top: y, right: r.right - 8.0, bottom: y + ROW - 2.0 };
            self.row_back(c, q, Hit::DiskRow(i), look);
            let end = self.size_at_right(c, q, *bytes, most, "", look);
            let (dir, name) = path.rsplit_once('\\').unwrap_or(("", path));
            let (cr, cg, cb) = map::hue(name, false);
            c.fill(Rect { left: q.left + 10.0, top: q.top + 13.0, right: q.left + 20.0, bottom: q.top + 23.0 }, 3.0, rgba(cr, cg, cb, 1.0));
            let half = q.left + 28.0 + (end - q.left - 28.0) * 0.48;
            c.text(crate::lang::keep(name), &look.body, Rect { left: q.left + 28.0, top: q.top + 7.0, right: half, bottom: q.bottom }, look.text);
            c.text(crate::lang::keep(dir), &look.small, Rect { left: half + 10.0, top: q.top + 8.0, right: end, bottom: q.bottom }, look.sub);
            self.hits.push((Rect { top: q.top.max(r.top), bottom: q.bottom.min(r.bottom), ..q }, Hit::DiskRow(i)));
        }
        self.big = all;
        self.map = Some(root);
    }

    /// Equal files, group by group. A tick chooses a copy for the Recycle Bin; one of each group always stays.
    fn paint_twins(&mut self, c: &Canvas, r: Rect, look: &Look) {
        use std::sync::atomic::Ordering::Relaxed;
        let line = Rect { left: r.left + 16.0, top: r.top + 14.0, right: r.right - 16.0, bottom: r.top + 40.0 };
        let Some(groups) = self.twins.take() else {
            let (n, all) = (twins::READ.load(Relaxed), twins::TOTAL.load(Relaxed));
            let part = (n as f64 * 100.0 / all.max(1) as f64).min(99.0);
            return c.text(&format!("Comparing files that have the same size: {part:.0}%"), &look.body, line, look.sub);
        };
        // At the bottom: what happened or what there is, and the buttons.
        let foot = Rect { left: r.left + 14.0, top: r.bottom - 44.0, right: r.right - 12.0, bottom: r.bottom - 14.0 };
        let (n, bytes) = twins::chosen(&groups);
        let mut x = foot.right;
        let mut button = |s: &mut Self, label: &str, h: Hit, strong: bool| {
            let w = c.text_w(label, &look.btn) + 24.0;
            let q = Rect { left: x - w, top: foot.top, right: x, bottom: foot.bottom };
            let hot = s.hover == h;
            let on_accent = view::on_accent(s.accent);
            c.fill(q, 6.0, if strong { s.accent } else if hot { look.hot } else { look.quiet });
            c.text(label, &look.btn, q, if strong { on_accent } else { look.text });
            s.hits.push((q, h));
            x = q.left - 8.0;
        };
        if self.recycling {
            c.text("Moving to the Recycle Bin\u{2026}", &look.body, Rect { top: foot.top + 5.0, ..foot }, look.sub);
        } else if !groups.is_empty() {
            if n > 0 {
                button(self, &format!("Move to the Recycle Bin: {} ({})", crate::lang::tr(&how_many(n)), scan::fmt_bytes(bytes)), Hit::TwinsGo, true);
                button(self, "Select none", Hit::TwinsNone, false);
            }
            button(self, "Select extra copies", Hit::TwinsExtra, false);
            let spare: u64 = groups.iter().map(twins::Group::spare).sum();
            let say = if self.disk.said.is_empty() { format!("{} could be free", scan::fmt_bytes(spare)) } else { self.disk.said.clone() };
            c.text(&say, &look.small, Rect { left: foot.left, top: foot.top + 6.0, right: x - 6.0, bottom: foot.bottom }, look.sub);
        }
        let r = Rect { bottom: foot.top - 8.0, ..r };
        let l = twins::rows(&groups, &self.disk.filter);
        if l.is_empty() {
            c.text(if groups.is_empty() { "No file of 1 MB or more is here twice" } else { "Nothing found" }, &look.body, line, look.sub);
        }
        c.set_clip(Some(r));
        let icon = Font::new("Segoe Fluent Icons", 11.0, 400, true, self.scale);
        for (i, y) in self.seen(c, r, l.len()) {
            let g = &groups[l[i].0];
            let q = Rect { left: r.left + 8.0, top: y, right: r.right - 8.0, bottom: y + ROW - 2.0 };
            let Some(f) = l[i].1.and_then(|k| g.files.get(k)) else {
                let size = format!("{} \u{d7} {}", g.files.len(), scan::fmt_bytes(g.bytes));
                let w = c.text_w(&size, &look.body) + 2.0;
                c.text(&size, &look.body, Rect { left: q.right - 14.0 - w, top: q.top + 9.0, right: q.right - 14.0, bottom: q.bottom }, look.text);
                let name = g.files[0].path.rsplit('\\').next().unwrap_or("");
                c.text(crate::lang::keep(name), &look.body, Rect { left: q.left + 10.0, top: q.top + 9.0, right: q.right - 26.0 - w, bottom: q.bottom }, look.text);
                continue;
            };
            self.row_back(c, q, Hit::DiskRow(i), look);
            let bounds = |a: Rect| Rect { top: a.top.max(r.top), bottom: a.bottom.min(r.bottom), ..a };
            self.hits.push((bounds(q), Hit::DiskRow(i)));
            let tick = Rect { left: q.left + 18.0, top: q.top + 7.0, right: q.left + 36.0, bottom: q.top + 25.0 };
            if f.marked {
                c.fill(tick, 4.0, self.accent);
                c.text("\u{E73E}", &icon, tick, view::on_accent(self.accent));
            } else {
                c.stroke(tick, 4.0, if self.hover == Hit::TwinMark(i) { look.text } else { look.sub }, 1.0);
            }
            self.hits.push((bounds(Rect { right: q.left + 46.0, ..q }), Hit::TwinMark(i)));
            c.text(crate::lang::keep(&f.path), &look.small, Rect { left: q.left + 48.0, top: q.top + 8.0, right: q.right - 14.0, bottom: q.bottom }, if f.marked { look.sub } else { look.text });
        }
        c.set_clip(None);
        self.twins = Some(groups);
    }

    /// The comparison starts when somebody wants to see it: it reads the contents of files.
    pub(super) fn start_twins(&mut self) {
        use std::sync::atomic::Ordering::SeqCst;
        if self.disk.view != View::Twins || self.map.is_none() || self.twins.is_some() || self.twins_busy {
            return;
        }
        self.twins_busy = true;
        let sizes = std::mem::take(&mut self.same);
        let (out, raw, gen) = (Arc::clone(&self.twins_out), self.hwnd.0 as usize, MAP_GEN.load(SeqCst));
        std::thread::spawn(move || {
            // SAFETY: only changes this thread: comparing must not slow down what the user is doing.
            unsafe {
                use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN};
                let _ = SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN);
            }
            let got = twins::find(&sizes, &|| MAP_GEN.load(SeqCst) == gen);
            if MAP_GEN.load(SeqCst) == gen {
                if let Ok(mut g) = out.lock() {
                    *g = Some((gen, got));
                }
                // SAFETY: a window that is gone makes the call fail.
                let _ = unsafe { PostMessageW(Some(HWND(raw as *mut _)), WM_TWINS, WPARAM(0), LPARAM(0)) };
            }
        });
        // SAFETY: timer of our own window.
        unsafe { SetTimer(Some(self.hwnd), T_MAP, 400, None) };
    }

    /// The user agreed: the chosen copies go to the Recycle Bin.
    pub(super) fn recycle_twins(&mut self) {
        let Some(groups) = self.twins.clone().filter(|_| !self.recycling) else { return };
        self.recycling = true;
        self.disk.said.clear();
        let (out, raw, dry) = (Arc::clone(&self.gone_out), self.hwnd.0 as usize, self.dry_run);
        std::thread::spawn(move || {
            let asked = twins::chosen(&groups).0;
            let go = twins::may_go(&groups);
            if !dry {
                // In portions, so that one file that is in use does not hold up all others.
                for some in go.chunks(50) {
                    if aether_shell_core::files::file_ops::recycle_paths(HWND::default(), some, false).is_err() {
                        for one in some.iter().filter(|p| std::path::Path::new(p).exists()) {
                            let _ = aether_shell_core::files::file_ops::recycle_paths(HWND::default(), std::slice::from_ref(one), false);
                        }
                    }
                }
            }
            let gone = go.iter().filter(|p| !std::path::Path::new(p).exists()).count() as u64;
            if let Ok(mut g) = out.lock() {
                *g = Some((gone, asked - gone.min(asked)));
            }
            // SAFETY: a window that is gone makes the call fail.
            let _ = unsafe { PostMessageW(Some(HWND(raw as *mut _)), WM_TWINS, WPARAM(1), LPARAM(0)) };
        });
    }

    /// News from the two threads above.
    pub(super) fn twins_news(&mut self) {
        if let Some((_, g)) = self.twins_out.lock().ok().and_then(|mut g| g.take()).filter(|g| g.0 == MAP_GEN.load(std::sync::atomic::Ordering::SeqCst)) {
            (self.twins, self.twins_busy) = (Some(g), false);
        }
        if let Some((gone, stayed)) = self.gone_out.lock().ok().and_then(|mut g| g.take()) {
            self.recycling = false;
            if let Some(g) = &mut self.twins {
                twins::tidy(g);
            }
            self.big.retain(|f| f.0 < twins::SMALLEST || std::path::Path::new(&f.1).exists());
            self.disk.said = if stayed == 0 {
                format!("In the Recycle Bin: {}", crate::lang::tr(&how_many(gone)))
            } else {
                format!("In the Recycle Bin: {}. Left alone, because they are in use or were changed: {stayed}", crate::lang::tr(&how_many(gone)))
            };
        }
    }

    /// What the user is asked before anything is moved.
    pub(super) fn twins_question(&self) -> Option<String> {
        let (n, bytes) = twins::chosen(self.twins.as_ref()?);
        (n > 0 && !self.recycling).then(|| format!("Move {} ({}) to the Recycle Bin? One copy of each file stays where it is.", crate::lang::tr(&how_many(n)), scan::fmt_bytes(bytes)))
    }

    fn kinds_seen(&self) -> Vec<Kind> {
        let f = self.disk.filter.to_lowercase();
        self.kinds.iter().filter(|k| k.ext.contains(f.trim_start_matches('.'))).cloned().collect()
    }

    fn paint_kinds(&mut self, c: &Canvas, r: Rect, look: &Look) {
        let l = self.kinds_seen();
        if l.is_empty() {
            self.nothing(c, r, look);
        }
        let whole = self.map.as_ref().map_or(1, |m| m.bytes);
        c.set_clip(Some(r));
        for (i, y) in self.seen(c, r, l.len()) {
            let q = Rect { left: r.left + 8.0, top: y, right: r.right - 8.0, bottom: y + ROW - 2.0 };
            self.row_back(c, q, Hit::DiskRow(i), look);
            let end = self.size_at_right(c, q, l[i].bytes, whole, &how_many(l[i].files), look);
            let (cr, cg, cb) = map::hue(&format!("x.{}", l[i].ext), false);
            c.fill(Rect { left: q.left + 10.0, top: q.top + 13.0, right: q.left + 20.0, bottom: q.top + 23.0 }, 3.0, rgba(cr, cg, cb, 1.0));
            let ext = format!(".{}", l[i].ext);
            let name = if l[i].ext.is_empty() { "Without an ending" } else { crate::lang::keep(&ext) };
            c.text(name, &look.body, Rect { left: q.left + 28.0, top: q.top + 7.0, right: end, bottom: q.bottom }, look.text);
            self.hits.push((Rect { top: q.top.max(r.top), bottom: q.bottom.min(r.bottom), ..q }, Hit::DiskRow(i)));
        }
    }

    fn grown_seen(&self) -> Vec<Change> {
        let f = self.disk.filter.to_lowercase();
        self.grown.1.iter().filter(|g| g.path.to_lowercase().contains(&f)).cloned().collect()
    }

    fn paint_grown(&mut self, c: &Canvas, r: Rect, look: &Look) {
        let line = Rect { left: r.left + 16.0, top: r.top + 8.0, right: r.right - 16.0, bottom: r.top + 32.0 };
        let Some(at) = self.grown.0 else {
            return c.text("This is the first reading. From tomorrow on you can see here what became larger.", &look.small, line, look.sub);
        };
        c.text(&format!("Compared with the reading from {}", growth::ago(at)), &look.small, line, look.sub);
        let r = Rect { top: r.top + 28.0, ..r };
        let l = self.grown_seen();
        if l.is_empty() {
            let q = Rect { left: r.left + 16.0, top: r.top + 12.0, right: r.right - 16.0, bottom: r.top + 38.0 };
            return c.text("No larger change", &look.body, q, look.text);
        }
        let most = l.iter().map(|g| g.by().unsigned_abs()).max().unwrap_or(1);
        c.set_clip(Some(r));
        for (i, y) in self.seen(c, r, l.len()) {
            let (g, more) = (&l[i], l[i].by() >= 0);
            let q = Rect { left: r.left + 8.0, top: y, right: r.right - 8.0, bottom: y + ROW - 2.0 };
            self.row_back(c, q, Hit::DiskRow(i), look);
            let size = format!("{} {}", if more { "+" } else { "\u{2212}" }, scan::fmt_bytes(g.by().unsigned_abs()));
            let right = q.right - 14.0;
            c.text(&size, &look.body, Rect { left: right - c.text_w(&size, &look.body) - 2.0, top: q.top + 7.0, right, bottom: q.bottom }, look.text);
            // To the right of the middle: more; to the left: less.
            let (mid, half) = (right - 150.0, 48.0);
            let w = (g.by().unsigned_abs() as f64 / most as f64) as f32 * half;
            c.fill(Rect { left: mid - half, top: q.top + 16.0, right: mid + half, bottom: q.top + 20.0 }, 2.0, look.quiet);
            let (a, b, tone) = if more { (mid, mid + w.max(2.0), rgba(226, 130, 70, 1.0)) } else { (mid - w.max(2.0), mid, rgba(76, 175, 120, 1.0)) };
            c.fill(Rect { left: a, top: q.top + 16.0, right: b, bottom: q.top + 20.0 }, 2.0, tone);
            let now = match g.before {
                None => "new".to_string(),
                Some(_) if g.now == 0 => "gone or small now".to_string(),
                Some(_) => scan::fmt_bytes(g.now),
            };
            let end = mid - half - 14.0;
            let nw = c.text_w(&now, &look.small) + 2.0;
            c.text(&now, &look.small, Rect { left: end - nw, top: q.top + 8.0, right: end, bottom: q.bottom }, look.sub);
            c.text(crate::lang::keep(&g.path), &look.body, Rect { left: q.left + 10.0, top: q.top + 7.0, right: end - nw - 12.0, bottom: q.bottom }, look.text);
            self.hits.push((Rect { top: q.top.max(r.top), bottom: q.bottom.min(r.bottom), ..q }, Hit::DiskRow(i)));
        }
    }

    /// The list that is shown, as a table other programs can open: (suggested file name, contents).
    pub(super) fn disk_table(&self) -> Option<(String, String)> {
        let root = self.map.as_ref()?;
        let q = |s: &str| format!("\"{}\"", s.replace('"', "\"\""));
        let mut t = String::from("\u{feff}");
        let f = &self.disk.filter;
        let name = match self.disk.view {
            View::Boxes | View::Twins => return None,
            View::Folders => {
                t += "Bytes,Files,Path\r\n";
                for l in lines(root, &self.disk.open, f) {
                    if let Some(n) = map::at(root, &l.way) {
                        t += &format!("{},{},{}\r\n", n.bytes, n.files, q(&map::path(root, &l.way).to_string_lossy()));
                    }
                }
                "Folders.csv"
            }
            View::Files => {
                t += "Bytes,Path\r\n";
                files(&self.big, f).iter().for_each(|(b, p)| t += &format!("{b},{}\r\n", q(p)));
                "Largest files.csv"
            }
            View::Kinds => {
                t += "Kind,Bytes,Files\r\n";
                self.kinds_seen().iter().for_each(|k| t += &format!("{},{},{}\r\n", q(&k.ext), k.bytes, k.files));
                "Kinds of files.csv"
            }
            View::Grown => {
                t += "Change in bytes,Bytes now,Path\r\n";
                self.grown_seen().iter().for_each(|g| t += &format!("{},{},{}\r\n", g.by(), g.now, q(&g.path)));
                "What grew.csv"
            }
        };
        Some((name.into(), t))
    }

    /// A click in the tab. `Some` = show this file or folder in File Explorer.
    pub(super) fn disk_click(&mut self, h: Hit) -> Option<PathBuf> {
        self.hover = Hit::None;
        match h {
            Hit::DiskView(v) => {
                self.disk.view = v;
                self.disk.top = 0.0;
                self.disk.filter.clear();
                self.disk.said.clear();
                self.start_twins();
            }
            Hit::TwinMark(i) if !self.recycling => {
                let filter = self.disk.filter.clone();
                let groups = self.twins.as_mut()?;
                let (g, k) = twins::rows(groups, &filter).into_iter().nth(i)?;
                self.disk.said = if groups[g].mark(k?) { String::new() } else { "One copy of each file always stays".into() };
            }
            Hit::TwinsExtra | Hit::TwinsNone if !self.recycling => {
                let filter = self.disk.filter.clone();
                self.disk.said.clear();
                let groups = self.twins.as_mut()?;
                let mut seen: Vec<usize> = twins::rows(groups, &filter).into_iter().map(|r| r.0).collect();
                seen.dedup();
                for g in seen {
                    if h == Hit::TwinsExtra {
                        groups[g].mark_extra();
                    } else {
                        groups[g].files.iter_mut().for_each(|f| f.marked = false);
                    }
                }
            }
            Hit::DiskClear => self.disk.filter.clear(),
            Hit::DiskRow(i) => match self.disk.view {
                View::Folders => {
                    let root = self.map.as_ref()?;
                    let line = lines(root, &self.disk.open, &self.disk.filter).into_iter().nth(i)?;
                    let n = map::at(root, &line.way)?;
                    if n.folder && !n.kids.is_empty() && self.disk.filter.is_empty() {
                        if !self.disk.open.remove(&line.way) {
                            self.disk.open.insert(line.way);
                        }
                    } else {
                        return Some(map::path(root, &line.way));
                    }
                }
                View::Files => return files(&self.big, &self.disk.filter).get(i).map(|f| PathBuf::from(&f.1)),
                View::Kinds => {
                    let k = self.kinds_seen().into_iter().nth(i)?;
                    self.disk.view = View::Files;
                    self.disk.top = 0.0;
                    self.disk.filter = if k.ext.is_empty() { String::new() } else { format!(".{}", k.ext) };
                }
                View::Grown => {
                    let g = self.grown_seen().into_iter().nth(i).filter(|g| g.now > 0)?;
                    return Some(PathBuf::from(&self.map.as_ref()?.name).join(g.path));
                }
                View::Twins => {
                    let groups = self.twins.as_ref()?;
                    let (g, k) = twins::rows(groups, &self.disk.filter).into_iter().nth(i)?;
                    return groups[g].files.get(k?).map(|f| PathBuf::from(&f.path));
                }
                View::Boxes => {}
            },
            _ => {}
        }
        None
    }

    /// Typing filters the list. `true` = something changed.
    pub(super) fn disk_type(&mut self, ch: char) -> bool {
        if self.tab != Tab::Map || self.disk.view == View::Boxes {
            return false;
        }
        match ch {
            '\u{8}' => {
                self.disk.filter.pop();
            }
            c if c.is_control() || self.disk.filter.chars().count() >= 60 || (c == ' ' && self.disk.filter.is_empty()) => return false,
            c => self.disk.filter.push(c),
        }
        self.disk.top = 0.0;
        true
    }
}

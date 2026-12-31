//! What the pages of System Tools have in common: buttons, a list at the left, everything about the chosen entry at the
//! right, and typing to search. Slow work is done beside, so the window never waits.

use super::rgba;
use crate::canvas::{Canvas, Color, Font, Rect};
use crate::lang::keep;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

/// A worker has something for the page that is shown.
pub const WM_NEWS: u32 = WM_APP + 21;
pub const ROW: f32 = 40.0;

/// What a page wants the window to do after a click, once nothing is borrowed any more.
pub enum Ask {
    Nothing,
    /// A question before something is done: title, text, and what is asked for when the answer is yes.
    Sure(String, String, u32),
    /// A line of text: title, what it is for, what is there now, and the number to come back with.
    Text(String, String, String, u32),
    /// Show a file or folder in File Explorer.
    Show(std::path::PathBuf),
    /// Choose a `.reg` file; its place comes back with this number.
    Open(u32),
    /// Choose a `.inf` driver file; its path comes back with this number.
    OpenInf(u32),
    /// Choose a folder (e.g. for driver backup); its path comes back with this number.
    PickFolder(u32),
    /// Open this window again with administrator rights.
    Admin,
    Copy(String),
    /// Save a text: suggested name, contents.
    Save(String, String),
}

pub trait Tool {
    /// The page was opened, or everything is to be read again.
    fn open(&mut self, news: News);
    fn paint(&mut self, ui: &mut Ui, r: Rect);
    fn click(&mut self, id: u32) -> Ask;
    /// The answer to `Ask::Sure` (empty) or `Ask::Text`.
    fn answer(&mut self, id: u32, text: &str) -> Ask;
    /// Something came from a worker.
    fn news(&mut self);
    /// What was typed for the search. `true` = the page searches.
    fn typed(&mut self, _text: &str) -> bool {
        false
    }
    /// Whether what was typed goes away with this click, because another list is shown.
    fn forgets(&self, _id: u32) -> bool {
        false
    }
    /// What a right click on the chosen row offers: text, what it does, and whether it can be done now.
    fn menu(&self) -> Vec<(&'static str, u32, bool)> {
        Vec::new()
    }
    /// Names the list that is shown; when it is another one, it begins at its top.
    fn list(&self) -> String {
        String::new()
    }
    fn step(&mut self, _by: i32) {}
    fn status(&self) -> String;
}

/// Tells the window that there is something new.
#[derive(Clone, Copy)]
pub struct News(pub isize);

impl News {
    pub fn tell(self) {
        // SAFETY: a window that is gone makes the call fail.
        let _ = unsafe { PostMessageW(Some(HWND(self.0 as *mut _)), WM_NEWS, WPARAM(0), LPARAM(0)) };
    }
}

pub struct Ui<'a> {
    pub c: &'a Canvas,
    pub hits: Vec<(Rect, u32)>,
    pub hover: Option<u32>,
    pub text: Color,
    pub sub: Color,
    pub quiet: Color,
    pub hot: Color,
    pub line: Color,
    pub accent: Color,
    pub scale: f32,
    pub typed: String,
    /// Scroll positions of the list and of the part at the right; the page gives the heights back.
    pub scroll: [f32; 2],
    pub tall: [f32; 2],
    head: Font,
    bold: Font,
    body: Font,
    small: Font,
    btn: Font,
    icon: Font,
}

impl<'a> Ui<'a> {
    #[allow(clippy::too_many_arguments)]
    pub fn new(c: &'a Canvas, dark: bool, accent: Color, scale: f32, hover: Option<u32>, scroll: [f32; 2], typed: &str) -> Self {
        let on = |a: f32| if dark { rgba(255, 255, 255, a) } else { rgba(0, 0, 0, a * 0.7) };
        let f = |name: &str, px: f32, w: i32, mid: bool| Font::new(name, px, w, mid, scale);
        Self {
            c,
            hits: Vec::new(),
            hover,
            text: if dark { rgba(245, 245, 248, 1.0) } else { rgba(24, 24, 28, 1.0) },
            sub: if dark { rgba(170, 174, 184, 1.0) } else { rgba(92, 96, 106, 1.0) },
            quiet: on(0.07),
            hot: on(0.14),
            line: on(0.10),
            accent,
            scale,
            typed: typed.to_string(),
            scroll,
            tall: [0.0; 2],
            head: f("Segoe UI Variable Display", 16.0, 600, false),
            bold: f("Segoe UI Variable Text", 12.5, 600, false),
            body: f("Segoe UI Variable Text", 12.0, 400, false),
            small: f("Segoe UI Variable Text", 11.0, 400, false),
            btn: f("Segoe UI Variable Text", 12.0, 600, true),
            icon: f("Segoe Fluent Icons", 12.0, 400, true),
        }
    }

    pub fn on_accent(&self) -> Color {
        if self.accent.r * 0.3 + self.accent.g * 0.59 + self.accent.b * 0.11 > 0.6 { rgba(20, 20, 24, 1.0) } else { rgba(255, 255, 255, 1.0) }
    }

    /// A button at `x`; returns where the next one goes.
    pub fn button(&mut self, label: &str, x: f32, y: f32, id: u32, on: bool) -> f32 {
        let r = Rect { left: x, top: y, right: x + self.c.text_w(label, &self.btn) + 24.0, bottom: y + 28.0 };
        let fill = if on { self.accent } else if self.hover == Some(id) { self.hot } else { self.quiet };
        self.c.fill(r, 6.0, fill);
        self.c.text(label, &self.btn, r, if on { self.on_accent() } else { self.text });
        self.hits.push((r, id));
        r.right + 6.0
    }

    /// Buttons that go on in the next row when there is no more room. Returns the y below them.
    pub fn buttons(&mut self, left: f32, right: f32, y: f32, all: &[(&str, u32, bool)]) -> f32 {
        let (mut x, mut y) = (left, y);
        for (label, id, on) in all {
            // An empty label sets groups apart.
            if label.is_empty() {
                x += 12.0;
                continue;
            }
            if x > left && x + self.c.text_w(label, &self.btn) + 24.0 > right {
                x = left;
                y += 34.0;
            }
            x = self.button(label, x, y, *id, *on);
        }
        y + 34.0
    }

    /// The box that shows what was typed.
    pub fn find(&mut self, left: f32, right: f32, y: f32, hint: &str) {
        if right - left < 80.0 {
            return;
        }
        let r = Rect { left, top: y, right, bottom: y + 28.0 };
        self.c.stroke(r, 6.0, self.line, 1.0);
        self.c.text("\u{E721}", &self.icon, Rect { right: left + 28.0, ..r }, self.sub);
        let inside = Rect { left: left + 30.0, top: y + 5.0, right: right - 8.0, bottom: y + 28.0 };
        let end = if self.typed.is_empty() { 0.0 } else { self.c.text_w(keep(&self.typed), &self.body) };
        self.c.text_cursor((inside.left + end).min(inside.right), y + 4.0, y + 24.0);
        if self.typed.is_empty() {
            self.c.text(hint, &self.body, inside, self.sub);
        } else {
            self.c.text(keep(&self.typed), &self.body, inside, self.text);
            let x = (inside.left + self.c.text_w(keep(&self.typed), &self.body) + 1.5).min(inside.right);
            self.c.fill(Rect { left: x, top: y + 6.0, right: x + 1.2, bottom: y + 22.0 }, 0.0, self.accent);
        }
    }

    /// The rows of the list that can be seen. `n` rows, each `ROW` high; the numbers of the hits begin at `first`.
    pub fn rows(&mut self, r: Rect, n: usize, chosen: Option<usize>, first: u32) -> Vec<(usize, Rect)> {
        self.tall[0] = n as f32 * ROW + 8.0 - (r.bottom - r.top);
        self.scroll[0] = self.scroll[0].clamp(0.0, self.tall[0].max(0.0));
        let at = self.c.glide(2, self.scroll[0]);
        let from = (at / ROW) as usize;
        let mut out = Vec::new();
        for i in from..n {
            let y = r.top + 4.0 + i as f32 * ROW - at;
            if y >= r.bottom {
                break;
            }
            let q = Rect { left: r.left + 4.0, top: y, right: r.right - 4.0, bottom: y + ROW - 2.0 };
            let id = first + i as u32;
            if chosen == Some(i) || self.hover == Some(id) {
                self.c.fill(q, 6.0, if chosen == Some(i) { self.hot } else { self.quiet });
            }
            if chosen == Some(i) {
                self.c.fill(Rect { left: q.left + 1.0, top: q.top + 10.0, right: q.left + 4.0, bottom: q.bottom - 10.0 }, 1.5, self.accent);
            }
            self.hits.push((Rect { top: q.top.max(r.top), bottom: q.bottom.min(r.bottom), ..q }, id));
            out.push((i, q));
        }
        out
    }

    /// Two lines in a row: what it is, and something about it. `own` = names that are not translated.
    pub fn two(&self, q: Rect, dot: Color, title: &str, more: &str, right: &str, own: bool) {
        self.c.fill(Rect { left: q.left + 12.0, top: q.top + 15.0, right: q.left + 20.0, bottom: q.top + 23.0 }, 4.0, dot);
        let w = if right.is_empty() { 0.0 } else { self.c.text_w(right, &self.small) + 14.0 };
        let end = q.right - 10.0;
        if w > 0.0 {
            self.c.text(right, &self.small, Rect { left: end - w + 10.0, top: q.top + 12.0, right: end + 2.0, bottom: q.bottom }, self.sub);
        }
        // One line alone stands in the middle.
        let up = if more.is_empty() { 11.0 } else { 3.0 };
        let t = Rect { left: q.left + 30.0, top: q.top + up, right: end - w, bottom: q.top + up + 18.0 };
        self.c.text(if own { keep(title) } else { title }, &self.bold, t, self.text);
        self.c.text(keep(more), &self.small, Rect { top: q.top + 20.0, bottom: q.bottom, ..t }, self.sub);
    }

    pub fn note(&self, r: Rect, s: &str) {
        self.c.text(s, &self.body, Rect { left: r.left + 16.0, top: r.top + 14.0, right: r.right - 12.0, bottom: r.top + 36.0 }, self.sub);
    }

    /// The part at the right, written from top to bottom.
    pub fn page(&mut self, r: Rect) -> Pen {
        // A card: lighter than the ground, dark or light.
        let light = self.text.r < 0.5;
        self.c.fill(r, 8.0, rgba(255, 255, 255, if light { 0.72 } else { 0.055 }));
        self.c.stroke(r, 8.0, self.line, 1.0);
        self.c.set_clip(Some(r));
        self.scroll[1] = self.scroll[1].max(0.0);
        let off = self.c.glide(3, self.scroll[1]);
        Pen { r: Rect { left: r.left + 16.0, right: r.right - 14.0, ..r }, y: r.top + 12.0 - off, off }
    }
    pub fn page_end(&mut self, p: Pen) {
        self.tall[1] = p.y + p.off - p.r.bottom + 12.0;
        self.scroll[1] = self.scroll[1].min(self.tall[1].max(0.0));
        self.c.set_clip(None);
    }
    pub fn title(&self, p: &mut Pen, s: &str) {
        for l in self.wrap(s, &self.head, p.r.right - p.r.left).iter().take(3) {
            self.c.text(keep(l), &self.head, Rect { top: p.y, bottom: p.y + 24.0, ..p.r }, self.text);
            p.y += 23.0;
        }
        p.y += 4.0;
    }
    /// A long text as it is. `own` = not ours to translate.
    pub fn long(&self, p: &mut Pen, s: &str, own: bool) {
        let shown = if own { s.to_string() } else { crate::lang::tr(s).into_owned() };
        for l in shown.lines().take(400).flat_map(|l| self.wrap(l, &self.body, p.r.right - p.r.left)) {
            if p.y > p.r.top - 20.0 && p.y < p.r.bottom {
                self.c.text(keep(&l), &self.body, Rect { top: p.y, bottom: p.y + 19.0, ..p.r }, self.text);
            }
            p.y += 18.0;
        }
        p.y += 8.0;
    }
    /// A name and its value.
    pub fn fact(&self, p: &mut Pen, name: &str, value: &str, own: bool) {
        if value.is_empty() {
            return;
        }
        self.c.text(name, &self.small, Rect { top: p.y, bottom: p.y + 17.0, ..p.r }, self.sub);
        p.y += 16.0;
        self.long(p, value, own);
    }

    /// Lines that fit, broken between words, or inside one that is too long (paths, numbers).
    pub fn wrap(&self, s: &str, f: &Font, w: f32) -> Vec<String> {
        // Drawing rounds to whole pixels: a line that fits by a hair would end in dots.
        wrap(s, w - 2.0, &|t| self.c.text_w(keep(t), f))
    }
}

pub struct Pen {
    pub r: Rect,
    pub y: f32,
    /// How far it is scrolled right now.
    off: f32,
}

pub fn wrap(s: &str, w: f32, wide: &dyn Fn(&str) -> f32) -> Vec<String> {
    let mut out = Vec::new();
    let mut line = String::new();
    for word in s.split_inclusive([' ', '\\', ',', ';']) {
        if !line.is_empty() && wide(&format!("{line}{}", word.trim_end())) > w {
            out.push(std::mem::take(&mut line));
        }
        line.push_str(word);
        while wide(line.trim_end()) > w && line.chars().count() > 1 {
            // Half as often as it takes to fit, then back to the last character that does.
            let chars: Vec<char> = line.chars().collect();
            let (mut lo, mut hi) = (1, chars.len());
            while lo + 1 < hi {
                let mid = (lo + hi) / 2;
                if wide(&chars[..mid].iter().collect::<String>()) > w { hi = mid } else { lo = mid }
            }
            out.push(chars[..lo].iter().collect());
            line = chars[lo..].iter().collect();
        }
    }
    if !line.is_empty() || out.is_empty() {
        out.push(line);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::wrap;

    #[test]
    fn long_texts_are_broken_where_it_reads_well() {
        let wide = |s: &str| s.chars().count() as f32;
        assert_eq!(wrap("one two three", 8.0, &wide), ["one two ", "three"]);
        assert_eq!(wrap("", 8.0, &wide), [""]);
        assert_eq!(wrap("abcdefghij", 4.0, &wide), ["abcd", "efgh", "ij"]);
        assert_eq!(wrap(r"C:\Windows\System32\x.dll", 12.0, &wide), [r"C:\Windows\", r"System32\", "x.dll"]);
        assert!(wrap("w", 0.0, &wide).len() == 1, "ends even without any room");
    }
}

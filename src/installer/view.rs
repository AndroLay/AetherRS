//! The pages of the installer: few words, one button. Draws what is on screen and says where it can be clicked.

use std::cell::RefCell;

use windows::core::{w, Result, PCWSTR};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;

use super::InstallModules;
use crate::lang::tr;
use crate::sky::{at, linear, rgb, Moment, Scene, Sky, Words};

/// The size of the window.
pub const W: f32 = 900.0;
pub const H: f32 = 560.0;
const SCENE: Scene = Scene { left: 0.0, width: W, height: H, kite: (262.0, 292.0), zoom: 1.0, words: Words::Right, morning: false, ground: None };

/// The column with the words.
const X: f32 = 528.0;
const COL: f32 = 316.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    /// Not installed yet.
    Start,
    /// Installed before: bring it up to date.
    Update,
    Options,
    Installing,
    Done,
    /// Running from a temporary folder, nothing installed.
    Trying,
    Confirm,
    Removing,
    Removed,
    Failed,
}

impl Page {
    /// For `--preview=`.
    pub fn named(s: &str) -> Option<Self> {
        Some(match s {
            "start" => Self::Start,
            "update" => Self::Update,
            "options" => Self::Options,
            "installing" => Self::Installing,
            "done" => Self::Done,
            "trying" => Self::Trying,
            "confirm" => Self::Confirm,
            "removing" => Self::Removing,
            "removed" => Self::Removed,
            "failed" => Self::Failed,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    /// The one big button of the page.
    Main,
    Customize,
    TryIt,
    Remove,
    /// To the page before.
    Back,
    Close,
    Minimize,
    Details,
    /// A switch on the options page.
    Switch(u8),
    Language,
    Pick(u8),
}

pub const SWITCHES: u8 = 6;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Style {
    Percent,
    Title,
    Body,
    Button,
    Row,
    Small,
}

#[derive(Clone, Copy, PartialEq)]
enum Look {
    Fill,
    Danger,
}

/// Everything a page needs to know.
pub struct State {
    pub page: Page,
    /// Installed before this start.
    pub again: bool,
    /// The page that failed was the removal.
    pub removing: bool,
    pub mods: InstallModules,
    pub with_windows: bool,
    pub restore_point: bool,
    /// 0..1 as shown.
    pub progress: f32,
    pub error: String,
    pub details: bool,
    /// (code, own name) of every language.
    pub languages: Vec<(String, String)>,
    pub language: usize,
    pub list_open: bool,
    pub hover: Option<Hit>,
    pub pressed: Option<Hit>,
    /// Shown only when the keyboard is used.
    pub focus: Option<Hit>,
    /// 0..1: the page slides in.
    pub entered: f32,
    /// 0..1 per switch: where its knob is.
    pub knobs: [f32; SWITCHES as usize],
    /// 0..1: how much the big button is lit.
    pub lit: f32,
    pub moment: Moment,
}

impl State {
    pub fn on(&self, i: u8) -> bool {
        match i {
            0 => self.mods.island,
            1 => self.mods.widgets,
            2 => self.mods.explorer,
            3 => self.mods.apps,
            4 => self.with_windows,
            _ => self.restore_point,
        }
    }

    pub fn flip(&mut self, i: u8) {
        let on = !self.on(i);
        *match i {
            0 => &mut self.mods.island,
            1 => &mut self.mods.widgets,
            2 => &mut self.mods.explorer,
            3 => &mut self.mods.apps,
            4 => &mut self.with_windows,
            _ => &mut self.restore_point,
        } = on;
    }

    pub fn busy(&self) -> bool {
        matches!(self.page, Page::Installing | Page::Removing)
    }

    /// The headline, also used as the name of the window for screen readers.
    pub fn title(&self) -> &'static str {
        match self.page {
            Page::Start => "Welcome to AetherRS",
            Page::Update => "Update AetherRS",
            Page::Options => "Customize",
            Page::Installing if self.again => "Updating",
            Page::Installing => "Installing",
            Page::Done => "You're all set",
            Page::Trying => "Have a look around",
            Page::Confirm => "Remove AetherRS?",
            Page::Removing => "Removing",
            Page::Removed => "AetherRS is removed",
            Page::Failed => "That didn't work",
        }
    }

    fn words(&self) -> &'static str {
        match self.page {
            Page::Start => "A lighter, calmer desktop for Windows. Ready in a moment.",
            Page::Update => "Your settings and files stay exactly as they are.",
            Page::Done if self.again => "Sign out and back in once to see everything that is new.",
            Page::Done => "AetherRS is ready to fly.",
            Page::Trying => "AetherRS is running, and nothing was installed. If you like it, install it here.",
            Page::Confirm => "Your normal Windows desktop comes back. Your own files stay where they are.",
            Page::Removed => "Your normal Windows desktop is back. Thank you for flying with us.",
            Page::Failed => reason(&self.error),
            Page::Installing | Page::Removing => match self.progress {
                p if p < 0.10 => "Getting ready",
                p if p < 0.86 && self.page == Page::Installing => "Putting everything in place",
                p if p < 0.86 => "Clearing everything away",
                _ => "Almost there",
            },
            Page::Options => "",
        }
    }
}

/// The likely reason in plain words. The exact message is behind "Show details".
pub fn reason(error: &str) -> &'static str {
    let code = error.rsplit("os error ").next().and_then(|e| e.split(')').next()).and_then(|e| e.parse::<u32>().ok());
    match code {
        Some(112 | 39) => "There is not enough free space on this PC. Make some room and try again.",
        Some(5) => "Windows did not allow it. Another program may be protecting the folder.",
        Some(32 | 33) => "A file is still in use. Close all AetherRS windows and try again.",
        _ => "Something got in the way. Please try again.",
    }
}

struct Fonts {
    dw: IDWriteFactory,
    all: Vec<(Style, IDWriteTextFormat)>,
}

pub struct View {
    rt: ID2D1RenderTarget,
    pub sky: Sky,
    fonts: Fonts,
    fill: ID2D1LinearGradientBrush,
    danger: ID2D1LinearGradientBrush,
    bar: ID2D1LinearGradientBrush,
    hits: RefCell<Vec<(D2D_RECT_F, Hit)>>,
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> D2D_RECT_F {
    D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + h }
}

const WHITE: u32 = 0xFFFFFF;
const SOFT: u32 = 0xC9C6DA;

impl View {
    pub fn new(rt: &ID2D1RenderTarget, factory: &ID2D1Factory) -> Result<Self> {
        let dw: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
        let make = |style, size: f32, weight, face: PCWSTR| -> Result<_> {
            let f = unsafe { dw.CreateTextFormat(face, None, weight, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, w!(""))? };
            Ok((style, f))
        };
        let (big, text) = (w!("Segoe UI Variable Display"), w!("Segoe UI Variable Text"));
        let all = vec![
            make(Style::Percent, 76.0, DWRITE_FONT_WEIGHT_LIGHT, big)?,
            make(Style::Title, 31.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, big)?,
            make(Style::Body, 15.0, DWRITE_FONT_WEIGHT_NORMAL, text)?,
            make(Style::Button, 15.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, text)?,
            make(Style::Row, 14.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, text)?,
            make(Style::Small, 12.5, DWRITE_FONT_WEIGHT_NORMAL, text)?,
        ];
        unsafe { rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE) };
        let across = |a, b| linear(rt, at(X, 0.0), at(X + COL, 0.0), &[(0.0, a, 1.0), (1.0, b, 1.0)]);
        Ok(Self {
            sky: Sky::new(rt, factory, SCENE)?,
            fonts: Fonts { dw, all },
            fill: across(0x7B4DF3, 0x2E6AEE)?,
            danger: across(0xC93A55, 0xB02C5E)?,
            bar: linear(rt, at(X, 0.0), at(X + COL, 0.0), &[(0.0, 0x8B63FF, 1.0), (0.6, 0x4C9BFF, 1.0), (1.0, 0x6DEBFB, 1.0)])?,
            hits: RefCell::default(),
            rt: rt.clone(),
        })
    }

    pub fn hits(&self) -> Vec<(D2D_RECT_F, Hit)> {
        self.hits.borrow().clone()
    }

    pub fn hit(&self, x: f32, y: f32) -> Option<Hit> {
        self.hits.borrow().iter().rev().find(|(r, _)| x >= r.left && x < r.right && y >= r.top && y < r.bottom).map(|h| h.1)
    }

    fn layout(&self, s: &str, style: Style, wide: f32, one_line: bool) -> Option<(IDWriteTextLayout, f32, f32)> {
        let units: Vec<u16> = s.encode_utf16().collect();
        let format = &self.fonts.all.iter().find(|f| f.0 == style)?.1;
        unsafe {
            let l = self.fonts.dw.CreateTextLayout(&units, format, if one_line { 4000.0 } else { wide }, 400.0).ok()?;
            if style == Style::Body {
                let _ = l.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, 23.0, 17.5);
            }
            let mut m = DWRITE_TEXT_METRICS::default();
            l.GetMetrics(&mut m).ok()?;
            // A long headline in another language gets smaller instead of being cut.
            if one_line && m.width > wide {
                let whole = DWRITE_TEXT_RANGE { startPosition: 0, length: units.len() as u32 };
                let _ = l.SetFontSize((format.GetFontSize() * wide / m.width * 0.99).max(9.0), whole);
                l.GetMetrics(&mut m).ok()?;
            }
            Some((l, m.width, m.height))
        }
    }

    fn color(&self, c: u32, a: f32) -> &ID2D1SolidColorBrush {
        unsafe { self.sky.solid.SetColor(&rgb(c, a)) };
        &self.sky.solid
    }

    fn put(&self, l: &IDWriteTextLayout, x: f32, y: f32, c: u32, a: f32) {
        unsafe { self.rt.DrawTextLayout(at(x, y), l, self.color(c, a), D2D1_DRAW_TEXT_OPTIONS_NONE) };
    }

    fn round(&self, r: D2D_RECT_F, radius: f32, c: u32, a: f32) {
        unsafe { self.rt.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: radius, radiusY: radius }, self.color(c, a)) };
    }

    fn edge(&self, r: D2D_RECT_F, radius: f32, c: u32, a: f32, thick: f32) {
        unsafe { self.rt.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: radius, radiusY: radius }, self.color(c, a), thick, None) };
    }

    fn lines(&self, p: &[(f32, f32)], thick: f32, c: u32, a: f32) {
        for q in p.windows(2) {
            unsafe { self.rt.DrawLine(at(q[0].0, q[0].1), at(q[1].0, q[1].1), self.color(c, a), thick, None) };
        }
    }

    fn offer(&self, st: &State, r: D2D_RECT_F, h: Hit, radius: f32) {
        self.hits.borrow_mut().push((r, h));
        if st.focus == Some(h) {
            let o = D2D_RECT_F { left: r.left - 3.0, top: r.top - 3.0, right: r.right + 3.0, bottom: r.bottom + 3.0 };
            self.edge(o, radius + 3.0, WHITE, 0.95, 2.0);
        }
    }

    pub fn draw(&self, st: &State) {
        self.hits.borrow_mut().clear();
        self.sky.draw(&st.moment, H);
        // Two passes: first how high the page is, then drawn in the middle of the window.
        let high = self.page(st, 0.0, 0.0, false);
        let e = st.entered.clamp(0.0, 1.0);
        self.page(st, ((H - high) * 0.5 + 6.0).round() + (1.0 - e) * 14.0, e, true);
        self.frame(st);
    }

    /// Draws the page from `y` down and returns how high it is.
    fn page(&self, st: &State, top: f32, a: f32, show: bool) -> f32 {
        let mut y = top;
        if st.page == Page::Options {
            return self.options(st, top, a, show);
        }
        if st.busy() {
            let p = format!("{}%", (st.progress * 100.0).round() as u32);
            if let Some((l, _, h)) = self.layout(&p, Style::Percent, COL, true) {
                if show {
                    self.put(&l, X - 4.0, y, WHITE, a);
                }
                y += h - 6.0;
            }
        }
        if let Some((l, _, h)) = self.layout(&tr(st.title()), if st.busy() { Style::Button } else { Style::Title }, COL, true) {
            if show {
                self.put(&l, X, y, WHITE, a);
            }
            y += h + if st.busy() { 2.0 } else { 8.0 };
        }
        if let Some((l, _, h)) = self.layout(&tr(st.words()), Style::Body, COL, false) {
            if show {
                self.put(&l, X, y, SOFT, a);
            }
            y += h;
        }
        if st.busy() {
            y += 20.0;
            if show {
                self.round(rect(X, y, COL, 6.0), 3.0, WHITE, 0.13 * a);
                let r = D2D1_ROUNDED_RECT { rect: rect(X, y, (COL * st.progress).max(6.0), 6.0), radiusX: 3.0, radiusY: 3.0 };
                unsafe {
                    self.bar.SetOpacity(a);
                    self.rt.FillRoundedRectangle(&r, &self.bar);
                }
            }
            return y + 6.0 - top;
        }
        if st.page == Page::Failed && st.details {
            y += 10.0;
            // The message comes from Windows or names a file: shown as it is.
            if let Some((l, _, h)) = self.layout(&st.error, Style::Small, COL - 24.0, false) {
                if show {
                    self.round(rect(X, y, COL, h + 18.0), 8.0, WHITE, 0.07 * a);
                    self.put(&l, X + 12.0, y + 9.0, SOFT, a);
                }
                y += h + 18.0;
            }
        }
        y += 26.0;
        let (label, look) = match st.page {
            Page::Start | Page::Trying => ("Install", Look::Fill),
            Page::Update => ("Update", Look::Fill),
            Page::Done => ("Open AetherRS", Look::Fill),
            Page::Confirm => ("Remove", Look::Danger),
            Page::Failed => ("Try again", Look::Fill),
            _ => ("Close", Look::Fill),
        };
        self.button(st, y, label, look, a, show);
        y += 48.0 + 16.0;
        let links: &[(&str, Hit)] = match st.page {
            Page::Start => &[("Customize", Hit::Customize), ("Try it first", Hit::TryIt)],
            Page::Update => &[("Customize", Hit::Customize), ("Remove AetherRS", Hit::Remove)],
            Page::Done | Page::Trying => &[("Close", Hit::Close)],
            Page::Confirm => &[("Keep AetherRS", Hit::Back)],
            Page::Failed if st.details => &[("Hide details", Hit::Details)],
            Page::Failed => &[("Show details", Hit::Details)],
            _ => &[],
        };
        let mut x = X;
        for &(s, h) in links {
            if let Some((l, w, high)) = self.layout(&tr(s), Style::Body, COL, true) {
                if show {
                    let on = st.hover == Some(h);
                    self.offer(st, rect(x - 6.0, y - 4.0, w + 12.0, high + 8.0), h, 5.0);
                    self.put(&l, x, y, if on { WHITE } else { SOFT }, a);
                    if on {
                        self.lines(&[(x, y + high - 0.5), (x + w, y + high - 0.5)], 1.0, WHITE, 0.6 * a);
                    }
                }
                x += w + 26.0;
            }
        }
        y + if links.is_empty() { -16.0 } else { 22.0 } - top
    }

    fn button(&self, st: &State, y: f32, label: &str, look: Look, a: f32, show: bool) {
        if !show {
            return;
        }
        let r = rect(X, y, COL, 48.0);
        let down = st.pressed == Some(Hit::Main) && st.hover == Some(Hit::Main);
        let brush = if look == Look::Danger { &self.danger } else { &self.fill };
        unsafe {
            if look == Look::Fill {
                self.sky.halo(X + COL * 0.5, y + 34.0, COL * 0.62, 46.0, (0.30 + 0.35 * st.lit) * a);
            }
            brush.SetOpacity(a);
            self.rt.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: 10.0, radiusY: 10.0 }, brush);
        }
        if down {
            self.round(r, 10.0, 0x000000, 0.20 * a);
        } else {
            self.round(r, 10.0, WHITE, 0.10 * st.lit * a);
        }
        self.edge(D2D_RECT_F { left: r.left + 0.5, top: r.top + 0.5, right: r.right - 0.5, bottom: r.bottom - 0.5 }, 9.5, WHITE, 0.20 * a, 1.0);
        self.offer(st, r, Hit::Main, 10.0);
        if let Some((l, w, h)) = self.layout(&tr(label), Style::Button, COL - 32.0, true) {
            self.put(&l, X + (COL - w) * 0.5, y + (48.0 - h) * 0.5 - 0.5, WHITE, a);
        }
    }

    fn options(&self, st: &State, top: f32, a: f32, show: bool) -> f32 {
        const ROW: f32 = 47.0;
        const ROWS: [(&str, &str); SWITCHES as usize] = [
            ("Aether Island", "Music and quick news at the top of the screen"),
            ("Widgets", "Weather, calendar and more on the desktop"),
            ("File Explorer", "Tabs, tags and a fast search"),
            ("Apps", "Photos, Notepad, Calculator and more"),
            ("Start with Windows", "AetherRS is there as soon as you sign in"),
            ("Restore point", "Needs administrator rights"),
        ];
        let mut y = top;
        if let Some((l, _, h)) = self.layout(&tr(st.title()), Style::Title, COL - 40.0, true) {
            if show {
                let r = rect(X - 6.0, y + (h - 34.0) * 0.5, 34.0, 34.0);
                if st.hover == Some(Hit::Back) {
                    self.round(r, 8.0, WHITE, 0.10 * a);
                }
                let (cx, cy) = (X + 11.0, r.top + 17.0);
                self.lines(&[(cx + 3.0, cy - 6.0), (cx - 3.0, cy), (cx + 3.0, cy + 6.0)], 1.8, WHITE, a);
                self.offer(st, r, Hit::Back, 8.0);
                self.put(&l, X + 38.0, y, WHITE, a);
            }
            y += h + 10.0;
        }
        for (i, (name, about)) in ROWS.iter().enumerate() {
            let n = i as u8;
            if i == 4 {
                if show {
                    self.lines(&[(X, y + 5.0), (X + COL, y + 5.0)], 1.0, WHITE, 0.12 * a);
                }
                y += 11.0;
            }
            if show {
                let r = rect(X - 10.0, y, COL + 20.0, ROW - 1.0);
                if st.hover == Some(Hit::Switch(n)) {
                    self.round(r, 8.0, WHITE, 0.07 * a);
                }
                self.offer(st, r, Hit::Switch(n), 8.0);
                if let Some((l, ..)) = self.layout(&tr(name), Style::Row, COL - 60.0, true) {
                    self.put(&l, X, y + 5.0, WHITE, a);
                }
                if let Some((l, ..)) = self.layout(&tr(about), Style::Small, COL - 60.0, true) {
                    self.put(&l, X, y + 24.0, SOFT, 0.9 * a);
                }
                self.switch(X + COL - 40.0, y + (ROW - 22.0) * 0.5 - 0.5, st.knobs[i], a);
            }
            y += ROW;
        }
        y += 16.0;
        self.button(st, y, if st.again { "Update" } else { "Install" }, Look::Fill, a, show);
        y + 48.0 - top
    }

    fn switch(&self, x: f32, y: f32, k: f32, a: f32) {
        let r = rect(x + 0.5, y + 0.5, 39.0, 21.0);
        self.round(r, 10.5, 0x7B55F5, k * a);
        self.edge(r, 10.5, WHITE, 0.50 * (1.0 - k) * a, 1.2);
        let c = D2D1_ELLIPSE { point: at(x + 11.0 + 18.0 * k, y + 11.0), radiusX: 5.5 + 1.5 * k, radiusY: 5.5 + 1.5 * k };
        unsafe { self.rt.FillEllipse(&c, self.color(WHITE, (0.70 + 0.30 * k) * a)) };
    }

    /// The buttons of the window and the languages.
    fn frame(&self, st: &State) {
        let busy = st.busy();
        for (h, x) in [(Hit::Minimize, W - 92.0), (Hit::Close, W - 46.0)] {
            let r = rect(x, 0.0, 46.0, 38.0);
            let off = busy && h == Hit::Close;
            let on = st.hover == Some(h) && !off;
            if on {
                unsafe { self.rt.FillRectangle(&r, self.color(if h == Hit::Close { 0xC42B3C } else { WHITE }, if h == Hit::Close { 1.0 } else { 0.10 })) };
            }
            let (cx, cy, c) = (x + 23.0, 19.0, if off { 0.25 } else { 0.85 });
            if h == Hit::Close {
                self.lines(&[(cx - 5.0, cy - 5.0), (cx + 5.0, cy + 5.0)], 1.2, WHITE, c);
                self.lines(&[(cx - 5.0, cy + 5.0), (cx + 5.0, cy - 5.0)], 1.2, WHITE, c);
            } else {
                self.lines(&[(cx - 5.0, cy + 0.5), (cx + 5.0, cy + 0.5)], 1.2, WHITE, c);
            }
            if !off {
                self.offer(st, D2D_RECT_F { left: r.left + 3.0, top: 4.0, right: r.right - 3.0, bottom: r.bottom - 1.0 }, h, 3.0);
                if let Some(last) = self.hits.borrow_mut().last_mut() {
                    last.0 = r;
                }
            }
        }
        if busy || st.languages.len() < 2 {
            return;
        }
        let Some((_, name)) = st.languages.get(st.language) else { return };
        let Some((l, w, h)) = self.layout(name, Style::Small, 170.0, true) else { return };
        let r = rect(W - 104.0 - w - 54.0, 5.0, w + 54.0, 28.0);
        if st.hover == Some(Hit::Language) || st.list_open {
            self.round(r, 7.0, WHITE, 0.10);
        }
        self.offer(st, r, Hit::Language, 7.0);
        self.globe(r.left + 17.0, 19.0);
        self.put(&l, r.left + 31.0, 19.0 - h * 0.5, WHITE, 0.85);
        let (cx, cy) = (r.right - 13.0, 19.0);
        self.lines(&[(cx - 3.5, cy - 1.5), (cx, cy + 2.0), (cx + 3.5, cy - 1.5)], 1.2, WHITE, 0.7);
        if st.list_open {
            const ROW: f32 = 34.0;
            let wide = 210.0;
            let b = rect(r.right - wide, 38.0, wide, ROW * st.languages.len() as f32 + 10.0);
            self.round(D2D_RECT_F { left: b.left - 1.0, top: b.top + 4.0, right: b.right + 1.0, bottom: b.bottom + 7.0 }, 12.0, 0x000000, 0.35);
            self.round(b, 10.0, 0x1B1930, 1.0);
            self.edge(b, 10.0, WHITE, 0.14, 1.0);
            // Under the list nothing can be clicked.
            self.hits.borrow_mut().push((b, Hit::Language));
            for (i, (_, name)) in st.languages.iter().enumerate() {
                let h = Hit::Pick(i as u8);
                let q = rect(b.left + 5.0, b.top + 5.0 + ROW * i as f32, wide - 10.0, ROW);
                if st.hover == Some(h) {
                    self.round(q, 6.0, WHITE, 0.10);
                }
                self.offer(st, q, h, 6.0);
                if let Some((l, _, high)) = self.layout(name, Style::Row, wide - 60.0, true) {
                    self.put(&l, q.left + 12.0, q.top + (ROW - high) * 0.5, WHITE, if i == st.language { 1.0 } else { 0.78 });
                }
                if i == st.language {
                    let (x, y) = (q.right - 20.0, q.top + ROW * 0.5);
                    self.lines(&[(x - 5.0, y), (x - 1.5, y + 3.5), (x + 5.5, y - 4.0)], 1.8, 0xFF9A7C, 1.0);
                }
            }
        }
    }

    fn globe(&self, x: f32, y: f32) {
        let ring = |rx: f32| D2D1_ELLIPSE { point: at(x, y), radiusX: rx, radiusY: 6.5 };
        unsafe {
            self.rt.DrawEllipse(&ring(6.5), self.color(WHITE, 0.85), 1.1, None);
            self.rt.DrawEllipse(&ring(2.8), self.color(WHITE, 0.85), 1.0, None);
        }
        self.lines(&[(x - 6.5, y), (x + 6.5, y)], 1.0, WHITE, 0.85);
    }
}

#[cfg(test)]
mod tests {
    use crate::sky;
    use super::*;
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Gdi::*;

    const PAGES: [&str; 10] = ["start", "update", "options", "installing", "done", "trying", "confirm", "removing", "removed", "failed"];

    fn state(page: Page, again: bool) -> State {
        let languages = vec![("en".to_string(), "English".to_string()), ("id".to_string(), "Bahasa Indonesia".to_string())];
        State {
            page, again, removing: false, mods: InstallModules::default(), with_windows: false, restore_point: false, progress: 0.5,
            error: "Failed (os error 112)".into(), details: true, languages, language: 0, list_open: false, hover: None, pressed: None,
            focus: None, entered: 1.0, knobs: [1.0; SWITCHES as usize], lit: 0.0,
            moment: Moment { time: 1.0, wind: 2.0, height: 0.5, dim: 0.0, glow: 0.0 },
        }
    }

    /// Every page can be drawn, fits into the window, and has its button.
    #[test]
    fn every_page_is_whole() {
        let f = sky::factory().unwrap();
        let (dc_rt, rt) = sky::on_dc(&f, true).unwrap();
        unsafe {
            let dc = CreateCompatibleDC(None);
            let screen = GetDC(None);
            let bmp = CreateCompatibleBitmap(screen, W as i32, H as i32);
            ReleaseDC(None, screen);
            let old = SelectObject(dc, bmp.into());
            dc_rt.BindDC(dc, &RECT { left: 0, top: 0, right: W as i32, bottom: H as i32 }).unwrap();
            let view = View::new(&rt, &f).unwrap();
            for name in PAGES {
                let st = state(Page::named(name).unwrap(), false);
                rt.BeginDraw();
                view.draw(&st);
                rt.EndDraw(None, None).unwrap();
                let hits = view.hits();
                assert_eq!(hits.iter().any(|h| h.1 == Hit::Main), !st.busy(), "{name}");
                assert_eq!(hits.iter().any(|h| h.1 == Hit::Close && h.0.top == 0.0), !st.busy(), "{name}: no closing in the middle of the work");
                assert!(hits.iter().all(|(r, _)| r.left >= 0.0 && r.top >= 0.0 && r.right <= W && r.bottom <= H), "{name} is too big");
            }
            SelectObject(dc, old);
            let _ = DeleteObject(bmp.into());
            let _ = DeleteDC(dc);
        }
    }

    /// Every text of the installer is in every language file.
    #[test]
    fn every_text_is_translated() {
        let mut all: Vec<String> = Vec::new();
        for name in PAGES {
            for again in [false, true] {
                let mut st = state(Page::named(name).unwrap(), again);
                for p in [0.0, 0.5, 0.9] {
                    st.progress = p;
                    all.extend([st.title().to_string(), st.words().to_string()]);
                }
            }
        }
        all.extend(["(os error 5)", "(os error 32)", ""].map(|e| reason(e).to_string()));
        // The labels of buttons, links and switches stand in this file as ("label", ...
        let own = include_str!("view.rs").split("mod tests").next().unwrap();
        for part in own.split("(\"").skip(1) {
            let Some((label, rest)) = part.split_once('"') else { continue };
            if (rest.starts_with(", Hit::") || rest.starts_with(", Look::") || rest.starts_with(", \"")) && !label.contains("Aether Island") {
                all.push(label.to_string());
                if let Some(about) = rest.strip_prefix(", \"").and_then(|r| r.split_once('"')) {
                    all.push(about.0.to_string());
                }
            }
        }
        assert!(all.len() > 60, "{}", all.len());
        for (code, text) in [
            ("de", include_str!("../../lang/de.txt")), ("es", include_str!("../../lang/es.txt")), ("id", include_str!("../../lang/id.txt")),
            ("pt-BR", include_str!("../../lang/pt-BR.txt")), ("ru", include_str!("../../lang/ru.txt")), ("zh-CN", include_str!("../../lang/zh-CN.txt")),
        ] {
            for t in all.iter().filter(|t| !t.is_empty()) {
                assert!(text.lines().any(|l| l.starts_with(&format!("{t} = "))), "{code}: {t}");
            }
        }
    }
}

//! What all parts of the window draw with. Drawing something that can be used also remembers its place, for the mouse, the
//! keyboard and screen readers.

use std::borrow::Cow;

use aether_core::lang::tr;
use aether_ui::widgets::draw_button;
use aether_ui::{ButtonKind, Color, DrawCtx, FontSpec, IconId, Rect, TextAlign, ThemeTokens};

use super::form::What;
use aether_shell_core::agenda::List;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Day,
    Week,
    Month,
    Year,
}

/// What can be made in the window for something new.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Event,
    Task,
    Focus,
}

/// Something in the window that can be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    Today,
    Previous,
    Next,
    View(View),
    NewEvent,
    Settings,
    Search,
    /// Which of what was found.
    Found(usize),
    /// The menu of the window, and what is in it.
    Menu,
    Import,
    Export,
    /// Months of the small calendar.
    MonthBefore,
    MonthAfter,
    /// A day in the small calendar.
    SmallDay(i64),
    /// A month of the year, 1 to 12.
    OfYear(u8),
    /// The same in the view of a year: it opens the month.
    OpenMonth(u8),
    YearDay(i64),
    ShowCalendar(usize),
    EditCalendar(usize),
    AddCalendar,
    /// A day in the big picture.
    Day(i64),
    /// Which of the times shown.
    Event(usize),
    /// Its lower edge, to make it longer or shorter.
    End(usize),
    /// The circle of a task among the times shown.
    Done(usize),
    More(i64),
    OpenDay(i64),
    /// Free time on a day, from and until.
    Free(i64, i64),
    Undo,
    /// Around a small window in the window.
    Outside,
    Close,
    // In forms.
    Field(u16),
    PickDay,
    PickLastDay,
    Pick(i64),
    AllDay,
    Open(What),
    Choose(usize),
    Remind(usize),
    Color(usize),
    Delete,
    Save,
    OpenLink,
    // Tasks.
    /// The panel comes or goes.
    Tasks,
    List(List),
    /// Which of the tasks.
    Task(usize),
    Tick(usize),
    ClearDone,
    /// Which of the first events of tomorrow.
    Soon(usize),
    Length(usize),
    High,
    /// It has a time, or not.
    Planned,
    /// What a new one shall be.
    Kind(Kind),
}

impl Hit {
    /// For screen readers, when only a picture is on it.
    pub fn name(self) -> Cow<'static, str> {
        tr(match self {
            Hit::Previous => "Previous",
            Hit::Next => "Next",
            Hit::MonthBefore => "Previous month",
            Hit::MonthAfter => "Next month",
            Hit::Search => "Search",
            Hit::Menu => "More options",
            Hit::EditCalendar(_) => "Edit calendar",
            Hit::NewEvent => "New event",
            Hit::Close | Hit::Outside => "Close",
            Hit::Color(_) => "Color",
            Hit::Tasks => "Tasks",
            Hit::Planned => "Planned",
            _ => "",
        })
    }
}

/// Far away from everything.
const NOWHERE: (f32, f32) = (-1e6, -1e6);

pub struct Painter<'a> {
    pub dc: &'a DrawCtx,
    pub th: &'a ThemeTokens,
    /// Everything that can be used, the topmost last.
    pub hits: Vec<(Rect, Hit)>,
    /// The first one that isn't covered by a small window.
    pub layer: usize,
    /// Only what is in here can be used.
    pub clip: Option<Rect>,
    pointer: (f32, f32),
    waiting: (f32, f32),
}

pub const MIDDLE: FontSpec = FontSpec::body().aligned(TextAlign::Center);
pub const SMALL_MIDDLE: FontSpec = FontSpec::small().aligned(TextAlign::Center);
pub const SMALL_SEMI_MIDDLE: FontSpec = FontSpec { weight: 600, ..SMALL_MIDDLE };

impl<'a> Painter<'a> {
    /// `covers`: so many small windows will be drawn on top.
    pub fn new(dc: &'a DrawCtx, th: &'a ThemeTokens, pointer: (f32, f32), covers: bool) -> Self {
        let now = if covers { NOWHERE } else { pointer };
        Self { dc, th, hits: Vec::new(), layer: 0, clip: None, pointer: now, waiting: pointer }
    }

    /// From here on a small window is drawn. `last`: the mouse is in this one.
    pub fn cover(&mut self, last: bool) {
        self.layer = self.hits.len();
        self.clip = None;
        self.pointer = if last { self.waiting } else { NOWHERE };
    }

    /// This place can be used. True: the mouse is there.
    pub fn hit(&mut self, r: Rect, hit: Hit) -> bool {
        let r = self.clip.map_or(r, |c| {
            let (x, y) = (r.x.max(c.x), r.y.max(c.y));
            Rect::new(x, y, r.right().min(c.right()) - x, r.bottom().min(c.bottom()) - y)
        });
        if r.w <= 0.0 || r.h <= 0.0 {
            return false;
        }
        self.hits.push((r, hit));
        r.contains(self.pointer.0, self.pointer.1)
    }

    pub fn text(&self, text: &str, r: Rect, font: FontSpec, color: Color) {
        self.dc.draw_text(text, r, font, color);
    }

    pub fn button(&mut self, r: Rect, label: &str, icon: Option<IconId>, kind: ButtonKind, hit: Hit) {
        let hot = self.hit(r, hit);
        draw_button(self.dc, self.th, r, &tr(label), icon, kind, hot, false, false);
    }

    /// One of several that stand beside each other, or a switch that looks like one.
    pub fn choice(&mut self, r: Rect, label: &str, on: bool, hit: Hit) {
        let hot = self.hit(r, hit);
        let th = self.th;
        let rad = th.radius_control.min(r.h * 0.5);
        let (back, ink, font) = if on {
            (if hot { th.accent_hover } else { th.accent }, th.accent_ink, SMALL_SEMI_MIDDLE)
        } else {
            (if hot { th.pill_hover } else { th.pill_bg }, if hot { th.text_primary } else { th.text_secondary }, SMALL_MIDDLE)
        };
        self.dc.fill_rounded(r, rad, back);
        if on {
            self.dc.stroke_rounded(r, rad, th.accent_ink.with_alpha(0.18), 1.0);
        } else if hot {
            self.dc.stroke_rounded(r, rad, th.card_border, 1.0);
        }
        self.text(label, r, font, ink);
    }

    /// The circle in front of a task.
    pub fn tick(&self, x: f32, y: f32, radius: f32, done: bool, hot: bool) {
        let th = self.th;
        if done {
            self.dc.fill_circle(x, y, radius, th.accent);
            self.dc.draw_icon(IconId::Check, Rect::new(x - radius * 0.55, y - radius * 0.55, radius * 1.1, radius * 1.1), th.accent_ink);
        } else {
            self.dc.stroke_circle(x, y, radius - 0.5, if hot { th.accent } else { th.text_muted }, 1.5);
        }
    }

    /// Where the keyboard is.
    pub fn ring(&self, focus: Option<Hit>) {
        if let Some((r, _)) = focus.and_then(|f| self.hits[self.layer.min(self.hits.len())..].iter().find(|(_, h)| *h == f)) {
            let r = Rect::new(r.x - 1.0, r.y - 1.0, r.w + 2.0, r.h + 2.0);
            self.dc.stroke_rounded(r, self.th.radius_control, self.th.focus_ring, 2.0);
        }
    }

    /// The frame of a small window, and everything behind it a little darker.
    pub fn window(&mut self, r: Rect, all: Rect, dim: bool) {
        if dim {
            self.dc.fill_rect(all, Color::rgba(8, 10, 16, if self.th.dark { 0.55 } else { 0.30 }));
        }
        self.hits.push((all, Hit::Outside));
        let radius = self.th.radius_card;
        self.dc.fill_rounded(Rect::new(r.x - 3.0, r.y + 4.0, r.w + 6.0, r.h + 5.0), radius + 3.0, Color::rgba(0, 0, 0, 0.28));
        self.dc.fill_rounded(r, radius, self.panel());
        self.dc.stroke_rounded(r, radius, self.th.glass_border, 1.0);
    }

    /// The color of small windows, without anything shining through.
    pub fn panel(&self) -> Color {
        self.th.glass_bg.over(self.th.bg_bottom)
    }

    /// The color of the ground in a text field there.
    pub fn ground(&self) -> Color {
        ground(self.th)
    }

    /// The color of an event as a surface and as a line.
    pub fn colors(&self, color: u32, strong: bool) -> (Color, Color) {
        let c = Color::rgb((color >> 16) as u8, (color >> 8) as u8, color as u8);
        let much = match (self.th.dark, strong) {
            (true, true) => 0.62,
            (true, false) => 0.30,
            (false, true) => 0.38,
            (false, false) => 0.20,
        };
        (c.with_alpha(much), c)
    }
}

pub fn ground(th: &ThemeTokens) -> Color {
    th.input_bg.over(th.glass_bg.over(th.bg_bottom))
}

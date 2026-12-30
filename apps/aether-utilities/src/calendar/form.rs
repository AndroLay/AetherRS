//! The small windows in the window: the form of an event, the form of a calendar, the list of a day, and what an event of a
//! link says.

use aether_core::lang::tr;
use aether_ical::Entry;
use aether_shell_core::agenda::draft::{clock, time_typed, OTHER, REPEAT};
use aether_shell_core::agenda::{Calendar, Draft, LINKED};
use aether_ui::widgets::draw_toggle;
use aether_ui::{ButtonKind, Color, Field, FontSpec, IconId, Rect, Size, ThemeTokens};

use super::data::{Of, Shown};
use super::drag::{self, Moved};
use super::files::{self, Import};
use super::find::{self, Find};
use super::paint::{ground, Hit, Kind, Painter};
use super::side::{small_month, Small, SMALL_HIGH};
use super::when::{self, Form as As};
use super::tasks::{self, TaskForm};
use super::{month, App};

pub const TITLE: u16 = 1;
pub const FROM: u16 = 2;
pub const UNTIL: u16 = 3;
pub const PLACE: u16 = 4;
pub const NOTES: u16 = 5;
pub const NAME: u16 = 6;

pub const LENGTHS: [i64; 8] = [15, 30, 45, 60, 90, 120, 180, 240];
const REMIND: [&str; 4] = ["At the start", "10m before", "1h before", "1d before"];
/// Colors for calendars. They can be told apart in the dark and in the light.
pub const COLORS: [u32; 8] = [0x2B_A6B4, 0x5B_6EE1, 0x9A_63D6, 0xE0_6C5C, 0xE0_A33A, 0x4F_A862, 0xD6_5A97, 0x7D_86A8];

/// Something to choose from a list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    Repeat,
    Calendar,
    Length,
}

/// What stands on top of a form.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Open {
    List(What),
    /// `last`: for the last day. The month that is shown.
    Days { last: bool, month: i64 },
}

/// The form of an event.
pub struct EventForm {
    pub draft: Draft,
    pub first: Draft,
    pub old: Option<Entry>,
    /// The times as they are typed.
    pub from: String,
    pub until: String,
    pub open: Option<Open>,
    pub error: Option<&'static str>,
    /// Delete was chosen for a series: only this one, or all?
    pub which: bool,
}

/// The form of a calendar.
pub struct CalendarForm {
    /// None: a new one.
    pub id: Option<String>,
    pub name: String,
    pub color: u32,
    /// Delete was chosen once.
    pub sure: bool,
    pub error: Option<&'static str>,
}

pub enum Over {
    None,
    /// All events of a day, beside this place.
    Day(i64, Rect),
    /// An event that can only be read.
    Event(Shown),
    Form(Box<EventForm>),
    Calendar(CalendarForm),
    Task(Box<TaskForm>),
    /// One time of a series was put somewhere else.
    Moved(Box<Moved>),
    Find(Box<Find>),
    /// What stands behind the three dots.
    Menu,
    Import(Box<Import>),
}

impl EventForm {
    pub fn new(draft: Draft, old: Option<Entry>) -> Self {
        let (from, until) = (clock(draft.from), clock(draft.until));
        Self { first: draft.clone(), draft, old, from, until, open: None, error: None, which: false }
    }

    /// Something else was typed in a field. True: the end has moved along with the beginning.
    pub fn typed(&mut self, id: u16, text: String) -> bool {
        self.error = None;
        match id {
            TITLE => self.draft.title = text,
            PLACE => self.draft.place = text,
            NOTES => self.draft.notes = text,
            FROM => {
                self.from = text;
                if let Some(from) = time_typed(&self.from) {
                    let long = self.draft.minutes();
                    self.draft.from = from.into();
                    if long > 0 {
                        self.last(long);
                        return true;
                    }
                }
            }
            UNTIL => {
                self.until = text;
                if let Some(until) = time_typed(&self.until) {
                    self.draft.until = until.into();
                }
            }
            _ => {}
        }
        false
    }

    /// It takes so long from its beginning on.
    pub fn last(&mut self, minutes: i64) {
        self.draft.lasts(minutes);
        self.until = clock(self.draft.until);
    }

    pub fn entry(&self) -> Result<Entry, &'static str> {
        if !self.draft.all_day && (time_typed(&self.from).is_none() || time_typed(&self.until).is_none()) {
            return Err("Type the time like 14:30");
        }
        self.draft.entry(self.old.as_ref(), &self.first)
    }
}

/// Where the parts of the event form are.
struct Places {
    window: Rect,
    title: Rect,
    day: Rect,
    from: Rect,
    until: Rect,
    last: Rect,
    all_day: Rect,
    length: Rect,
    repeat: Rect,
    calendar: Rect,
    place: Rect,
    notes: Rect,
    remind: Rect,
    end: Rect,
}

const LINE: f32 = 36.0;
const GAP: f32 = 10.0;

pub fn middle(size: Size, wide: f32, high: f32) -> Rect {
    let (w, h) = (wide.min(size.w - 16.0), high.min(size.h - 16.0));
    Rect::new(((size.w - w) * 0.5).max(8.0), ((size.h - h) * 0.5).max(8.0), w, h)
}

fn event_places(size: Size) -> Places {
    let window = middle(size, 540.0, 432.0);
    let (x, w) = (window.x + 22.0, window.w - 44.0);
    let line = |i: usize| window.y + 54.0 + (LINE + GAP) * i as f32;
    let half = (w - GAP) * 0.5;
    // Day, from, until, last day.
    let (day, hour) = (w * 0.31, w * 0.155);
    let notes = 74.0;
    let after = line(4) + notes + GAP;
    Places {
        window,
        title: Rect::new(x, line(0), w, LINE),
        day: Rect::new(x, line(1), day, LINE),
        from: Rect::new(x + day + 8.0, line(1), hour, LINE),
        until: Rect::new(x + day + hour + 24.0, line(1), hour, LINE),
        last: Rect::new(x + w - day, line(1), day, LINE),
        all_day: Rect::new(x, line(2), half * 0.58, LINE),
        length: Rect::new(x + half * 0.58 + GAP, line(2), half * 0.42 - GAP, LINE),
        repeat: Rect::new(x + half + GAP, line(2), half, LINE),
        calendar: Rect::new(x, line(3), half, LINE),
        place: Rect::new(x + half + GAP, line(3), half, LINE),
        notes: Rect::new(x, line(4), w, notes),
        remind: Rect::new(x, after, w, LINE),
        end: Rect::new(x, window.bottom() - 52.0, w, 34.0),
    }
}

/// The text in the frame of a field.
fn inner(r: Rect, lines: bool) -> Rect {
    if lines { Rect::new(r.x + 10.0, r.y + 8.0, r.w - 14.0, r.h - 14.0) } else { Rect::new(r.x + 10.0, r.y + 4.0, r.w - 18.0, r.h - 8.0) }
}

/// A list or a month that belongs to a button: under it, or above it when there is no room.
pub fn below(r: Rect, window: Rect, w: f32, h: f32) -> Rect {
    let y = if r.bottom() + 4.0 + h > window.bottom() + 24.0 { (r.y - 4.0 - h).max(4.0) } else { r.bottom() + 4.0 };
    Rect::new(r.x.min(window.right() - w - 8.0), y, w, h)
}

pub fn meet(a: Rect, b: Rect) -> bool {
    a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom()
}

/// Id, frame, text, hint, more than one line.
pub type Typing<'a> = (u16, Rect, &'a str, &'static str, bool);

impl EventForm {
    fn typing(&self, at: &Places) -> Vec<Typing<'_>> {
        let mut all: Vec<Typing> = vec![(TITLE, at.title, &self.draft.title, "Title", false)];
        if !self.draft.all_day {
            all.push((FROM, at.from, &self.from, "From", false));
            all.push((UNTIL, at.until, &self.until, "Until", false));
        }
        all.push((PLACE, at.place, &self.draft.place, "Place", false));
        all.push((NOTES, at.notes, &self.draft.notes, "Notes", true));
        all
    }

    /// The rectangle of what stands on top.
    fn open_at(&self, at: &Places, app: &App) -> Option<Rect> {
        let below = |r: Rect, w: f32, h: f32| below(r, at.window, w, h);
        Some(match self.open? {
            Open::Days { last, .. } => below(if last { at.last } else { at.day }, 232.0, SMALL_HIGH + 16.0),
            Open::List(what) => {
                let r = match what {
                    What::Repeat => at.repeat,
                    What::Calendar => at.calendar,
                    What::Length => at.length,
                };
                below(r, r.w.max(150.0), 10.0 + 28.0 * self.choices(what, app).len() as f32)
            }
        })
    }

    /// What can be chosen, with a color, and which one is.
    pub fn choices(&self, what: What, app: &App) -> Vec<(String, Option<u32>, bool)> {
        match what {
            What::Repeat => {
                let other = (self.first.repeat == REPEAT.len()).then_some(OTHER);
                REPEAT.into_iter().chain(other).enumerate().map(|(i, t)| (tr(t).into_owned(), None, i == self.draft.repeat)).collect()
            }
            What::Length => LENGTHS.into_iter().map(|m| (when::long(m), None, m == self.draft.minutes())).collect(),
            What::Calendar => own(app).map(|(i, c)| (app.calendar_name(i), Some(c.color), c.id == self.draft.calendar)).collect(),
        }
    }

    pub fn choose(&mut self, what: What, i: usize, app_calendars: &[Calendar]) {
        match what {
            What::Repeat => self.draft.repeat = i,
            What::Length => self.last(LENGTHS[i.min(LENGTHS.len() - 1)]),
            What::Calendar => {
                if let Some(c) = app_calendars.iter().filter(|c| c.id != LINKED).nth(i) {
                    self.draft.calendar.clone_from(&c.id);
                }
            }
        }
    }
}

fn own(app: &App) -> impl Iterator<Item = (usize, &Calendar)> {
    app.data.calendars.iter().enumerate().filter(|(_, c)| c.id != LINKED)
}

/// The text fields there are now.
pub fn fields(app: &App, size: Size, th: &ThemeTokens) -> Vec<Field> {
    let field = |(id, r, text, hint, lines): Typing, font: f32| Field {
        id,
        at: inner(r, lines),
        text: text.into(),
        hint: tr(hint).into_owned(),
        lines,
        size: font,
        ink: th.text_primary,
        ground: ground(th),
    };
    match &app.over {
        Over::Form(f) => {
            let at = event_places(size);
            let covered = f.open_at(&at, app);
            // Windows' boxes stand above everything that is drawn.
            f.typing(&at).into_iter().filter(|t| !covered.is_some_and(|c| meet(c, t.1))).map(|t| field(t, if t.0 == TITLE { 15.0 } else { 13.5 })).collect()
        }
        Over::Calendar(c) => vec![field((NAME, calendar_places(size).1, &c.name, "Name", false), 13.5)],
        Over::Find(f) => find::typing(f, size).into_iter().map(|t| field(t, 13.5)).collect(),
        _ => tasks::typing(app, size).into_iter().map(|t| field(t, 13.5)).collect(),
    }
}

/// The frame of a field, and its text for when no box stands there.
pub fn frame(p: &mut Painter, app: &App, (id, r, text, hint, lines): Typing) {
    p.hit(r, Hit::Field(id));
    let on = app.focus == Some(Hit::Field(id));
    let radius = p.th.radius_control;
    p.dc.fill_rounded(r, radius, p.ground());
    p.dc.stroke_rounded(r, radius, if on { p.th.accent } else { p.th.input_border }, if on { 1.5 } else { 1.0 });
    let font = if id == TITLE { FontSpec { size_tenths: 150, ..FontSpec::body() } } else { FontSpec::body() };
    let font = if lines { font.wrapped() } else { font };
    let (text, ink) = if text.is_empty() { (tr(hint).into_owned(), p.th.text_muted) } else { (text.to_string(), p.th.text_primary) };
    p.text(&text, inner(r, lines), font, ink);
}

/// A button that opens something, with an icon in front and a small arrow behind.
pub fn opener(p: &mut Painter, r: Rect, icon: Option<IconId>, color: Option<u32>, text: &str, hit: Hit) {
    let hot = p.hit(r, hit);
    let th = p.th;
    p.dc.fill_rounded(r, th.radius_control, if hot { th.card_hover } else { th.card_bg });
    p.dc.stroke_rounded(r, th.radius_control, th.card_border, 1.0);
    let mut x = r.x + 10.0;
    if let Some(icon) = icon {
        p.dc.draw_icon(icon, Rect::new(x, r.center_y() - 7.0, 14.0, 14.0), th.text_muted);
        x += 22.0;
    }
    if let Some(c) = color {
        p.dc.fill_circle(x + 5.0, r.center_y(), 5.5, p.colors(c, true).1);
        x += 20.0;
    }
    p.text(text, Rect::new(x, r.y, r.right() - 22.0 - x, r.h), FontSpec::body(), th.text_primary);
    p.dc.draw_icon(IconId::ChevronDown, Rect::new(r.right() - 20.0, r.center_y() - 5.0, 10.0, 10.0), th.text_muted);
}

/// Buttons at the lower right, the last one first.
pub fn buttons(p: &mut Painter, r: Rect, all: &[(&str, ButtonKind, Hit)]) -> f32 {
    let mut x = r.right();
    for (label, kind, hit) in all.iter().rev() {
        let wide = (p.dc.measure_text_width(&tr(label), FontSpec::body_semi()) + 32.0).max(84.0);
        x -= wide;
        p.button(Rect::new(x, r.y, wide, r.h), label, None, *kind, *hit);
        x -= 8.0;
    }
    x
}

pub fn head(p: &mut Painter, window: Rect, title: &str) {
    p.text(title, Rect::new(window.x + 22.0, window.y + 14.0, window.w - 80.0, 28.0), FontSpec::heading(), p.th.text_primary);
    p.button(Rect::new(window.right() - 46.0, window.y + 14.0, 28.0, 28.0), "", Some(IconId::Close), ButtonKind::Ghost, Hit::Close);
}

/// What it shall be, where the title of the window would stand.
pub fn kinds(p: &mut Painter, window: Rect, now: Kind, all: &[Kind]) {
    let mut x = window.x + 22.0;
    for kind in all {
        let label = tr(match kind {
            Kind::Event => "Event",
            Kind::Task => "Task",
            Kind::Focus => "Focus time",
        });
        let wide = p.dc.measure_text_width(&label, FontSpec::small()) + 28.0;
        p.choice(Rect::new(x, window.y + 15.0, wide, 27.0), &label, *kind == now, Hit::Kind(*kind));
        x += wide + 6.0;
    }
}

/// Whatever stands in front of the calendar.
pub fn draw(p: &mut Painter, app: &App, size: Size) {
    let all = Rect::new(0.0, 0.0, size.w, size.h);
    match &app.over {
        Over::None => {}
        Over::Form(f) => event_form(p, app, f, size, all),
        Over::Calendar(c) => calendar_form(p, app, c, size, all),
        Over::Day(day, near) => day_list(p, app, *day, *near, size, all),
        Over::Event(t) => details(p, app, t, size, all),
        Over::Task(f) => tasks::form(p, app, f, size, all),
        Over::Moved(m) => drag::question(p, m, size, all),
        Over::Find(f) => find::draw(p, app, f, size, all),
        Over::Menu => find::menu(p, app, size, all),
        Over::Import(i) => files::draw(p, app, i, size, all),
    }
}

fn event_form(p: &mut Painter, app: &App, f: &EventForm, size: Size, all: Rect) {
    let at = event_places(size);
    let th = p.th;
    p.cover(f.open.is_none());
    p.window(at.window, all, true);
    head(p, at.window, "");
    let all_kinds = [Kind::Event, Kind::Focus, Kind::Task];
    // One that is there already can't become a task.
    kinds(p, at.window, if f.draft.focus { Kind::Focus } else { Kind::Event }, if f.old.is_some() { &all_kinds[..2] } else { &all_kinds });
    let typing = f.typing(&at);
    let mut typing = typing.into_iter();
    let title = typing.next();
    title.into_iter().for_each(|t| frame(p, app, t));
    let d = &f.draft;
    opener(p, at.day, None, None, &when::date(d.day, As::Short), Hit::PickDay);
    if d.all_day {
        p.text("–", Rect::new(at.from.x, at.day.y, at.last.x - at.from.x, LINE), super::paint::MIDDLE, th.text_muted);
    } else {
        typing.by_ref().take(2).for_each(|t| frame(p, app, t));
        p.text("–", Rect::new(at.from.right(), at.from.y, at.until.x - at.from.right(), LINE), super::paint::MIDDLE, th.text_muted);
    }
    opener(p, at.last, None, None, &when::date(d.last, As::Short), Hit::PickLastDay);

    let hot = p.hit(at.all_day, Hit::AllDay);
    p.text(&tr("All day"), Rect::new(at.all_day.x + 2.0, at.all_day.y, at.all_day.w - 50.0, LINE), FontSpec::body(), th.text_primary);
    draw_toggle(p.dc, th, Rect::new(at.all_day.right() - 44.0, at.all_day.center_y() - 10.0, 38.0, 20.0), d.all_day, hot);
    if d.all_day {
        p.text(&when::long(d.minutes().max(0)), at.length, super::paint::MIDDLE, th.text_muted);
    } else {
        opener(p, at.length, None, None, &when::long(d.minutes().max(0)), Hit::Open(What::Length));
    }
    opener(p, at.repeat, Some(IconId::Repeat), None, &tr(REPEAT.get(d.repeat).copied().unwrap_or(OTHER)), Hit::Open(What::Repeat));
    let chosen = own(app).find(|(_, c)| c.id == d.calendar).or_else(|| own(app).next());
    let (name, color) = chosen.map_or_else(Default::default, |(i, c)| (app.calendar_name(i), Some(c.color)));
    opener(p, at.calendar, None, color, &name, Hit::Open(What::Calendar));
    typing.for_each(|t| frame(p, app, t));

    let label = tr("Remind me");
    let begin = (p.dc.measure_text_width(&label, FontSpec::body()) + 14.0).min(at.remind.w * 0.3);
    p.text(&label, Rect::new(at.remind.x + 2.0, at.remind.y, begin, LINE), FontSpec::body(), th.text_secondary);
    let one = (at.remind.w - begin) / 4.0;
    for (i, text) in REMIND.into_iter().enumerate() {
        let r = Rect::new(at.remind.x + begin + one * i as f32 + 4.0, at.remind.y + 4.0, one - 4.0, LINE - 8.0);
        p.choice(r, &tr(text), d.remind[i], Hit::Remind(i));
    }

    if f.which {
        p.text(&tr("Delete the event"), Rect::new(at.end.x, at.end.y, at.end.w * 0.4, at.end.h), FontSpec::body(), th.text_primary);
        buttons(p, at.end, &[("Only this one", ButtonKind::Secondary, Hit::Choose(0)), ("The whole series", ButtonKind::Danger, Hit::Choose(1))]);
    } else {
        let left = if f.old.is_some() {
            let wide = (p.dc.measure_text_width(&tr("Delete"), FontSpec::body_semi()) + 32.0).max(80.0);
            p.button(Rect::new(at.end.x, at.end.y, wide, at.end.h), "Delete", None, ButtonKind::Secondary, Hit::Delete);
            at.end.x + wide + 10.0
        } else {
            at.end.x
        };
        let right = buttons(p, at.end, &[("Cancel", ButtonKind::Secondary, Hit::Close), ("Save", ButtonKind::Primary, Hit::Save)]);
        let note = f.error.map(|e| (e, th.danger)).or(d.focus.then_some(("Starts the focus timer", th.text_muted)));
        if let Some((text, ink)) = note {
            p.text(&tr(text), Rect::new(left, at.end.y, right - left, at.end.h), FontSpec::small(), ink);
        }
    }

    let (Some(open), Some(r)) = (f.open, f.open_at(&at, app)) else { return };
    p.cover(true);
    p.window(r, all, false);
    match open {
        Open::Days { last, month } => {
            let small = Small {
                month,
                today: app.today,
                chosen: if last { d.last } else { d.day },
                week_start: app.week_start,
                before: Hit::MonthBefore,
                after: Hit::MonthAfter,
                day: Hit::Pick,
            };
            small_month(p, r.x + 8.0, r.y + 8.0, r.w - 16.0, &small);
        }
        Open::List(what) => {
            for (i, (text, color, chosen)) in f.choices(what, app).into_iter().enumerate() {
                let row = Rect::new(r.x + 5.0, r.y + 5.0 + 28.0 * i as f32, r.w - 10.0, 27.0);
                if p.hit(row, Hit::Choose(i)) {
                    p.dc.fill_rounded(row, 6.0, th.accent_soft);
                }
                let mut x = row.x + 10.0;
                if let Some(c) = color {
                    p.dc.fill_circle(x + 5.0, row.center_y(), 5.0, p.colors(c, true).1);
                    x += 20.0;
                }
                p.text(&text, Rect::new(x, row.y, row.right() - 24.0 - x, row.h), FontSpec::body(), th.text_primary);
                if chosen {
                    p.dc.draw_icon(IconId::Check, Rect::new(row.right() - 20.0, row.center_y() - 6.0, 12.0, 12.0), th.accent);
                }
            }
        }
    }
}

/// Window, name, colors, buttons.
fn calendar_places(size: Size) -> (Rect, Rect, Rect, Rect) {
    let w = middle(size, 400.0, 222.0);
    let (x, wide) = (w.x + 22.0, w.w - 44.0);
    (w, Rect::new(x, w.y + 56.0, wide, LINE), Rect::new(x, w.y + 108.0, wide, 32.0), Rect::new(x, w.bottom() - 52.0, wide, 34.0))
}

fn calendar_form(p: &mut Painter, app: &App, c: &CalendarForm, size: Size, all: Rect) {
    let (window, name, colors, end) = calendar_places(size);
    p.cover(true);
    p.window(window, all, true);
    head(p, window, &tr(if c.id.is_some() { "Edit calendar" } else { "New calendar" }));
    frame(p, app, (NAME, name, &c.name, "Name", false));
    let one = colors.w / COLORS.len() as f32;
    for (i, color) in COLORS.into_iter().enumerate() {
        let r = Rect::new(colors.x + one * i as f32, colors.y, one, colors.h);
        let hot = p.hit(r, Hit::Color(i));
        let line = p.colors(color, true).1;
        p.dc.fill_circle(r.center_x(), r.center_y(), if hot { 12.0 } else { 10.5 }, line);
        if color == c.color {
            p.dc.stroke_circle(r.center_x(), r.center_y(), 14.5, p.th.text_primary, 1.8);
            p.dc.draw_icon(IconId::Check, Rect::new(r.center_x() - 5.0, r.center_y() - 5.0, 10.0, 10.0), Color::rgb(12, 14, 22));
        }
    }
    // The first one and the one for links are always there.
    let mut left = end.x;
    if c.id.as_deref().is_some_and(|id| !id.is_empty() && id != LINKED) {
        let label = if c.sure { "Really delete?" } else { "Delete" };
        let wide = (p.dc.measure_text_width(&tr(label), FontSpec::body_semi()) + 32.0).max(80.0);
        p.button(Rect::new(end.x, end.y, wide, end.h), label, None, if c.sure { ButtonKind::Danger } else { ButtonKind::Secondary }, Hit::Delete);
        left += wide + 10.0;
    }
    let right = buttons(p, end, &[("Cancel", ButtonKind::Secondary, Hit::Close), ("Save", ButtonKind::Primary, Hit::Save)]);
    let note = c.error.or(c.sure.then_some("Its events move to the first calendar"));
    if let Some(note) = note {
        let above = Rect::new(end.x, end.y - 24.0, end.w, 20.0);
        p.text(&tr(note), if left > end.x { above } else { Rect::new(left, end.y, right - left, end.h) }, FontSpec::small(), p.th.text_secondary);
    }
}

fn day_list(p: &mut Painter, app: &App, day: i64, near: Rect, size: Size, all: Rect) {
    const ROW: f32 = 25.0;
    let of_day: Vec<usize> = (0..app.times.len()).filter(|i| app.times[*i].first_day() <= day && app.times[*i].last_day() >= day).collect();
    let most = ((size.h - 150.0) / ROW).max(3.0) as usize;
    let (w, h) = (280.0, 112.0 + ROW * of_day.len().min(most) as f32);
    let x = if near.right() + w + 8.0 < size.w { near.right() + 4.0 } else { (near.x - w - 4.0).max(8.0) };
    let window = Rect::new(x, near.y.min(size.h - h - 8.0).max(8.0), w, h);
    p.cover(true);
    p.window(window, all, false);
    p.text(&when::date(day, As::Brief), Rect::new(window.x + 14.0, window.y + 10.0, w - 60.0, 26.0), FontSpec::body_semi(), p.th.text_primary);
    p.button(Rect::new(window.right() - 38.0, window.y + 9.0, 28.0, 28.0), "", Some(IconId::Close), ButtonKind::Ghost, Hit::Close);
    let tasks = of_day.iter().filter(|i| matches!(app.times[**i].of, Of::Task(_))).count();
    let line = if of_day.is_empty() { tr("Nothing planned").into_owned() } else { tr(&format!("Events: {} · Tasks: {tasks}", of_day.len() - tasks)).into_owned() };
    p.text(&line, Rect::new(window.x + 14.0, window.y + 34.0, w - 28.0, 20.0), FontSpec::small(), p.th.text_muted);
    for (row, i) in of_day.into_iter().take(most).enumerate() {
        let r = Rect::new(window.x + 10.0, window.y + 62.0 + ROW * row as f32, w - 20.0, ROW - 3.0);
        month::event(p, app, r, i, app.times[i].whole_days());
    }
    p.button(Rect::new(window.x + 10.0, window.bottom() - 42.0, w - 20.0, 32.0), "Open this day", None, ButtonKind::Secondary, Hit::OpenDay(day));
}

/// "Thu, 31 Dec 2026, 14:00 – 15:00"
fn hours(t: &Shown) -> String {
    let (a, b) = (t.first_day(), t.last_day());
    match (t.all_day, a == b) {
        (true, true) => when::date(a, As::Short),
        (true, false) => format!("{} – {}", when::date(a, As::Brief), when::date(b, As::Short)),
        (false, true) => format!("{}, {} – {}", when::date(a, As::Short), when::time(t.start), when::time(t.end)),
        (false, false) => format!("{}, {} – {}, {}", when::date(a, As::Brief), when::time(t.start), when::date(b, As::Brief), when::time(t.end)),
    }
}

fn details(p: &mut Painter, app: &App, t: &Shown, size: Size, all: Rect) {
    let Some(e) = app.data.event(t.of) else { return };
    let window = middle(size, 420.0, if e.entry.notes.is_empty() { 220.0 } else { 340.0 });
    p.cover(true);
    p.window(window, all, true);
    head(p, window, &app.title(t.of));
    let th = p.th;
    let (x, wide) = (window.x + 22.0, window.w - 44.0);
    let mut y = window.y + 52.0;
    p.text(&hours(t), Rect::new(x, y, wide, 22.0), FontSpec::body(), th.text_primary);
    y += 24.0;
    if !e.entry.place.is_empty() {
        p.text(&e.entry.place, Rect::new(x, y, wide, 22.0), FontSpec::body(), th.text_secondary);
        y += 24.0;
    }
    p.dc.fill_circle(x + 5.0, y + 11.0, 5.0, p.colors(app.data.color(t.of), true).1);
    p.text(&tr("From a linked calendar. It can't be changed here."), Rect::new(x + 18.0, y, wide - 18.0, 22.0), FontSpec::small(), th.text_muted);
    y += 30.0;
    let notes = Rect::new(x, y, wide, window.bottom() - 62.0 - y);
    if notes.h > 16.0 {
        let dc = p.dc;
        dc.clipped(notes, || dc.draw_text(&e.entry.notes, notes, FontSpec::small().wrapped(), th.text_secondary));
    }
    let end = Rect::new(x, window.bottom() - 48.0, wide, 34.0);
    if link(&e.entry).is_some() {
        buttons(p, end, &[("Close", ButtonKind::Secondary, Hit::Close), ("Open the link", ButtonKind::Primary, Hit::OpenLink)]);
    } else {
        buttons(p, end, &[("Close", ButtonKind::Secondary, Hit::Close)]);
    }
}

/// The page or the meeting that belongs to an event.
pub fn link(e: &Entry) -> Option<String> {
    let all = [e.url.as_str(), &e.place, &e.notes];
    let meeting = all.iter().find_map(|t| aether_ical::extract_meeting_url(t));
    meeting.or_else(|| (e.url.starts_with("https://") || e.url.starts_with("http://")).then(|| e.url.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: i64 = 20_818;

    #[test]
    fn the_end_goes_along_with_the_beginning() {
        let mut f = EventForm::new(Draft::new(DAY, 600), None);
        assert!(f.typed(FROM, "14:30".into()));
        assert_eq!((f.until.as_str(), f.draft.minutes()), ("15:30", 60));
        assert!(f.typed(FROM, "23:30".into()));
        assert_eq!((f.until.as_str(), f.draft.last, f.draft.minutes()), ("00:30", DAY, 60));
        assert!(!f.typed(FROM, "1x".into()));
        assert_eq!(f.entry(), Err("Type the time like 14:30"));
        f.last(1440);
        assert_eq!((f.draft.last, f.draft.minutes()), (DAY + 1, 1440));
    }

    #[test]
    fn every_line_is_inside_the_window() {
        for size in [Size::new(1180.0, 760.0), Size::new(720.0, 480.0)] {
            let at = event_places(size);
            let lines = [at.title, at.day, at.last, at.repeat, at.place, at.notes, at.remind, at.end];
            assert!(lines.windows(2).all(|w| w[1].y >= w[0].y), "{size:?}");
            assert!(lines.iter().all(|r| r.x >= at.window.x && r.right() <= at.window.right() && r.bottom() <= at.window.bottom()), "{size:?}");
            assert!(at.from.x > at.day.right() && at.until.x > at.from.right() && at.last.x > at.until.right());
            assert!(at.remind.bottom() <= at.end.y, "{size:?}");
        }
    }

    #[test]
    fn links_of_events() {
        let e = Entry { url: "https://example.org/a".into(), ..Default::default() };
        assert_eq!(link(&e).as_deref(), Some("https://example.org/a"));
        assert_eq!(link(&Entry { url: "file:///c:/a.exe".into(), ..Default::default() }), None);
    }
}

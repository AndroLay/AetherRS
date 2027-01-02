//! One day or a week, hour by hour.

use aether_core::lang::tr;
use aether_ical::CalDate;
use aether_ui::{FontSpec, IconId, Rect, TextAlign};

use super::drag::What;
use super::layout::{bars, blocks, free, Block};
use super::month::event;
use super::paint::{Hit, Painter, View, SMALL_MIDDLE};
use super::when::{self, Form};
use super::App;

/// The hours stand here.
const GUTTER: f32 = 66.0;
const LANE: f32 = 22.0;
/// At most so many lines for whole days.
const LANES: u8 = 3;
/// Above midnight, so that "0:00" has room.
const ABOVE: f32 = 10.0;
pub const SMALLEST_HOUR: f32 = 48.0;
pub const LARGEST_HOUR: f32 = 96.0;

/// Where the parts of the picture are.
pub struct Places {
    pub first: i64,
    pub days: u8,
    heads: Rect,
    whole: Rect,
    pub hours: Rect,
    pub column: f32,
}

/// First day and number of days in the picture.
pub fn days(app: &App) -> (i64, u8) {
    if app.view == View::Week { (when::week_of(app.day, app.week_start), 7) } else { (app.day, 1) }
}

pub fn places(app: &App, r: Rect) -> Places {
    let (first, days) = days(app);
    let (all, more) = bars_above(app, first, days);
    // "+2 more" stands in the last line.
    let lanes = if more.iter().any(|n| *n > 0) { LANES } else { all.iter().map(|b| b.lane + 1).max().unwrap_or(0) };
    let heads = Rect::new(r.x, r.y, r.w, 52.0);
    let whole = Rect::new(r.x, heads.bottom(), r.w, if lanes > 0 { LANE * f32::from(lanes) + 6.0 } else { 0.0 });
    let hours = Rect::new(r.x, whole.bottom(), r.w, (r.bottom() - whole.bottom()).max(0.0));
    Places { first, days, heads, whole, hours, column: (r.w - GUTTER - 12.0) / f32::from(days) }
}

/// How high the whole day is.
pub fn high(app: &App) -> f32 {
    app.hour * 24.0 + ABOVE * 2.0
}

fn bars_above(app: &App, first: i64, days: u8) -> (Vec<super::layout::Bar>, Vec<u16>) {
    // Those with hours count as nothing here, but their numbers stay the same.
    let long: Vec<_> = app.times.iter().map(|t| if t.whole_days() { *t } else { super::data::Shown { start: i64::MIN / 4, end: i64::MIN / 4, ..*t } }).collect();
    bars(&long, first, days, LANES)
}

impl Places {
    fn x(&self, column: usize) -> f32 {
        self.hours.x + GUTTER + self.column * column as f32
    }

    fn y(&self, app: &App, minute: i64) -> f32 {
        self.hours.y + ABOVE - app.scroll.offset_y + app.hour * minute as f32 / 60.0
    }

    /// The minute at this height, also outside of the picture.
    pub fn minute(&self, app: &App, y: f32) -> f32 {
        (y - self.hours.y - ABOVE + app.scroll.offset_y) * 60.0 / app.hour
    }

    /// The day at a point among the events for whole days.
    pub fn day_above(&self, x: f32, y: f32) -> Option<i64> {
        let column = ((x - self.hours.x - GUTTER) / self.column).floor();
        (self.whole.contains(x, y) && (0.0..f32::from(self.days)).contains(&column)).then_some(self.first + column as i64)
    }

    /// The day and the minute at a point between the hours.
    pub fn at(&self, app: &App, x: f32, y: f32) -> Option<(i64, f32)> {
        let column = ((x - self.hours.x - GUTTER) / self.column).floor();
        if !self.hours.contains(x, y) || column < 0.0 || column >= f32::from(self.days) {
            return None;
        }
        Some((self.first + column as i64, self.minute(app, y)))
    }
}

pub fn draw(p: &mut Painter, app: &App, r: Rect) {
    let th = p.th;
    let at = places(app, r);
    heads(p, app, &at);
    whole_days(p, app, &at);
    p.dc.draw_line(r.x, at.hours.y, r.right(), at.hours.y, th.sidebar_border, 1.0);
    let dc = p.dc;
    p.clip = Some(at.hours);
    dc.clipped(at.hours, || {
        for hour in 0..=24 {
            let y = at.y(app, hour * 60);
            if y < at.hours.y - 10.0 || y > at.hours.bottom() + 10.0 {
                continue;
            }
            p.dc.draw_line(r.x + GUTTER - 6.0, y, r.right(), y, th.sidebar_border, 1.0);
            p.text(&when::time(hour * 60), Rect::new(r.x + 4.0, y - 9.0, GUTTER - 14.0, 18.0), FontSpec::small().aligned(TextAlign::Right), th.text_muted);
        }
        for column in 0..usize::from(at.days) {
            let day = at.first + column as i64;
            if at.days > 1 {
                let x = at.x(column);
                if day == app.today {
                    p.dc.fill_rect(Rect::new(x, at.hours.y, at.column, at.hours.h), th.accent_soft.with_alpha(0.08));
                }
                p.dc.draw_line(x, at.hours.y, x, at.hours.bottom(), th.sidebar_border, 1.0);
            }
            let all = blocks(&app.times, day);
            if at.days == 1 {
                for (from, until) in free(&all) {
                    pause(p, app, &at, day, from, until);
                }
            }
            for b in &all {
                block(p, app, &at, column, b);
            }
        }
        now(p, app, &at);
    });
    p.clip = None;
    app.scroll.draw(p.dc, th, None);
}

/// The names of the days. With one day: its whole week, to change to another.
fn heads(p: &mut Painter, app: &App, at: &Places) {
    let th = p.th;
    let first = when::week_of(app.day, app.week_start);
    let (left, wide) = if at.days == 7 { (at.x(0), at.column) } else { (at.heads.x + 12.0, (at.heads.w - 24.0) / 7.0) };
    for i in 0..7 {
        let day = first + i;
        let r = Rect::new(left + wide * i as f32, at.heads.y, wide, at.heads.h);
        let hot = p.hit(r, if at.days == 7 { Hit::OpenDay(day) } else { Hit::SmallDay(day) });
        let pill = Rect::new(r.center_x() - 25.0, r.y + 3.0, 50.0, r.h - 6.0);
        let (name, number) = if day == app.today {
            p.dc.fill_rounded(pill, 12.0, if hot { th.accent_hover } else { th.accent });
            (th.accent_ink, th.accent_ink)
        } else {
            if day == app.day {
                p.dc.fill_rounded(pill, 12.0, if hot { th.pill_hover } else { th.accent_soft });
                p.dc.stroke_rounded(pill, 12.0, th.accent.with_alpha(0.70), 1.0);
            } else if hot {
                p.dc.fill_rounded(pill, 12.0, th.pill_hover);
                p.dc.stroke_rounded(pill, 12.0, th.card_border, 1.0);
            }
            (if day == app.day || hot { th.text_secondary } else { th.text_muted }, th.text_primary)
        };
        if day == app.day && day == app.today {
            p.dc.stroke_rounded(Rect::new(pill.x - 2.0, pill.y - 2.0, pill.w + 4.0, pill.h + 4.0), 14.0, th.accent, 1.0);
        }
        p.text(&when::date(day, Form::Weekday), Rect::new(pill.x, pill.y + 4.0, pill.w, 16.0), SMALL_MIDDLE, name);
        p.text(&CalDate::from_epoch_days(day).day.to_string(), Rect::new(pill.x, pill.y + 20.0, pill.w, 22.0), FontSpec::body_semi().aligned(TextAlign::Center), number);
    }
}

fn whole_days(p: &mut Painter, app: &App, at: &Places) {
    if at.whole.h <= 0.0 {
        return;
    }
    let r = at.whole;
    p.text(&tr("All day"), Rect::new(r.x + 4.0, r.y, GUTTER - 14.0, LANE), FontSpec::small().aligned(TextAlign::Right), p.th.text_muted);
    let (all, more) = bars_above(app, at.first, at.days);
    for b in &all {
        let (x, end) = (at.x(b.from.into()) + 2.0, at.x(usize::from(b.to) + 1) - 2.0);
        event(p, app, Rect::new(x, r.y + 2.0 + LANE * f32::from(b.lane), end - x, LANE - 3.0), b.of, true);
    }
    for (i, n) in more.iter().enumerate().filter(|(_, n)| **n > 0) {
        let line = Rect::new(at.x(i) + 2.0, r.y + 2.0 + LANE * f32::from(LANES - 1), at.column - 4.0, LANE - 3.0);
        let hot = p.hit(line, Hit::More(at.first + i as i64));
        p.dc.fill_rounded(line, 5.0, if hot { p.th.pill_hover } else { p.th.pill_bg });
        p.text(&tr(&format!("+{n} more")), line, SMALL_MIDDLE, p.th.text_secondary);
    }
}

fn block(p: &mut Painter, app: &App, at: &Places, column: usize, b: &Block) {
    let t = &app.times[b.of];
    let th = p.th;
    let wide = (at.column - 6.0) / f32::from(b.columns);
    let y = at.y(app, b.from);
    let r = Rect::new(at.x(column) + 3.0 + wide * f32::from(b.column), y + 1.0, wide - 3.0, (at.y(app, b.to) - y - 2.0).max(17.0));
    let hot = p.hit(r, Hit::Event(b.of));
    // What is under it doesn't shine through.
    p.dc.fill_rounded(r, 6.0, th.bg_bottom);
    let (surface, line) = p.colors(app.data.color(t.of), hot);
    let task = app.data.task(t.of);
    let done = task.is_some_and(|t| t.done);
    // What is being moved is only a shadow of itself in its old place.
    let moving = app.drag.as_ref().is_some_and(|d| d.on && matches!(d.what, What::Move(i) | What::End(i) if i == b.of));
    p.dc.fill_rounded(r, 6.0, if moving || done { surface.with_alpha(surface.a * 0.45) } else { surface });
    p.dc.stroke_rounded(r, 6.0, line.with_alpha(if hot { 0.78 } else if moving || done { 0.22 } else { 0.40 }), 1.0);
    p.dc.fill_rounded(Rect::new(r.x, r.y + 2.0, 3.5, r.h - 4.0), 1.75, line);
    let ink = if done || moving { th.text_muted } else { th.text_primary };
    // The circle of a task stands beside the first line.
    let mut left = 10.0;
    if task.is_some() {
        let circle = Rect::new(r.x + 3.0, r.y, 25.0, r.h.min(24.0));
        let hot = p.hit(circle, Hit::Done(b.of));
        p.tick(circle.center_x(), circle.center_y(), 7.0_f32.min(circle.h * 0.4), done, hot);
        left = 30.0;
    }
    // The lower edge makes it longer.
    let ends_here = t.end <= (at.first + column as i64 + 1) * 1440;
    if r.h >= 30.0 && ends_here && app.movable(t) {
        let edge = Rect::new(r.x, r.bottom() - 6.0, r.w, 6.0);
        if p.hit(edge, Hit::End(b.of)) {
            p.dc.fill_rounded(Rect::new(r.center_x() - 14.0, r.bottom() - 4.0, 28.0, 2.5), 1.2, line);
        }
    }
    let dc = p.dc;
    dc.clipped(r, || {
        let (x, w) = (r.x + left, r.w - left - 4.0);
        let hours = format!("{} – {}", when::time(t.start), when::time(t.end));
        if r.h < 34.0 {
            let text = if at.days == 1 { format!("{}   {hours}", app.title(t.of)) } else { app.title(t.of) };
            p.text(&text, Rect::new(x, r.y, w, r.h.min(24.0)), FontSpec::small(), ink);
            return;
        }
        p.text(&app.title(t.of), Rect::new(x, r.y + 3.0, w, 18.0), FontSpec::body_semi(), ink);
        p.text(&hours, Rect::new(x, r.y + 20.0, w, 15.0), FontSpec::small(), th.text_secondary);
        let place = app.data.event(t.of).map_or("", |e| if e.entry.place.is_empty() { &e.entry.notes } else { &e.entry.place });
        if let Some(line) = place.lines().next().filter(|_| r.h >= 54.0) {
            p.text(line, Rect::new(x, r.y + 36.0, w, 15.0), FontSpec::small(), th.text_muted);
        }
    });
}

/// Time without anything: one click makes an event of it.
fn pause(p: &mut Painter, app: &App, at: &Places, day: i64, from: i64, until: i64) {
    let y = at.y(app, from);
    let r = Rect::new(at.x(0) + 3.0, y + 3.0, at.column - 6.0, at.y(app, until) - y - 6.0);
    let hot = p.hit(r, Hit::Free(day * 1440 + from, day * 1440 + until));
    let c = if hot { p.th.accent } else { p.th.text_muted.with_alpha(0.35) };
    dashes(p, r, c);
    let label = format!("{} free", when::long(until - from));
    let mid = Rect::new(r.x, r.center_y() - 9.0, r.w, 18.0);
    p.text(&tr(&label), mid, SMALL_MIDDLE, if hot { p.th.text_primary } else { p.th.text_muted });
    if hot {
        p.dc.draw_icon(IconId::Plus, Rect::new(r.x + 10.0, mid.y + 3.0, 12.0, 12.0), p.th.accent);
    }
}

/// Where something that is dragged would go.
pub fn zone(p: &Painter, app: &App, r: Rect, start: i64, end: i64, label: &str) {
    let at = places(app, r);
    p.dc.clipped(at.hours, || {
        let mut label = Some(label);
        for column in 0..usize::from(at.days) {
            let zero = (at.first + column as i64) * 1440;
            let (from, to) = ((start - zero).max(0), (end - zero).min(1440));
            if from >= to {
                continue;
            }
            let y = at.y(app, from);
            let r = Rect::new(at.x(column) + 3.0, y + 1.0, at.column - 6.0, (at.y(app, to) - y - 2.0).max(17.0));
            p.dc.fill_rounded(r, 6.0, p.th.accent.with_alpha(0.22));
            dashes(p, r, p.th.accent);
            if let Some(text) = label.take() {
                p.text(text, Rect::new(r.x + 8.0, r.y, r.w - 12.0, r.h.min(20.0)), FontSpec::small(), p.th.text_primary);
            }
        }
    });
}

pub fn dashes(p: &Painter, r: Rect, c: aether_ui::Color) {
    const STEP: f32 = 7.0;
    for i in 0..(r.w / STEP) as i32 {
        let x = r.x + STEP * i as f32;
        p.dc.draw_line(x, r.y, x + 4.0, r.y, c, 1.0);
        p.dc.draw_line(x, r.bottom(), x + 4.0, r.bottom(), c, 1.0);
    }
    for i in 0..(r.h / STEP) as i32 {
        let y = r.y + STEP * i as f32;
        p.dc.draw_line(r.x, y, r.x, y + 4.0, c, 1.0);
        p.dc.draw_line(r.right(), y, r.right(), y + 4.0, c, 1.0);
    }
}

fn now(p: &Painter, app: &App, at: &Places) {
    let column = app.today - at.first;
    if !(0..i64::from(at.days)).contains(&column) {
        return;
    }
    let (y, x) = (at.y(app, app.minute), at.x(column as usize));
    let c = p.th.accent;
    p.dc.draw_line(at.x(0), y, at.x(at.days.into()), y, c.with_alpha(0.45), 1.0);
    p.dc.draw_line(x, y, x + at.column, y, c, 2.0);
    p.dc.fill_circle(x, y, 4.0, c);
    let pill = Rect::new(at.hours.x + 2.0, y - 9.0, GUTTER - 8.0, 18.0);
    p.dc.fill_rounded(pill, 6.0, c);
    p.text(&when::time(app.minute), pill, FontSpec::caption().aligned(TextAlign::Center), p.th.accent_ink);
}

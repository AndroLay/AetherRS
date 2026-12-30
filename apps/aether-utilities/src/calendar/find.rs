//! Search: every event and task with the words, the next time of it first.

use std::cmp::Reverse;

use aether_core::lang::tr;
use aether_core::local_time::ahead;
use aether_ical::{CalDate, Entry, Time};
use aether_index::fold::fold;
use aether_ui::{Effect, FontSpec, IconId, Rect, Size, TextAlign};

use super::data::{Data, Of, Shown};
use super::form::{frame, Over, Typing};
use super::paint::{Hit, Painter, View};
use super::when::{self, Form};
use super::{App, Effects};

pub const FIND: u16 = 11;
const ROW: f32 = 42.0;
/// So far back a series is looked through for its last time.
const YEARS_BACK: i64 = 10 * 366;
const AHEAD: i64 = 400;

pub struct Found {
    of: Of,
    /// None: a task without a time.
    time: Option<Time>,
}

#[derive(Default)]
pub struct Find {
    pub text: String,
    found: Vec<Found>,
}

/// The next time from today on, or else the last one.
fn nearest(e: &Entry, today: i64) -> Option<Time> {
    let times = |a: i64, b: i64| e.times(CalDate::from_epoch_days(a), CalDate::from_epoch_days(b), &ahead);
    let first = e.start.div_euclid(1440);
    if e.rule.is_none() {
        // A day around it, for clocks elsewhere.
        return times(first - 1, first + 1).into_iter().next();
    }
    let next = times(today, today + AHEAD).into_iter().next();
    next.or_else(|| times((first - 1).max(today - YEARS_BACK), today).pop()).or_else(|| times(first - 1, first + 1).into_iter().next())
}

fn look(data: &Data, text: &str, today: i64) -> Vec<Found> {
    let text = fold(text);
    let words: Vec<&str> = text.split_whitespace().collect();
    if words.is_empty() {
        return Vec::new();
    }
    let has = |parts: &[&str]| {
        let all = parts.join("\n");
        let all = fold(&all);
        words.iter().all(|w| all.contains(w))
    };
    let mut out = Vec::new();
    for (i, e) in data.events.iter().enumerate().filter(|(_, e)| data.calendar(e).is_some_and(|c| c.shown)) {
        if has(&[&e.entry.title, &e.entry.place, &e.entry.notes]) {
            out.extend(nearest(&e.entry, today).map(|time| Found { of: Of::Event(i), time: Some(time) }));
        }
    }
    for (i, t) in data.tasks.iter().enumerate() {
        if has(&[&t.title, &t.tags.join(" ")]) {
            let time = t.start.map(|start| Time { start, end: start + i64::from(t.minutes), day: start.div_euclid(1440) });
            out.push(Found { of: Of::Task(i), time });
        }
    }
    // What comes, then what has no time, then what is over, the latest first.
    out.sort_by_key(|f| match f.time {
        Some(t) if t.end > today * 1440 => (0, t.start, Reverse(0)),
        None => (1, 0, Reverse(0)),
        Some(t) => (2, 0, Reverse(t.start)),
    });
    out
}

/// The window, the field, and how many lines there is room for.
fn places(size: Size) -> (Rect, Rect, usize) {
    let w = 520.0_f32.min(size.w - 24.0);
    let rows = ((size.h - 190.0) / ROW).clamp(2.0, 10.0) as usize;
    let window = Rect::new((size.w - w) * 0.5, 64.0, w, 74.0 + ROW * rows as f32);
    (window, Rect::new(window.x + 14.0, window.y + 14.0, w - 28.0, 38.0), rows)
}

pub fn typing(f: &Find, size: Size) -> Vec<Typing<'_>> {
    vec![(FIND, places(size).1, &f.text, "Search events and tasks", false)]
}

pub fn draw(p: &mut Painter, app: &App, f: &Find, size: Size, all: Rect) {
    let (window, field, rows) = places(size);
    p.cover(true);
    p.window(window, all, true);
    typing(f, size).into_iter().for_each(|t| frame(p, app, t));
    let th = p.th;
    let from = field.bottom() + 8.0;
    if f.found.is_empty() {
        let text = if f.text.trim().is_empty() { "Type a word of a title, a place or a note" } else { "Nothing found" };
        p.text(&tr(text), Rect::new(field.x, from + 10.0, field.w, 24.0), FontSpec::small().aligned(TextAlign::Center), th.text_muted);
        return;
    }
    for (i, found) in f.found.iter().take(rows).enumerate() {
        let r = Rect::new(field.x, from + ROW * i as f32, field.w, ROW - 4.0);
        if p.hit(r, Hit::Found(i)) {
            p.dc.fill_rounded(r, 8.0, th.pill_hover);
        }
        let color = p.colors(app.data.color(found.of), true).1;
        if let Some(t) = app.data.task(found.of) {
            p.tick(r.x + 14.0, r.center_y(), 7.0, t.done, false);
        } else {
            p.dc.fill_rounded(Rect::new(r.x + 12.0, r.y + 8.0, 4.0, r.h - 16.0), 2.0, color);
        }
        let when = found.time.map_or_else(String::new, |t| {
            let day = when::date(t.start.div_euclid(1440), Form::Short);
            let whole = app.data.event(found.of).is_some_and(|e| e.entry.all_day);
            if whole { day } else { format!("{day}, {}", when::time(t.start)) }
        });
        let wide = p.dc.measure_text_width(&when, FontSpec::small()) + 8.0;
        p.text(&app.title(found.of), Rect::new(r.x + 30.0, r.y, r.w - wide - 40.0, r.h), FontSpec::body(), th.text_primary);
        p.text(&when, Rect::new(r.right() - wide - 6.0, r.y, wide, r.h), FontSpec::small().aligned(TextAlign::Right), th.text_secondary);
    }
    let more = f.found.len().saturating_sub(rows);
    if more > 0 {
        let line = Rect::new(field.x, window.bottom() - 19.0, field.w, 15.0);
        p.text(&tr(&format!("+{more} more")), line, FontSpec::caption().aligned(TextAlign::Center), th.text_muted);
    }
}

// ---- the menu of the window

/// What stands behind the three dots. In a narrow window also the calendars, because the panel with them isn't there.
pub fn menu(p: &mut Painter, app: &App, size: Size, all: Rect) {
    const LINE: f32 = 34.0;
    let calendars: Vec<usize> = if app.sides(size).0 > 0.0 { Vec::new() } else { (0..app.data.calendars.len()).filter(|i| app.shows(*i)).collect() };
    let own = [("Import a calendar file", IconId::Download, Hit::Import), ("Export all events", IconId::Folder, Hit::Export), ("Calendar settings", IconId::Settings, Hit::Settings)];
    let wide = own.iter().map(|(t, ..)| p.dc.measure_text_width(&tr(t), FontSpec::body())).fold(180.0, f32::max) + 60.0;
    let room = ((size.h - super::top::HIGH - 40.0 - LINE * own.len() as f32) / LINE).max(0.0) as usize;
    let shown = calendars.len().min(room);
    let high = 12.0 + LINE * (own.len() + shown) as f32 + if shown > 0 { 9.0 } else { 0.0 };
    let window = Rect::new(size.w - 14.0 - wide, super::top::HIGH - 4.0, wide, high);
    p.cover(true);
    p.window(window, all, false);
    let th = p.th;
    let mut y = window.y + 6.0;
    let mut line = |p: &mut Painter, hit: Hit, text: &str| {
        let r = Rect::new(window.x + 6.0, y, wide - 12.0, LINE);
        if p.hit(r, hit) {
            p.dc.fill_rounded(r, 7.0, th.pill_hover);
        }
        p.text(text, Rect::new(r.x + 36.0, y, r.w - 42.0, LINE), FontSpec::body(), th.text_primary);
        y += LINE;
        Rect::new(r.x + 10.0, r.center_y() - 8.0, 16.0, 16.0)
    };
    for i in calendars.into_iter().take(shown) {
        let c = &app.data.calendars[i];
        let at = line(p, Hit::ShowCalendar(i), &app.calendar_name(i));
        let color = p.colors(c.color, true).1;
        if c.shown {
            p.dc.fill_rounded(at, 5.0, color);
            p.dc.draw_icon(IconId::Check, Rect::new(at.x + 3.0, at.y + 3.0, 10.0, 10.0), aether_ui::Color::rgb(12, 14, 22));
        } else {
            p.dc.stroke_rounded(at, 5.0, color, 1.5);
        }
    }
    for (text, icon, hit) in own {
        let at = line(p, hit, &tr(text));
        p.dc.draw_icon(icon, Rect::new(at.x + 1.0, at.y + 1.0, 14.0, 14.0), th.text_secondary);
    }
    if shown > 0 {
        let y = window.y + 6.0 + LINE * shown as f32;
        p.dc.draw_line(window.x + 12.0, y, window.right() - 12.0, y, th.sidebar_border, 1.0);
    }
}

// ---- using

impl App {
    pub(super) fn begin_find(&mut self, fx: &mut Effects) {
        self.over = Over::Find(Box::default());
        self.focus = Some(Hit::Field(FIND));
        fx.push(Effect::Focus(Some(FIND)));
    }

    pub(super) fn find(&mut self, text: String) {
        if let Over::Find(f) = &mut self.over {
            f.found = look(&self.data, &text, self.today);
            f.text = text;
        }
    }

    /// What was read again has other numbers.
    pub(super) fn find_again(&mut self) {
        if let Over::Find(f) = &mut self.over {
            let text = std::mem::take(&mut f.text);
            self.find(text);
        }
    }

    pub(super) fn open_found(&mut self, i: usize, fx: &mut Effects) {
        let Over::Find(f) = &self.over else { return };
        let Some((of, time)) = f.found.get(i).map(|f| (f.of, f.time)) else { return };
        self.close(fx);
        let Some(t) = time else {
            if let Of::Task(i) = of {
                self.open_task(i, fx);
            }
            return;
        };
        if self.view == View::Year {
            self.look_at(View::Day);
        }
        self.go(t.start.div_euclid(1440));
        // Seen when it is drawn: another view has other hours.
        self.see = self.by_hours().then_some(t.start.rem_euclid(1440));
        let same = |s: &Shown| s.of == of && s.start == t.start;
        self.focus = self.times.iter().position(same).map(Hit::Event);
        // The frame around it shows which one it is.
        self.keyboard = true;
    }
}

#[cfg(test)]
mod tests {
    use super::super::data::Event;
    use super::*;
    use aether_ical::{Freq, Rule};
    use aether_shell_core::agenda::{Calendar, Task};

    const TODAY: i64 = 20_818;

    fn event(title: &str, day: i64, rule: Option<Rule>) -> Event {
        Event { entry: Entry { title: title.into(), start: day * 1440 + 600, minutes: 60, rule, ..Default::default() }, linked: false }
    }

    #[test]
    fn what_comes_first_is_on_top() {
        let data = Data {
            events: vec![
                event("Café long ago", TODAY - 30, None),
                event("cafe soon", TODAY + 3, None),
                event("Cafe every week", TODAY - 7 * 40 + 1, Some(Rule::new(Freq::Weekly))),
                event("cafe yesterday", TODAY - 1, None),
                event("tea", TODAY, None),
            ],
            calendars: vec![Calendar { id: String::new(), name: String::new(), color: 0, shown: true }],
            tasks: vec![Task { title: "Buy cups".into(), tags: vec!["cafe".into()], ..Default::default() }],
        };
        let found = look(&data, " CAFE ", TODAY);
        assert_eq!(found.iter().map(|f| f.of).collect::<Vec<_>>(), [Of::Event(2), Of::Event(1), Of::Task(0), Of::Event(3), Of::Event(0)]);
        assert_eq!(found[0].time.unwrap().start, (TODAY + 1) * 1440 + 600);
        assert_eq!(look(&data, "cafe week", TODAY).len(), 1);
        assert!(look(&data, "  ", TODAY).is_empty());
    }
}

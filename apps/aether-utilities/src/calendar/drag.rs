//! What is taken with the mouse and put somewhere else: a task onto its time, an event onto another, or its end.
//!
//! A click and the beginning of a drag look the same. So whatever can be dragged is used when the button is let go.

use aether_core::lang::tr;
use aether_ical::{Entry, Rule};
use aether_shell_core::agenda::{new_id, Agenda, Task};
use aether_ui::{CursorKind, Effect, FontSpec, Rect, Size, WindowCtx};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_LBUTTON, VK_MENU};

use super::data::{Of, Shown};
use super::form::Over;
use super::paint::{Hit, Painter, View};
use super::{hours, when, App, Effects, Undo};

/// Less than this is a click with an unsteady hand.
const FAR: f32 = 6.0;
/// So near to the edge of the hours, they roll on.
const EDGE: f32 = 28.0;
/// The shortest that an event can be made.
const LEAST: i64 = 15;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    /// Which of the tasks, taken from the panel.
    Task(usize),
    /// Which of the times shown.
    Move(usize),
    End(usize),
}

pub struct Drag {
    pub what: What,
    /// What a click there means.
    hit: Hit,
    down: (f32, f32),
    /// The day it was taken on, and how far from its beginning, in minutes.
    day: Option<i64>,
    grab: i64,
    pub on: bool,
    /// Where it would go now.
    to: Option<(i64, i64)>,
}

/// An event on its way to another time, while the person is asked how much of the series shall go.
pub struct Moved {
    entry: Entry,
    /// The time of the series that was taken.
    from: Shown,
    start: i64,
    minutes: i64,
    /// False: the days of the series are fixed in its rule, so that only one time of it can go to another.
    all: bool,
}

impl Moved {
    fn new(entry: Entry, from: Shown, start: i64, end: i64) -> Self {
        let same_day = start.div_euclid(1440) == from.first_day();
        let all = same_day || !entry.rule.as_ref().is_some_and(fixed_days);
        Self { entry, from, start, minutes: end - start, all }
    }

    /// All times of it go as far as the one that was taken.
    fn whole(&self) -> Entry {
        let mut e = self.entry.clone();
        let days = self.start.div_euclid(1440) - self.from.first_day();
        e.start += self.start - self.from.start;
        e.minutes = self.minutes;
        e.except.iter_mut().for_each(|day| *day += days);
        e
    }

    /// An event of its own for this one time.
    fn single(&self) -> Entry {
        let start = self.entry.start + (self.from.day - self.entry.start.div_euclid(1440)) * 1440 + self.start - self.from.start;
        Entry { uid: new_id(), start, minutes: self.minutes, rule: None, except: Vec::new(), ..self.entry.clone() }
    }
}

fn fixed_days(r: &Rule) -> bool {
    !(r.weekdays.is_empty() && r.month_days.is_empty() && r.months.is_empty())
}

/// Minutes since 1970, on the nearest quarter unless they are free.
fn quarter(minute: i64, free: bool) -> i64 {
    if free { minute } else { (minute + 7).div_euclid(15) * 15 }
}

impl App {
    /// Whether this time can be moved. What came from a link can't.
    pub(super) fn movable(&self, t: &Shown) -> bool {
        match t.of {
            Of::Task(_) => true,
            Of::Event(_) => self.data.event(t.of).is_some_and(|e| !e.linked),
        }
    }

    /// The day under the mouse, and the minute when it is between the hours.
    fn spot(&self, x: f32, y: f32, ctx: &WindowCtx) -> Option<(i64, Option<i64>)> {
        if self.view != View::Month {
            let at = hours::places(self, self.body(ctx));
            if let Some((day, minute)) = at.at(self, x, y) {
                return Some((day, Some(minute.round() as i64)));
            }
            if let Some(day) = at.day_above(x, y) {
                return Some((day, None));
            }
        }
        self.hits.iter().rev().filter(|(r, _)| r.contains(x, y)).find_map(|(_, h)| match h {
            Hit::Day(day) | Hit::SmallDay(day) | Hit::OpenDay(day) => Some((*day, None)),
            _ => None,
        })
    }

    /// The button went down on something. True: from here it can be dragged, and a click counts when it goes up.
    pub(super) fn take(&mut self, hit: Hit, x: f32, y: f32, ctx: &WindowCtx, fx: &mut Effects) -> bool {
        if !matches!(self.over, Over::None) {
            return false;
        }
        let time = |i: usize| self.times.get(i).filter(|t| self.movable(t));
        let what = match hit {
            Hit::Task(i) => What::Task(i),
            Hit::Event(i) if time(i).is_some() => What::Move(i),
            Hit::End(i) if time(i).is_some() => What::End(i),
            _ => return false,
        };
        let spot = self.spot(x, y, ctx);
        let grab = match (what, spot) {
            (What::Move(i), Some((day, Some(minute)))) => day * 1440 + minute - self.times[i].start,
            _ => 0,
        };
        self.drag = Some(Drag { what, hit, down: (x, y), day: spot.map(|(day, _)| day), grab, on: false, to: None });
        fx.push(Effect::Capture(true));
        true
    }

    fn target(&self, d: &Drag, ctx: &WindowCtx) -> Option<(i64, i64)> {
        // SAFETY: only asks for a key.
        let free = unsafe { GetKeyState(i32::from(VK_MENU.0)) } < 0;
        let (x, y) = self.pointer;
        match d.what {
            What::Task(i) => {
                let minutes = i64::from(self.data.tasks.get(i)?.minutes);
                let start = match self.spot(x, y, ctx)? {
                    (day, Some(minute)) => quarter(day * 1440 + minute, free).min(day * 1440 + 1440 - LEAST),
                    (day, None) => day * 1440 + self.hour_on(day),
                };
                Some((start, start + minutes))
            }
            What::Move(i) => {
                let t = self.times.get(i)?;
                let start = match self.spot(x, y, ctx)? {
                    (day, Some(minute)) if !t.whole_days() => quarter(day * 1440 + minute - d.grab, free),
                    (day, _) => t.start + (day - d.day?) * 1440,
                };
                Some((start, start + t.end - t.start))
            }
            What::End(i) => {
                let t = self.times.get(i)?;
                let minute = hours::places(self, self.body(ctx)).minute(self, y).clamp(0.0, 1440.0) as i64;
                Some((t.start, quarter(t.last_day() * 1440 + minute, free).max(t.start + LEAST)))
            }
        }
    }

    /// The mouse moved. True: it is dragging something, and nothing else has to know.
    pub(super) fn drag_to(&mut self, x: f32, y: f32, ctx: &WindowCtx, fx: &mut Effects) -> bool {
        let Some(mut d) = self.drag.take() else { return false };
        // SAFETY: only asks for a button.
        if unsafe { GetKeyState(i32::from(VK_LBUTTON.0)) } >= 0 {
            // It was let go where this window didn't hear of it.
            fx.extend([Effect::Capture(false), Effect::Redraw]);
            return false;
        }
        self.pointer = (x, y);
        if !d.on && (x - d.down.0).hypot(y - d.down.1) >= FAR {
            d.on = true;
            self.hot = None;
        }
        if d.on {
            d.to = self.target(&d, ctx);
            let cursor = if matches!(d.what, What::End(_)) { CursorKind::ResizeV } else { CursorKind::Hand };
            fx.extend([Effect::SetCursor(cursor), Effect::Animate(true), Effect::Redraw]);
        }
        self.drag = Some(d);
        true
    }

    /// Near the edge the hours roll on. False: they don't, and no more pictures are needed.
    pub(super) fn drag_on(&mut self, dt: f32, ctx: &WindowCtx) -> bool {
        let Some(mut d) = self.drag.take_if(|d| d.on) else { return false };
        let (v, (x, y)) = (self.scroll.viewport, self.pointer);
        let far = if self.view == View::Month || x < v.x || x > v.right() {
            0.0
        } else if y > v.bottom() - EDGE {
            (y - v.bottom() + EDGE).min(EDGE)
        } else if (v.y - 4.0..v.y + EDGE).contains(&y) {
            y - v.y - EDGE
        } else {
            0.0
        };
        let before = self.scroll.offset_y;
        self.scroll.jump_y(before + far * dt * 20.0);
        let rolled = self.scroll.offset_y != before;
        if rolled {
            d.to = self.target(&d, ctx);
        }
        self.drag = Some(d);
        rolled
    }

    /// The button went up.
    pub(super) fn let_go(&mut self, ctx: &WindowCtx, fx: &mut Effects) {
        let Some(d) = self.drag.take() else { return };
        fx.push(Effect::Redraw);
        if !d.on {
            self.act(if let Hit::End(i) = d.hit { Hit::Event(i) } else { d.hit }, ctx, fx);
            return;
        }
        let Some((start, end)) = d.to else { return };
        match d.what {
            What::Task(i) => self.plan(i, start, None),
            What::Move(i) | What::End(i) => self.put(i, start, end),
        }
    }

    /// One of the times shown goes somewhere else, or takes longer.
    fn put(&mut self, i: usize, start: i64, end: i64) {
        let Some(t) = self.times.get(i).copied().filter(|t| (t.start, t.end) != (start, end)) else { return };
        match t.of {
            Of::Task(n) => self.plan(n, start, Some(end - start)),
            Of::Event(_) => {
                let Some(e) = self.data.event(t.of) else { return };
                let moved = Moved::new(e.entry.clone(), t, start, end);
                if moved.entry.rule.is_some() {
                    self.over = Over::Moved(Box::new(moved));
                    self.focus = Some(Hit::Choose(0));
                } else {
                    self.put_event(&moved, true);
                }
            }
        }
    }

    pub(super) fn put_event(&mut self, m: &Moved, all: bool) {
        let old = Box::new(m.entry.clone());
        let new = if all { m.whole() } else { m.single() };
        let id = new.uid.clone();
        let done = if all {
            self.write(Some(Undo::Put(old)), "Moved", |a| a.save_event(new))
        } else {
            let (uid, day) = (old.uid.clone(), m.from.day);
            self.write(Some(Undo::Single(old, id.clone())), "Moved", |a: &Agenda| {
                a.change_events(|all| {
                    all.iter_mut().filter(|e| e.uid == uid).for_each(|e| e.except.push(day));
                    all.push(new);
                })
            })
        };
        if done {
            self.see(&id, m.start);
        }
    }

    /// Gives a task its time, and another length when there is one.
    fn plan(&mut self, i: usize, start: i64, minutes: Option<i64>) {
        let Some(old) = self.data.tasks.get(i).cloned() else { return };
        let id = old.id.clone();
        let change = |t: &mut Task| {
            t.start = Some(start);
            t.minutes = minutes.map_or(t.minutes, |m| m.clamp(LEAST, 1440) as u16);
        };
        if self.change_tasks(Some(Undo::Tasks(vec![(i, old)])), "Planned", |all| all.iter_mut().filter(|t| t.id == id).for_each(change)) {
            self.see(&id, start);
        }
    }

    /// Shows the day it is on now, and leaves the keyboard on it.
    pub(super) fn see(&mut self, id: &str, start: i64) {
        self.go(start.div_euclid(1440));
        let same = |t: &Shown| match t.of {
            Of::Event(_) => self.data.event(t.of).is_some_and(|e| e.entry.uid == id),
            Of::Task(_) => self.data.task(t.of).is_some_and(|t| t.id == id),
        };
        self.focus = self.times.iter().position(|t| t.start == start && same(t)).map(Hit::Event);
    }

    /// The same from the keyboard: Ctrl and an arrow move what is chosen, with Shift its end. False: nothing is chosen.
    pub(super) fn push(&mut self, by: i64, down: bool, shift: bool) -> bool {
        let Some(Hit::Event(i)) = self.focus else { return false };
        let Some(t) = self.times.get(i).copied().filter(|t| self.movable(t)) else { return false };
        let quarters = down && self.view != View::Month && !t.whole_days();
        let far = match (down, quarters) {
            (true, true) => by * 15,
            (true, false) => by * 7 * 1440,
            (false, _) => by * 1440,
        };
        if !shift {
            self.put(i, t.start + far, t.end + far);
        } else if quarters {
            self.put(i, t.start, (t.end + far).max(t.start + LEAST));
        }
        true
    }
}

// ---- drawing

/// Where it would go, and what the mouse carries.
pub fn draw(p: &Painter, app: &App, body: Rect, size: Size) {
    let Some(d) = app.drag.as_ref().filter(|d| d.on) else { return };
    let whole = matches!(d.what, What::Move(i) if app.times.get(i).is_some_and(Shown::whole_days));
    let time = |(start, end): (i64, i64)| format!("{} – {}", when::time(start), when::time(end));
    if let Some((start, end)) = d.to {
        if app.view != View::Month && !whole {
            hours::zone(p, app, body, start, end, &time((start, end)));
        } else {
            let first = start.div_euclid(1440);
            let day = app.hits.iter().find(|(r, h)| matches!(h, Hit::Day(day) if *day == first) && r.w > 0.0);
            if let Some((r, _)) = day {
                hours::dashes(p, Rect::new(r.x + 3.0, r.y + 3.0, r.w - 6.0, r.h - 6.0), p.th.accent);
            }
        }
    }
    let (title, minutes) = match d.what {
        What::End(_) => return,
        What::Task(i) => match app.data.tasks.get(i) {
            Some(t) => (t.title.clone(), i64::from(t.minutes)),
            None => return,
        },
        What::Move(i) => match app.times.get(i) {
            Some(t) => (app.title(t.of), t.end - t.start),
            None => return,
        },
    };
    let under = match d.to {
        Some((start, _)) if whole => when::date(start.div_euclid(1440), when::Form::Brief),
        Some(to) => format!("{}, {}", when::date(to.0.div_euclid(1440), when::Form::Brief), time(to)),
        None => when::long(minutes),
    };
    let (w, h) = (214.0, 44.0);
    let r = Rect::new((app.pointer.0 + 12.0).min(size.w - w - 4.0), (app.pointer.1 + 12.0).min(size.h - h - 4.0), w, h);
    p.dc.fill_rounded(r, 8.0, p.panel().with_alpha(0.9));
    p.dc.stroke_rounded(r, 8.0, if d.to.is_some() { p.th.accent } else { p.th.glass_border }, 1.0);
    p.text(&title, Rect::new(r.x + 10.0, r.y + 4.0, w - 18.0, 19.0), FontSpec::body(), p.th.text_primary);
    p.text(&under, Rect::new(r.x + 10.0, r.y + 23.0, w - 18.0, 16.0), FontSpec::small(), p.th.text_secondary);
}

/// "This event repeats": how much of it shall move?
pub fn question(p: &mut Painter, m: &Moved, size: Size, all: Rect) {
    use aether_ui::ButtonKind::{Primary, Secondary};
    let window = super::form::middle(size, 440.0, 168.0);
    p.cover(true);
    p.window(window, all, true);
    super::form::head(p, window, &tr("Move a repeated event"));
    let (x, wide) = (window.x + 22.0, window.w - 44.0);
    p.text(&m.entry.title, Rect::new(x, window.y + 50.0, wide, 22.0), FontSpec::body(), p.th.text_primary);
    let end = m.start + m.minutes;
    let to = if m.entry.all_day {
        when::date(m.start.div_euclid(1440), when::Form::Short)
    } else {
        format!("{}, {} – {}", when::date(m.start.div_euclid(1440), when::Form::Short), when::time(m.start), when::time(end))
    };
    p.text(&to, Rect::new(x, window.y + 72.0, wide, 20.0), FontSpec::small(), p.th.text_secondary);
    let places = Rect::new(x, window.bottom() - 52.0, wide, 34.0);
    let one = ("Only this one", Primary, Hit::Choose(0));
    if m.all {
        super::form::buttons(p, places, &[("Cancel", Secondary, Hit::Close), ("The whole series", Secondary, Hit::Choose(1)), one]);
    } else {
        super::form::buttons(p, places, &[("Cancel", Secondary, Hit::Close), one]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aether_ical::{CalDate, Freq};

    const DAY: i64 = 20_818;

    fn series(rule: Rule) -> Entry {
        Entry { uid: "a".into(), start: DAY * 1440 + 600, minutes: 60, rule: Some(rule), except: vec![DAY + 7], ..Default::default() }
    }

    /// The time of the series on this day.
    fn shown(day: i64) -> Shown {
        Shown { of: Of::Event(0), start: day * 1440 + 600, end: day * 1440 + 660, day, all_day: false }
    }

    fn starts(e: &Entry) -> Vec<i64> {
        let day = CalDate::from_epoch_days;
        e.times(day(DAY), day(DAY + 22), &|_| 0).iter().map(|t| t.start - DAY * 1440).collect()
    }

    #[test]
    fn a_quarter_unless_it_is_free() {
        assert_eq!([0, 7, 8, 22, -3, -9].map(|m| quarter(m, false)), [0, 0, 15, 15, 0, -15]);
        assert_eq!(quarter(8, true), 8);
    }

    #[test]
    fn a_series_moves_as_far_as_the_one_that_was_taken() {
        // Taken two weeks later, and put on the next day at nine for half an hour.
        let e = series(Rule::new(Freq::Weekly));
        let m = Moved::new(e, shown(DAY + 14), (DAY + 15) * 1440 + 540, (DAY + 15) * 1440 + 570);
        assert!(m.all);
        let new = m.whole();
        assert_eq!((new.uid.as_str(), new.minutes, new.except.as_slice()), ("a", 30, &[DAY + 8][..]));
        assert_eq!(starts(&new), [1440 + 540, 15 * 1440 + 540, 22 * 1440 + 540]);
        let one = m.single();
        assert!(one.rule.is_none() && one.except.is_empty() && one.uid != "a");
        assert_eq!(starts(&one), [15 * 1440 + 540]);
    }

    #[test]
    fn fixed_days_stay() {
        let to = |day: i64, from: i64| Moved::new(series(Rule::on_weekdays()), shown(DAY), day * 1440 + from, day * 1440 + from + 60);
        assert!(!to(DAY + 1, 600).all, "every weekday can't begin a day later");
        assert!(to(DAY, 660).all);
    }
}

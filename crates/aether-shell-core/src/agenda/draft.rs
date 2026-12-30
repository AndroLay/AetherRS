//! An event while it is typed in a form, and the rules that turn it into one that is kept. The clock panel and Aether
//! Calendar have different forms and the same rules.

use aether_ical::{Entry, Freq, Rule};

use super::new_id;

/// The repeats a form offers, in the order of `Draft::repeat`.
pub const REPEAT: [&str; 6] = ["Once", "Every day", "On weekdays", "Every week", "Every month", "Every year"];
/// Rules that the form can't show, for example every second week.
pub const OTHER: &str = "Custom";
/// The reminders a form offers, in minutes before. A day without hours counts from nine o'clock.
pub const BEFORE: [i32; 4] = [0, 10, 60, 1440];
const NINE: i32 = 9 * 60;

pub const NO_TITLE: &str = "The event needs a title";
pub const ENDS_BEFORE: &str = "The event ends before it begins";

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Draft {
    pub title: String,
    pub place: String,
    pub notes: String,
    /// Empty: the first calendar.
    pub calendar: String,
    /// First and last day, in days since 1970.
    pub day: i64,
    pub last: i64,
    /// Minutes of the day. An end that isn't after the beginning is on the next day.
    pub from: i64,
    pub until: i64,
    pub all_day: bool,
    /// Which of `REPEAT`; one more: another rule, which stays.
    pub repeat: usize,
    /// Which of `BEFORE`.
    pub remind: [bool; 4],
    /// Time to work without being disturbed.
    pub focus: bool,
}

fn rule(i: usize) -> Option<Rule> {
    match i {
        1 => Some(Rule::new(Freq::Daily)),
        2 => Some(Rule::on_weekdays()),
        3 => Some(Rule::new(Freq::Weekly)),
        4 => Some(Rule::new(Freq::Monthly)),
        5 => Some(Rule::new(Freq::Yearly)),
        _ => None,
    }
}

impl Draft {
    /// An empty form for an hour on this day.
    pub fn new(day: i64, from: i64) -> Self {
        Self {
            title: String::new(), place: String::new(), notes: String::new(), calendar: String::new(),
            day, last: day, from, until: (from + 60) % 1440, all_day: false, repeat: 0, remind: [true, true, false, false], focus: false,
        }
    }

    /// The form of an event that is there. `day`: the time of a series that was clicked. `next`: the hour that is offered
    /// when a day without hours gets some.
    pub fn of(e: &Entry, day: i64, next: i64) -> Self {
        let (from, until) = if e.all_day { (next, next + 60) } else { (e.start, e.start + e.minutes) };
        let nine = if e.all_day { NINE } else { 0 };
        let more_days = if e.all_day {
            e.minutes / 1440 - 1
        } else if e.minutes < 1440 {
            0
        } else {
            until.div_euclid(1440) - from.div_euclid(1440)
        };
        Self {
            title: e.title.clone(),
            place: e.place.clone(),
            notes: e.notes.clone(),
            calendar: e.calendar.clone(),
            day,
            last: day + more_days.max(0),
            from: from.rem_euclid(1440),
            until: until.rem_euclid(1440),
            all_day: e.all_day,
            repeat: (0..REPEAT.len()).find(|i| rule(*i) == e.rule).unwrap_or(REPEAT.len()),
            remind: BEFORE.map(|b| e.reminders.contains(&(b - nine))),
            focus: e.focus,
        }
    }

    /// How long it takes, in minutes. Below one: it ends before it begins.
    pub fn minutes(&self) -> i64 {
        if self.all_day {
            return (self.last - self.day + 1) * 1440;
        }
        let long = (self.last - self.day) * 1440 + self.until - self.from;
        if long <= 0 && self.last == self.day { long + 1440 } else { long }
    }

    /// It takes so long from its beginning on. An hour late in the evening ends on the next day without saying so.
    pub fn lasts(&mut self, minutes: i64) {
        let end = self.from + minutes;
        self.last = self.day + if minutes < 1440 { 0 } else { end / 1440 };
        self.until = end % 1440;
    }

    /// Another day, and the last one goes along.
    pub fn move_to(&mut self, day: i64) {
        (self.last, self.day) = (self.last + day - self.day, day);
    }

    /// The event as it is typed. `old` is the one that is changed, and `first` its form as it was opened.
    pub fn entry(&self, old: Option<&Entry>, first: &Draft) -> Result<Entry, &'static str> {
        if self.title.trim().is_empty() {
            return Err(NO_TITLE);
        }
        if self.minutes() <= 0 {
            return Err(ENDS_BEFORE);
        }
        let mut e = old.cloned().unwrap_or_else(|| Entry { uid: new_id(), start: first.day * 1440, ..Default::default() });
        e.title = self.title.trim().into();
        e.place = self.place.trim().into();
        e.notes = self.notes.trim().into();
        e.calendar.clone_from(&self.calendar);
        e.focus = self.focus;
        let times = |d: &Draft| (d.day, d.last, d.from, d.until, d.all_day);
        if old.is_none() || times(self) != times(first) {
            // A later time of a series was clicked: all of them move as far as this one.
            let moved = self.day - first.day;
            e.start = (e.start.div_euclid(1440) + moved) * 1440 + if self.all_day { 0 } else { self.from };
            e.minutes = self.minutes();
            e.all_day = self.all_day;
            e.except.iter_mut().for_each(|day| *day += moved);
        }
        if old.is_none() || self.repeat != first.repeat {
            e.rule = rule(self.repeat);
            e.except.clear();
        }
        if old.is_none() || self.remind != first.remind || self.all_day != first.all_day {
            let nine = if self.all_day { NINE } else { 0 };
            e.reminders = BEFORE.into_iter().zip(self.remind).filter(|(_, on)| *on).map(|(b, _)| b - nine).collect();
            if self.all_day {
                // Ten minutes before nine o'clock says the same as nine o'clock.
                e.reminders.retain(|b| *b != 10 - NINE && *b != 60 - NINE);
            }
        }
        Ok(e)
    }
}

/// "9", "9:30", "9.30", "21:30" or "9:30 pm" as minutes.
pub fn time_typed(s: &str) -> Option<u16> {
    let s = s.trim().to_ascii_lowercase().replace('.', ":");
    let half = [("am", 0), ("pm", 12)].into_iter().find_map(|(end, more)| Some((s.strip_suffix(end)?.trim(), more)));
    let (text, more) = half.map_or((s.as_str(), None), |(text, more)| (text, Some(more)));
    let (h, m) = text.split_once(':').unwrap_or((text, "0"));
    let (h, m) = (h.trim().parse::<u16>().ok()?, m.trim().parse::<u16>().ok()?);
    let h = match more {
        // Twelve o'clock is the first hour of its half.
        Some(more) => (1..=12).contains(&h).then_some(h % 12 + more)?,
        None => h,
    };
    // The end of a day can be typed too.
    (h < 24 && m < 60 || h == 24 && m == 0).then_some(h * 60 + m)
}

/// Minutes as a time of day: "09:05".
pub fn clock(m: i64) -> String {
    format!("{:02}:{:02}", m.div_euclid(60).rem_euclid(24), m.rem_euclid(60))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: i64 = 20_818;

    #[test]
    fn how_long_it_lasts() {
        let mut d = Draft::new(DAY, 1410);
        for (minutes, last, until) in [(60, DAY, 30), (1440, DAY + 1, 1410), (1500, DAY + 2, 30)] {
            d.lasts(minutes);
            assert_eq!((d.last, d.until, d.minutes()), (last, until, minutes));
        }
    }

    fn typed(title: &str) -> Draft {
        Draft { title: title.into(), ..Draft::new(DAY, 600) }
    }

    #[test]
    fn a_new_event() {
        let first = Draft::new(DAY, 600);
        assert_eq!(first.entry(None, &first), Err(NO_TITLE));
        let e = Draft { day: DAY + 1, last: DAY + 1, from: 1320, until: 90, ..typed(" Call ") }.entry(None, &first).unwrap();
        assert_eq!((e.title.as_str(), e.start, e.minutes, &e.reminders[..]), ("Call", (DAY + 1) * 1440 + 1320, 210, &[0, 10][..]));
        // Late in the evening the hour ends on the next day.
        assert_eq!(Draft { title: "a".into(), ..Draft::new(DAY, 1380) }.entry(None, &first).unwrap().minutes, 60);
        assert_eq!(Draft { last: DAY - 1, ..typed("a") }.entry(None, &first), Err(ENDS_BEFORE));
        assert_eq!(Draft { last: DAY - 1, all_day: true, ..typed("a") }.entry(None, &first), Err(ENDS_BEFORE));
    }

    #[test]
    fn a_day_without_hours_reminds_at_nine() {
        let first = Draft::new(DAY, 600);
        let e = Draft { all_day: true, last: DAY + 2, remind: [true, true, false, true], ..typed("Trip") }.entry(None, &first).unwrap();
        assert_eq!((e.start, e.minutes, &e.reminders[..]), (DAY * 1440, 3 * 1440, &[-540, 900][..]));
        let again = Draft::of(&e, DAY, 600);
        assert_eq!((again.last, again.remind), (DAY + 2, [true, false, false, true]));
    }

    #[test]
    fn what_was_not_changed_stays() {
        let old = Entry {
            uid: "a".into(), title: "Course".into(), notes: "Bring a pen".into(), start: DAY * 1440 + 600, minutes: 2 * 1440 + 120,
            rule: Some(Rule { every: 2, ..Rule::new(Freq::Weekly) }), except: vec![DAY + 14], reminders: vec![5], ..Default::default()
        };
        // The second time of the series was clicked.
        let first = Draft::of(&old, DAY + 14, 600);
        assert_eq!((first.repeat, first.last, first.until), (REPEAT.len(), DAY + 16, 720));
        let mut t = Draft { title: "New".into(), ..first.clone() };
        assert_eq!(t.entry(Some(&old), &first).unwrap(), Entry { title: "New".into(), ..old.clone() });
        t.move_to(DAY + 15);
        t.until = 780;
        let e = t.entry(Some(&old), &first).unwrap();
        assert_eq!((e.start, e.minutes, &e.except[..]), (old.start + 1440, 2 * 1440 + 180, &[DAY + 15][..]));
        t.repeat = 0;
        assert_eq!(t.entry(Some(&old), &first).unwrap().rule, None);
    }

    #[test]
    fn over_midnight_and_back() {
        let e = Entry { start: DAY * 1440 + 1320, minutes: 210, ..Default::default() };
        let d = Draft::of(&e, DAY, 600);
        assert_eq!((d.day, d.last, d.from, d.until, d.minutes()), (DAY, DAY, 1320, 90, 210));
        let e = Entry { start: DAY * 1440 + 600, minutes: 1440, ..Default::default() };
        let d = Draft::of(&e, DAY, 600);
        assert_eq!((d.last, d.minutes()), (DAY + 1, 1440));
    }

    #[test]
    fn times_as_people_type_them() {
        assert_eq!([" 9 ", "9:30", "21.05", "24", "9:60", "x"].map(time_typed), [Some(540), Some(570), Some(1265), Some(1440), None, None]);
        assert_eq!(["2:30 PM", "12 am", "12:05pm", "13 pm", "pm"].map(time_typed), [Some(870), Some(0), Some(725), None, None]);
        assert_eq!([clock(545), clock(1500)], ["09:05", "01:00"]);
    }
}

//! The form for an event of AetherRS's own calendar.

use aether_ical::{CalDate, CalEvent, Entry, Freq, Rule};
use aether_shell_core::agenda::{new_id, Agenda};
use windows::Win32::Foundation::HWND;

use super::edit::{clock, day_typed, say, time_typed, tr, NOT_A_TIME, NO_TITLE};
use super::store::OWN;
use super::sync::own_changed;
use crate::form::{ask, Answer, Row};

const REPEAT: [&str; 6] = ["Once", "Every day", "On weekdays", "Every week", "Every month", "Every year"];
/// Rules that the form can't show, for example every second week.
const OTHER: &str = "Custom";
const REMIND: [&str; 4] = ["Remind me when it begins", "Remind me 10 minutes before", "Remind me 1 hour before", "Remind me 1 day before"];
/// What they mean in minutes. A day without hours counts from nine o'clock.
const BEFORE: [i32; 4] = [0, 10, 60, 1440];
const NINE: i32 = 9 * 60;

/// What is in the form.
#[derive(Clone, PartialEq, Debug)]
pub(super) struct Typed {
    /// Title, place, day, from, until.
    pub fields: [String; 5],
    pub all_day: bool,
    pub repeat: usize,
    pub remind: [bool; 4],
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

impl Typed {
    /// `day` is the one that was clicked, in days since 1970, and `next` the hour that is offered for a new event.
    fn new(old: Option<&Entry>, day: i64, next: i64) -> Self {
        let date = CalDate::from_epoch_days(day);
        let date = format!("{:04}-{:02}-{:02}", date.year, date.month, date.day);
        let Some(e) = old else {
            return Self { fields: [String::new(), String::new(), date, clock(next), clock(next + 60)], all_day: false, repeat: 0, remind: [true, true, false, false] };
        };
        let (from, until) = if e.all_day { (next, next + 60) } else { (e.start, e.start + e.minutes) };
        let nine = if e.all_day { NINE } else { 0 };
        Self {
            fields: [e.title.clone(), e.place.clone(), date, clock(from), clock(until)],
            all_day: e.all_day,
            repeat: (0..REPEAT.len()).find(|i| rule(*i) == e.rule).unwrap_or(REPEAT.len()),
            remind: BEFORE.map(|b| e.reminders.contains(&(b - nine))),
        }
    }

    /// The event as it is typed. `first` is what was in the form before.
    fn event(&self, old: Option<&Entry>, first: &Typed, day: i64) -> Result<Entry, &'static str> {
        let [title, place, date, from, until] = &self.fields;
        let (Some((y, m, d)), Some(from), Some(until)) = (day_typed(date), time_typed(from), time_typed(until)) else { return Err(NOT_A_TIME) };
        if title.trim().is_empty() {
            return Err(NO_TITLE);
        }
        let mut e = old.cloned().unwrap_or_else(|| Entry { uid: new_id(), start: day * 1440, ..Default::default() });
        e.title = title.trim().into();
        e.place = place.trim().into();
        if old.is_none() || self.fields[2..] != first.fields[2..] || self.all_day != first.all_day {
            // A later time of a series was clicked: all of them move as far as this one.
            let moved = CalDate::new(y, m, d).to_epoch_days() - day;
            let begin = e.start.div_euclid(1440) + moved;
            let more_days = if e.all_day { e.minutes / 1440 - 1 } else { (e.minutes - 1) / 1440 }.max(0);
            (e.start, e.minutes) = if self.all_day {
                (begin * 1440, (more_days + 1) * 1440)
            } else {
                let long = i64::from(until) - i64::from(from) + more_days * 1440;
                // Until one o'clock at night.
                (begin * 1440 + i64::from(from), if long <= 0 { long + 1440 } else { long })
            };
            e.all_day = self.all_day;
            e.except.iter_mut().for_each(|day| *day += moved);
        }
        if self.repeat != first.repeat || old.is_none() {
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

    fn take(&mut self, a: Answer) {
        self.fields.clone_from_slice(&a.fields[..5]);
        let (days, rest) = a.boxes.split_at(1);
        let (repeat, remind) = rest.split_at(rest.len() - self.remind.len());
        self.all_day = days[0];
        self.repeat = repeat.iter().position(|b| *b).unwrap_or(0);
        self.remind.copy_from_slice(remind);
    }
}

/// Asks for a new event on this day, or shows one that can be changed or deleted. On a thread of its own.
pub(super) fn edit(day: i64, next: i64, event: Option<&CalEvent>) {
    const GONE: &str = "This event is not there any more";
    let agenda = Agenda::here();
    let old = match event.and_then(|e| e.uid.strip_prefix(OWN)) {
        None => None,
        Some(uid) => match agenda.events().ok().and_then(|all| all.into_iter().find(|e| e.uid == uid)) {
            None => return say(GONE),
            old => old,
        },
    };
    let day = event.map_or(day, |e| e.date.to_epoch_days() - i64::from(e.part));
    let first = Typed::new(old.as_ref(), day, next);
    let mut t = first.clone();
    loop {
        let field = |label, text| Row::Field { label, text, lines: 1, fixed: false, mono: false };
        let known = if first.repeat < REPEAT.len() { &REPEAT[..] } else { &[REPEAT.as_slice(), &[OTHER]].concat() };
        let repeat: Vec<_> = known.iter().enumerate().map(|(i, name)| (*name, i == t.repeat)).collect();
        let remind: Vec<_> = REMIND.into_iter().zip(t.remind).collect();
        let rows = [
            field("Title:", &t.fields[0]),
            field("Place:", &t.fields[1]),
            field("Day (year-month-day):", &t.fields[2]),
            field("From:", &t.fields[3]),
            field("Until:", &t.fields[4]),
            Row::Boxes { all: &[("All day", t.all_day)], one: false },
            Row::Boxes { all: &repeat, one: true },
            Row::Boxes { all: &remind, one: false },
        ];
        let (title, buttons): (_, &[&str]) = if old.is_some() { ("Event", &["Save", "Delete"]) } else { ("New event", &["Save"]) };
        let Some(a) = ask(HWND::default(), &tr(title), &rows, buttons) else { return };
        let delete = a.button == 1;
        t.take(a);
        let done = match &old {
            Some(e) if delete && e.rule.is_some() => match ask(HWND::default(), &tr("Delete the event"), &[], &["Only this one", "The whole series"]) {
                Some(b) if b.button == 1 => agenda.delete_event(&e.uid),
                Some(_) => agenda.leave_out(&e.uid, day),
                None => continue,
            },
            Some(e) if delete => agenda.delete_event(&e.uid),
            old => match t.event(old.as_ref(), &first, day) {
                Ok(e) => agenda.save_event(e),
                Err(why) => {
                    say(why);
                    continue;
                }
            },
        };
        match done {
            Ok(()) => return own_changed(),
            Err(e) => {
                crate::log::log(&format!("calendar: an event could not be saved: {e}"));
                say("The event could not be saved");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: i64 = 20_818;

    fn typed(fields: [&str; 5]) -> Typed {
        Typed { fields: fields.map(String::from), ..Typed::new(None, DAY, 600) }
    }

    fn date(day: i64) -> String {
        Typed::new(None, day, 600).fields[2].clone()
    }

    #[test]
    fn a_new_event() {
        let first = Typed::new(None, DAY, 600);
        assert_eq!(first.fields, ["", "", &date(DAY), "10:00", "11:00"]);
        assert_eq!(first.event(None, &first, DAY), Err(NO_TITLE));
        let e = typed([" Call ", "", &date(DAY + 1), "22", "1:30"]).event(None, &first, DAY).unwrap();
        assert_eq!((e.title.as_str(), e.start, e.minutes, &e.reminders[..]), ("Call", (DAY + 1) * 1440 + 1320, 210, &[0, 10][..]));
        assert_eq!(typed(["a", "", "tomorrow", "9", "10"]).event(None, &first, DAY), Err(NOT_A_TIME));
    }

    #[test]
    fn a_day_without_hours_reminds_at_nine() {
        let first = Typed::new(None, DAY, 600);
        let t = Typed { all_day: true, remind: [true, true, false, true], ..typed(["Trip", "", &date(DAY), "10:00", "11:00"]) };
        let e = t.event(None, &first, DAY).unwrap();
        assert_eq!((e.start, e.minutes, &e.reminders[..]), (DAY * 1440, 1440, &[-540, 900][..]));
        assert_eq!(Typed::new(Some(&e), DAY, 600).remind, [true, false, false, true]);
    }

    #[test]
    fn what_was_not_changed_stays() {
        let old = Entry {
            uid: "a".into(), title: "Course".into(), notes: "Bring a pen".into(), start: DAY * 1440 + 600, minutes: 2 * 1440 + 120,
            rule: Some(Rule { every: 2, ..Rule::new(Freq::Weekly) }), except: vec![DAY + 14], reminders: vec![5], ..Default::default()
        };
        // The second time of the series was clicked.
        let first = Typed::new(Some(&old), DAY + 14, 600);
        assert_eq!(first.repeat, REPEAT.len());
        let mut t = first.clone();
        t.fields[0] = "New".into();
        assert_eq!(t.event(Some(&old), &first, DAY + 14).unwrap(), Entry { title: "New".into(), ..old.clone() });
        t.fields[2] = date(DAY + 15);
        t.fields[4] = "13:00".into();
        let e = t.event(Some(&old), &first, DAY + 14).unwrap();
        assert_eq!((e.start, e.minutes, &e.except[..]), (old.start + 1440, 2 * 1440 + 180, &[DAY + 15][..]));
        t.repeat = 0;
        assert_eq!(t.event(Some(&old), &first, DAY + 14).unwrap().rule, None);
    }
}

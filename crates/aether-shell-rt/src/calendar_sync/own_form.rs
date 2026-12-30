//! The form for an event of AetherRS's own calendar.

use aether_ical::{CalDate, CalEvent};
use aether_shell_core::agenda::draft::{clock, time_typed, OTHER, REPEAT};
use aether_shell_core::agenda::{say_changed, Agenda, Draft};
use windows::Win32::Foundation::HWND;

use super::edit::{day_typed, say, tr, NOT_A_TIME};
use super::store::OWN;
use super::sync::own_changed;
use aether_shell_core::form::{ask, Row};

/// The words for `agenda::draft::BEFORE`.
const REMIND: [&str; 4] = ["Remind me when it begins", "Remind me 10 minutes before", "Remind me 1 hour before", "Remind me 1 day before"];

/// Day, from, until, as they are typed.
type Times = [String; 3];

fn times(d: &Draft) -> Times {
    let date = CalDate::from_epoch_days(d.day);
    [format!("{:04}-{:02}-{:02}", date.year, date.month, date.day), clock(d.from), clock(d.until)]
}

fn read(d: &mut Draft, [day, from, until]: &Times) -> Result<(), &'static str> {
    let (Some((y, m, day)), Some(from), Some(until)) = (day_typed(day), time_typed(from), time_typed(until)) else { return Err(NOT_A_TIME) };
    d.move_to(CalDate::new(y, m, day).to_epoch_days());
    (d.from, d.until) = (from.into(), until.into());
    Ok(())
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
    let first = old.as_ref().map_or_else(|| Draft::new(day, next), |e| Draft::of(e, day, next));
    let mut t = first.clone();
    let mut typed = times(&first);
    loop {
        let field = |label, text| Row::Field { label, text, lines: 1, fixed: false, mono: false };
        let known = if first.repeat < REPEAT.len() { &REPEAT[..] } else { &[REPEAT.as_slice(), &[OTHER]].concat() };
        let repeat: Vec<_> = known.iter().enumerate().map(|(i, name)| (*name, i == t.repeat)).collect();
        let remind: Vec<_> = REMIND.into_iter().zip(t.remind).collect();
        let rows = [
            field("Title:", &t.title),
            field("Place:", &t.place),
            field("Day (year-month-day):", &typed[0]),
            field("From:", &typed[1]),
            field("Until:", &typed[2]),
            Row::Boxes { all: &[("All day", t.all_day)], one: false },
            Row::Boxes { all: &repeat, one: true },
            Row::Boxes { all: &remind, one: false },
        ];
        let (title, buttons): (_, &[&str]) = if old.is_some() { ("Event", &["Save", "Delete"]) } else { ("New event", &["Save"]) };
        let Some(a) = ask(HWND::default(), &tr(title), &rows, buttons) else { return };
        let delete = a.button == 1;
        let (days, rest) = a.boxes.split_at(1);
        let (repeat, remind) = rest.split_at(repeat.len());
        t.all_day = days[0];
        t.repeat = repeat.iter().position(|b| *b).unwrap_or(0);
        t.remind.copy_from_slice(remind);
        t.title.clone_from(&a.fields[0]);
        t.place.clone_from(&a.fields[1]);
        typed.clone_from_slice(&a.fields[2..5]);
        let done = match &old {
            Some(e) if delete && e.rule.is_some() => match ask(HWND::default(), &tr("Delete the event"), &[], &["Only this one", "The whole series"]) {
                Some(b) if b.button == 1 => agenda.delete_event(&e.uid),
                Some(_) => agenda.leave_out(&e.uid, day),
                None => continue,
            },
            Some(e) if delete => agenda.delete_event(&e.uid),
            old => match read(&mut t, &typed).and_then(|()| t.entry(old.as_ref(), &first)) {
                Ok(e) => agenda.save_event(e),
                Err(why) => {
                    say(why);
                    continue;
                }
            },
        };
        match done {
            Ok(()) => {
                say_changed();
                return own_changed();
            }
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

    #[test]
    fn what_is_typed_is_read() {
        let mut d = Draft::new(20_818, 600);
        assert_eq!(times(&d), ["2026-12-31", "10:00", "11:00"]);
        assert_eq!(read(&mut d, &["2027-01-02".into(), "22".into(), "1.30".into()]), Ok(()));
        assert_eq!((d.day, d.last, d.from, d.until), (20_820, 20_820, 1320, 90));
        assert_eq!(read(&mut d, &["tomorrow".into(), "9".into(), "10".into()]), Err(NOT_A_TIME));
    }
}

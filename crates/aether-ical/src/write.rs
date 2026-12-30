//! Writes an `.ics` file that other calendars can read.

use crate::date::CalDate;
use crate::entry::Entry;
use crate::zone::Zone;

pub(crate) fn day(day: CalDate) -> String {
    format!("{:04}{:02}{:02}", day.year, day.month, day.day)
}

fn wall(at: i64) -> String {
    let (date, minute) = (CalDate::from_epoch_days(at.div_euclid(1440)), at.rem_euclid(1440));
    format!("{}T{:02}{:02}00", day(date), minute / 60, minute % 60)
}

pub(crate) fn utc(at: i64) -> String {
    wall(at) + "Z"
}

fn escaped(text: &str) -> String {
    text.replace('\\', "\\\\").replace(';', "\\;").replace(',', "\\,").replace("\r\n", "\n").replace(['\n', '\r'], "\\n")
}

/// One line, divided where it is longer than the 75 bytes that are allowed.
fn put(out: &mut String, line: &str) {
    let mut room = 75;
    for c in line.chars() {
        if c.len_utf8() > room {
            out.push_str("\r\n ");
            room = 74;
        }
        out.push(c);
        room -= c.len_utf8();
    }
    out.push_str("\r\n");
}

/// The events as a file. `now` in minutes since 1970 in UTC. They have to be at home here (`Entry::moved_here`), or in UTC.
pub fn write(entries: &[Entry], now: i64) -> String {
    let mut out = String::from("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//AetherRS//Aether Calendar//EN\r\n");
    for e in entries {
        let mut line = |text: String| put(&mut out, &text);
        let z = if e.zone == Zone::Utc { "Z" } else { "" };
        let at = |t: i64| if e.all_day { format!(";VALUE=DATE:{}", day(CalDate::from_epoch_days(t.div_euclid(1440)))) } else { format!(":{}{z}", wall(t)) };
        line("BEGIN:VEVENT".into());
        line(format!("UID:{}", e.uid));
        line(format!("DTSTAMP:{}", utc(now)));
        line(format!("DTSTART{}", at(e.start)));
        line(format!("DTEND{}", at(e.start + e.minutes)));
        line(format!("SUMMARY:{}", escaped(&e.title)));
        for (name, text) in [("LOCATION", &e.place), ("DESCRIPTION", &e.notes), ("X-AETHER-CALENDAR", &e.calendar)] {
            if !text.is_empty() {
                line(format!("{name}:{}", escaped(text)));
            }
        }
        if !e.url.is_empty() {
            line(format!("URL:{}", e.url));
        }
        if let Some(rule) = &e.rule {
            line(format!("RRULE:{}", rule.text()));
        }
        for day in &e.except {
            line(format!("EXDATE{}", at(day * 1440 + e.start.rem_euclid(1440))));
        }
        if e.focus {
            line("X-AETHER-FOCUS:1".into());
        }
        for minutes in &e.reminders {
            ["BEGIN:VALARM".into(), "ACTION:DISPLAY".into(), format!("DESCRIPTION:{}", escaped(&e.title)), format!("TRIGGER:{}PT{}M", if *minutes > 0 { "-" } else { "" }, minutes.abs()), "END:VALARM".into()].into_iter().for_each(&mut line);
        }
        line("END:VEVENT".into());
    }
    out + "END:VCALENDAR\r\n"
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::read::read;
    use crate::rule::{Freq, Rule, Until};

    #[test]
    fn what_is_written_is_read_again() {
        let start = CalDate::new(2026, 12, 31).to_epoch_days() * 1440;
        let one = Entry {
            uid: "a@aether".into(),
            title: "\u{41f}\u{440}\u{438}\u{432}\u{435}\u{442}, one; two \\ three ".repeat(6).trim().into(),
            place: "Room 1".into(),
            notes: "First\nsecond, third".into(),
            url: "https://example.org/a,b".into(),
            start: start + 9 * 60 + 5,
            minutes: 95,
            rule: Some(Rule { until: Some(Until::Day(CalDate::new(2027, 2, 1))), ..Rule::on_weekdays() }),
            except: vec![start / 1440 + 1],
            reminders: vec![0, 10, 1440],
            calendar: "work".into(),
            focus: true,
            ..Default::default()
        };
        let two = Entry { uid: "b".into(), title: "Holiday".into(), start, minutes: 3 * 1440, all_day: true, rule: Some(Rule::new(Freq::Yearly)), reminders: vec![-540, 900], ..Default::default() };
        let text = write(&[one.clone(), two.clone()], start);
        assert!(text.split("\r\n").all(|l| l.len() <= 75));
        assert_eq!(read(&text), [one, two]);
    }
}

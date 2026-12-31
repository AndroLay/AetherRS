//! `aether-ical`: calendars without Windows and without other crates. Reads the `.ics` files of Google Calendar, Outlook, iCloud and
//! Nextcloud (RFC 5545), and writes its own.
//!
//! `read` gives every `Entry` once, with its rule. `Entry::times` says when it happens. `parse_ics` does both and gives what the
//! panels show: one `CalEvent` for each day.

#![forbid(unsafe_code)]

mod date;
mod entry;
mod read;
mod rule;
mod write;
mod zone;

pub use date::{CalDate, days_in_month, weekday};
pub use entry::{Entry, Time};
pub use read::read;
pub use rule::{Freq, Rule, Until};
pub use write::write;
pub use zone::{Change, Local, Zone};

/// Single parsed calendar event ready for taskbar Calendar and Aether Island rendering.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CalEvent {
    pub uid: String,
    pub title: String,
    pub date: CalDate,
    /// Minutes from midnight (`0..1440`) in local time; `0` when `all_day == true`.
    pub start_min: u16,
    /// End time in minutes from midnight (`0..=1440`); `1440` for all-day events.
    pub end_min: u16,
    pub all_day: bool,
    /// 0 = the day it begins. An event over several days is there once for each of them.
    pub part: u16,
    pub location: String,
    /// Optional meeting URL (Google Meet, Microsoft Teams, Zoom, Webex, etc.).
    pub meeting_url: Option<String>,
}

impl CalEvent {
    pub fn time_label(&self) -> String {
        if self.all_day {
            "All day".to_string()
        } else {
            format!("{:02}:{:02}", self.start_min / 60, self.start_min % 60)
        }
    }
}

/// Extract a direct joinable meeting URL (Google Meet, Teams, Zoom, Webex, Discord, or generic HTTPS).
pub fn extract_meeting_url(text: &str) -> Option<String> {
    let preferred = [
        "meet.google.com/",
        "teams.microsoft.com/",
        "teams.live.com/",
        "zoom.us/",
        "webex.com/",
        "discord.gg/",
        "discord.com/channels/",
    ];
    let mut fallback: Option<String> = None;
    for token in text.split(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '\'' | '(' | ')' | '[' | ']')) {
        let cleaned = token.trim_end_matches(['.', ',', ';', ')']);
        if !(cleaned.starts_with("https://") || cleaned.starts_with("http://")) {
            continue;
        }
        let low = cleaned.to_ascii_lowercase();
        if preferred.iter().any(|p| low.contains(p)) {
            return Some(cleaned.to_string());
        }
        if fallback.is_none() && cleaned.len() >= 12 {
            fallback = Some(cleaned.to_string());
        }
    }
    fallback
}

/// Every one once, in order. For short lists; the sort of the standard library would be copied into the program again for
/// each type.
fn in_order<T: Ord>(from: impl IntoIterator<Item = T>) -> Vec<T> {
    let mut out = Vec::new();
    for new in from {
        // Most lists come nearly in order, so this is where it goes.
        if out.last().is_none_or(|last| *last < new) {
            out.push(new);
        } else if let Err(at) = out.binary_search(&new) {
            out.insert(at, new);
        }
    }
    out
}

/// The events of an `.ics` file from `from` to `to`, one for each day.
pub fn parse_ics(raw: &str, local: Local, from: CalDate, to: CalDate) -> Vec<CalEvent> {
    let mut out: Vec<CalEvent> = read(raw).iter().flat_map(|e| events_of(e, local, from, to)).collect();
    out.sort_by(|a, b| {
        a.date
            .cmp(&b.date)
            .then_with(|| b.all_day.cmp(&a.all_day))
            .then_with(|| a.start_min.cmp(&b.start_min))
            .then_with(|| a.title.cmp(&b.title))
    });
    // Deduplicate identical instances from overlapping feeds
    out.dedup_by(|a, b| a.date == b.date && a.start_min == b.start_min && a.title == b.title);
    out
}

/// What a panel shows of an entry on these days.
pub fn events_of(entry: &Entry, local: Local, from: CalDate, to: CalDate) -> Vec<CalEvent> {
    let (a, b) = (from.to_epoch_days(), to.to_epoch_days());
    let meeting_url = [&entry.url, &entry.place, &entry.notes].into_iter().find_map(|t| extract_meeting_url(t));
    let one = |day: i64, first: i64, start: i64, end: i64| CalEvent {
        uid: entry.uid.clone(),
        title: entry.title.clone(),
        date: CalDate::from_epoch_days(day),
        start_min: start as u16,
        end_min: end as u16,
        all_day: entry.all_day,
        part: u16::try_from(day - first).unwrap_or(u16::MAX),
        location: entry.place.clone(),
        meeting_url: meeting_url.clone(),
    };
    let mut out = Vec::new();
    for time in entry.times(from, to, local) {
        let (first, end) = (time.start.div_euclid(1440), time.end.max(time.start + 1));
        // One that ends at midnight is over then.
        let last = (end - 1).div_euclid(1440);
        for day in first.max(a)..=last.min(b) {
            let start = if day == first { time.start.rem_euclid(1440) } else { 0 };
            out.push(one(day, first, start, (end - day * 1440).min(1440)));
        }
    }
    out
}

/// Find the next ongoing or upcoming timed event today, returning `(event, minutes_until_start)`
/// where `<= 0` means the event is currently in progress.
pub fn next_upcoming(events: &[CalEvent], today: CalDate, now_min: u16) -> Option<(&CalEvent, i32)> {
    let mut best: Option<(&CalEvent, i32)> = None;
    for ev in events {
        if ev.date != today || ev.all_day {
            continue;
        }
        if ev.end_min <= now_min {
            continue;
        }
        let delta = ev.start_min as i32 - now_min as i32;
        match best {
            None => best = Some((ev, delta)),
            Some((_, bd)) if delta < bd => best = Some((ev, delta)),
            _ => {}
        }
    }
    best
}

/// Compact human-friendly countdown string (`"Now"`, `"In 5m"`, `"In 1h 20m"`).
pub fn format_countdown(mins_until: i32) -> String {
    if mins_until <= 0 {
        "Now".to_string()
    } else if mins_until < 60 {
        format!("In {}m", mins_until)
    } else {
        let h = mins_until / 60;
        let m = mins_until % 60;
        if m == 0 {
            format!("In {}h", h)
        } else {
            format!("In {}h {}m", h, m)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_google_outlook_utc_and_meeting_links() {
        let ics = "\
BEGIN:VCALENDAR\r\n\
BEGIN:VEVENT\r\n\
UID:abc-1\r\n\
SUMMARY:Weekly Engineering\\, Sync\r\n\
DTSTART:20261201T073000Z\r\n\
DTEND:20261201T081500Z\r\n\
DESCRIPTION:Join here: https://meet.google.com/abc-defg-hij\r\n\
  for weekly updates\r\n\
END:VEVENT\r\n\
BEGIN:VEVENT\r\n\
UID:abc-2\r\n\
SUMMARY:Holiday\r\n\
DTSTART;VALUE=DATE:20261202\r\n\
END:VEVENT\r\n\
END:VCALENDAR\r\n";

        let start = CalDate::new(2026, 12, 1);
        let end = CalDate::new(2026, 12, 10);
        // UTC+7 (420 min): 07:30Z -> 14:30 local
        let evs = parse_ics(ics, &|_| 420, start, end);
        assert_eq!(evs.len(), 2);
        assert_eq!(evs[0].title, "Weekly Engineering, Sync");
        assert_eq!(evs[0].start_min, 14 * 60 + 30);
        assert_eq!(evs[0].end_min, 15 * 60 + 15);
        assert_eq!(evs[0].meeting_url.as_deref(), Some("https://meet.google.com/abc-defg-hij"));
        assert!(evs[1].all_day);

        let (up, delta) = next_upcoming(&evs, start, 14 * 60 + 18).unwrap();
        assert_eq!(up.title, "Weekly Engineering, Sync");
        assert_eq!(delta, 12);
        assert_eq!(format_countdown(delta), "In 12m");
        assert_eq!(format_countdown(-5), "Now");
    }

    #[test]
    fn expands_weekly_recurrence_inside_window() {
        let ics = "\
BEGIN:VCALENDAR
BEGIN:VEVENT
UID:rec-1
SUMMARY:Team Standup
DTSTART:20261117T090000
DTEND:20261117T093000
RRULE:FREQ=WEEKLY;INTERVAL=1
END:VEVENT
END:VCALENDAR";
        let evs = parse_ics(ics, &|_| 0, CalDate::new(2026, 12, 1), CalDate::new(2026, 12, 20));
        assert_eq!(evs.len(), 3); // Dec 1, Dec 8, Dec 15
        assert_eq!(evs[0].date, CalDate::new(2026, 12, 1));
        assert_eq!(evs[1].date, CalDate::new(2026, 12, 8));
        assert_eq!(evs[2].date, CalDate::new(2026, 12, 15));
    }

    #[test]
    fn honors_vtimezone_exdate_byday_and_cancelled() {
        let ics = "\
BEGIN:VCALENDAR
BEGIN:VTIMEZONE
TZID:America/New_York
BEGIN:STANDARD
TZOFFSETTO:-0500
END:STANDARD
END:VTIMEZONE
BEGIN:VEVENT
UID:tz-1
SUMMARY:NY Sync
DTSTART;TZID=America/New_York:20261201T090000
DTEND;TZID=America/New_York:20261201T100000
RRULE:FREQ=WEEKLY;BYDAY=TU,TH;COUNT=4
EXDATE;TZID=America/New_York:20261203T090000
END:VEVENT
BEGIN:VEVENT
UID:cancelled-1
SUMMARY:Cancelled Meeting
STATUS:CANCELLED
DTSTART:20261202T100000Z
END:VEVENT
END:VCALENDAR";

        let evs = parse_ics(ics, &|_| 420, CalDate::new(2026, 12, 1), CalDate::new(2026, 12, 15));
        assert_eq!(evs.len(), 3);
        assert_eq!(evs[0].date, CalDate::new(2026, 12, 1));
        assert_eq!(evs[0].start_min, 21 * 60);
        assert_eq!(evs[1].date, CalDate::new(2026, 12, 8));
        assert_eq!(evs[2].date, CalDate::new(2026, 12, 10));
        assert!(!evs.iter().any(|e| e.title.contains("Cancelled")));
    }

    #[test]
    fn survives_malformed_and_adversarial_ics() {
        let garbage = "\
BEGIN:VEVENT
DTSTART:notadate
RRULE:FREQ=WEEKLY;INTERVAL=0;BYDAY=ZZ,99MO;COUNT=999999
EXDATE:garbage,,,202612
END:VEVENT
BEGIN:VTIMEZONE
TZID:Broken
TZOFFSETTO:+9999
END:VTIMEZONE
BEGIN:VEVENT
DTSTART:20269999T999999Z
END:VEVENT
\0\x01\x02:::::BEGIN:VEVENT";
        let evs = parse_ics(garbage, &|_| 420, CalDate::new(2026, 12, 1), CalDate::new(2026, 12, 31));
        assert!(evs.is_empty());
    }

    #[test]
    fn an_event_over_several_days_is_there_on_each() {
        let ics = "BEGIN:VEVENT\nSUMMARY:Night\nDTSTART:20261230T220000\nDTEND:20270101T000000\nEND:VEVENT\n\
                   BEGIN:VEVENT\nSUMMARY:Fair\nDTSTART;VALUE=DATE:20261230\nDTEND;VALUE=DATE:20270102\nEND:VEVENT\n";
        let evs = parse_ics(ics, &|_| 0, CalDate::new(2026, 12, 31), CalDate::new(2027, 1, 5));
        let all: Vec<_> = evs.iter().map(|e| (e.title.as_str(), e.date.day, e.start_min, e.end_min, e.part)).collect();
        assert_eq!(all, [("Fair", 31, 0, 1440, 1), ("Night", 31, 0, 1440, 1), ("Fair", 1, 0, 1440, 2)]);
    }

    #[test]
    fn a_meeting_in_another_country_keeps_its_time_there() {
        let ics = "BEGIN:VCALENDAR\nBEGIN:VTIMEZONE\nTZID:New York\n\
                   BEGIN:DAYLIGHT\nTZOFFSETFROM:-0500\nTZOFFSETTO:-0400\nDTSTART:20070311T020000\nRRULE:FREQ=YEARLY;BYMONTH=3;BYDAY=2SU\nEND:DAYLIGHT\n\
                   BEGIN:STANDARD\nTZOFFSETFROM:-0400\nTZOFFSETTO:-0500\nDTSTART:20071104T020000\nRRULE:FREQ=YEARLY;BYMONTH=11;BYDAY=1SU\nEND:STANDARD\nEND:VTIMEZONE\n\
                   BEGIN:VEVENT\nSUMMARY:Call\nDTSTART;TZID=\"New York\":20260301T090000\nDTEND;TZID=\"New York\":20260301T100000\nRRULE:FREQ=WEEKLY\nEND:VEVENT\nEND:VCALENDAR";
        // Jakarta: always 7 hours ahead of UTC.
        let evs = parse_ics(ics, &|_| 420, CalDate::new(2026, 3, 1), CalDate::new(2026, 3, 15));
        assert_eq!(evs.iter().map(|e| (e.date.day, e.start_min / 60, e.end_min / 60)).collect::<Vec<_>>(), [(1, 21, 22), (8, 20, 21), (15, 20, 21)]);
    }
}

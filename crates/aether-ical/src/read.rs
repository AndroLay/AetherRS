//! Reads an `.ics` file. It can come from anywhere, so nothing in it is taken for granted.

use std::collections::HashMap;
use std::sync::Arc;

use crate::date::{CalDate, days_in_month};
use crate::entry::Entry;
use crate::in_order;
use crate::rule::Rule;
use crate::zone::{Change, Zone};

/// Nothing goes on for longer than this many days.
const LONGEST: i64 = 3660;

/// A date and time as it stands in the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Stamp {
    /// Minutes since 1970, as a clock there shows them.
    pub wall: i64,
    pub utc: bool,
    pub only_date: bool,
}

impl Stamp {
    pub fn day(&self) -> i64 {
        self.wall.div_euclid(1440)
    }
}

/// "20261231", "20261231T090000" or "20261231T090000Z".
pub(crate) fn time(text: &str) -> Option<Stamp> {
    let text = text.trim();
    let part = |from: usize, to: usize| text.get(from..to).filter(|p| p.bytes().all(|b| b.is_ascii_digit()))?.parse::<i32>().ok();
    let (year, month, day) = (part(0, 4)?, part(4, 6)? as u8, part(6, 8)? as u8);
    if !(1..=12).contains(&month) || !(1..=days_in_month(year, month)).contains(&day) {
        return None;
    }
    let midnight = CalDate::new(year, month, day).to_epoch_days() * 1440;
    if text.len() < 13 || !text[8..].starts_with(['T', 't']) {
        return Some(Stamp { wall: midnight, utc: false, only_date: true });
    }
    let (hour, minute) = (part(9, 11)?, part(11, 13)?);
    if hour > 23 || minute > 59 {
        return None;
    }
    Some(Stamp { wall: midnight + i64::from(hour * 60 + minute), utc: text.ends_with(['Z', 'z']), only_date: false })
}

/// "PT1H30M", "-P1D" or "P1W", in minutes.
pub(crate) fn duration(text: &str) -> Option<i64> {
    let text = text.trim().to_ascii_uppercase();
    let (sign, text): (i64, &str) = text.strip_prefix('-').map_or((1, text.strip_prefix('+').unwrap_or(&text)), |rest| (-1, rest));
    let (mut sum, mut number) = (0i64, String::new());
    for c in text.strip_prefix('P')?.chars() {
        let minutes: i64 = match c {
            '0'..='9' if number.len() < 7 => {
                number.push(c);
                continue;
            }
            'T' if number.is_empty() => continue,
            'W' => 7 * 1440,
            'D' => 1440,
            'H' => 60,
            'M' => 1,
            'S' => 0,
            _ => return None,
        };
        let part = minutes.checked_mul(number.parse::<i64>().ok()?)?;
        sum = sum.checked_add(part)?;
        number.clear();
    }
    number.is_empty().then(|| sign.checked_mul(sum)).flatten()
}

/// "+0700", "-0530" or "+020000", in minutes ahead of UTC.
fn offset(text: &str) -> Option<i32> {
    let text = text.trim();
    let sign = if text.starts_with('-') { -1 } else { 1 };
    let digits = text.strip_prefix(['+', '-'])?;
    let (hours, minutes) = (digits.get(..2)?.parse::<i32>().ok()?, digits.get(2..4)?.parse::<i32>().ok()?);
    ((0..=14).contains(&hours) && (0..60).contains(&minutes)).then_some(sign * (hours * 60 + minutes))
}

fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some('n' | 'N') => out.push('\n'),
                Some(c) => out.push(c),
                None => {}
            },
            c => out.push(c),
        }
    }
    out.trim().to_string()
}

/// For titles and places, which have one line.
fn one_line(text: &str) -> String {
    plain(text).split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Lines that were divided put together again: the rest begins with a space or a tab.
fn lines(raw: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in raw.trim_start_matches('\u{FEFF}').split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l)) {
        match (line.strip_prefix([' ', '\t']), out.last_mut()) {
            (Some(rest), Some(last)) => last.push_str(rest),
            _ => out.push(line.to_string()),
        }
    }
    out
}

/// `NAME;PARAM=x:value`
#[derive(Clone, Copy)]
struct Line<'a> {
    name: &'a str,
    params: &'a str,
    value: &'a str,
}

impl<'a> Line<'a> {
    fn new(text: &'a str) -> Option<Line<'a>> {
        // A colon in quotes belongs to a parameter.
        let mut quoted = false;
        let colon = text.char_indices().find(|&(_, c)| {
            quoted ^= c == '"';
            c == ':' && !quoted
        })?;
        let (head, value) = (&text[..colon.0], text[colon.0 + 1..].trim());
        let (name, params) = head.split_once(';').unwrap_or((head, ""));
        Some(Line { name: name.trim(), params, value })
    }

    fn is(&self, name: &str) -> bool {
        self.name.eq_ignore_ascii_case(name)
    }

    fn param(&self, name: &str) -> Option<&'a str> {
        let params = self.params.split(';').filter_map(|p| p.split_once('='));
        params.into_iter().find(|(k, _)| k.trim().eq_ignore_ascii_case(name)).map(|(_, v)| v.trim().trim_matches('"'))
    }
}

/// What stands between `BEGIN:name` and `END:name`, without the parts inside that have a beginning and an end of their own.
#[derive(Default)]
struct Block<'a> {
    name: &'a str,
    lines: Vec<Line<'a>>,
    inside: Vec<Block<'a>>,
}

impl<'a> Block<'a> {
    fn get(&self, name: &str) -> Option<Line<'a>> {
        self.lines.iter().find(|l| l.is(name)).copied()
    }

    fn all(&self, name: &'static str) -> impl Iterator<Item = &Line<'a>> {
        self.lines.iter().filter(move |l| l.is(name))
    }

    fn text(&self, name: &str) -> &'a str {
        self.get(name).map_or("", |l| l.value)
    }
}

/// The parts of the calendars in the file. One whose end is missing is left out.
fn blocks(lines: &[String]) -> Vec<Block<'_>> {
    const PARTS: [&str; 5] = ["VEVENT", "VTIMEZONE", "VALARM", "STANDARD", "DAYLIGHT"];
    let (mut done, mut open): (Vec<Block>, Vec<Block>) = (Vec::new(), Vec::new());
    for line in lines.iter().filter_map(|l| Line::new(l)) {
        let part = PARTS.iter().any(|p| line.value.eq_ignore_ascii_case(p));
        if line.is("BEGIN") && part {
            // Only alarms and changes of the clock stand inside another one. A new event means that the last had no end.
            if line.value.len() == 6 && line.value.eq_ignore_ascii_case("VEVENT") {
                open.clear();
            }
            if open.len() < 4 {
                open.push(Block { name: line.value, ..Default::default() });
            }
        } else if line.is("END") && part {
            if open.last().is_some_and(|b| b.name.eq_ignore_ascii_case(line.value)) {
                if let Some(block) = open.pop() {
                    open.last_mut().map_or(&mut done, |outer| &mut outer.inside).push(block);
                }
            }
        } else if let Some(block) = open.last_mut() {
            block.lines.push(line);
        }
    }
    done
}

type Zones = HashMap<String, Zone>;

fn zone_of(block: &Block) -> Option<(String, Zone)> {
    /// Before every calendar. For a change without a beginning.
    const ALWAYS: i64 = -(1 << 31);
    let changes: Vec<Change> = block.inside.iter().filter_map(|b| {
        let to = offset(b.text("TZOFFSETTO"))?;
        Some(Change {
            first: time(b.text("DTSTART")).map_or(ALWAYS, |t| t.wall),
            from: offset(b.text("TZOFFSETFROM")).unwrap_or(to),
            to,
            rule: Rule::parse(b.text("RRULE")),
            more: b.all("RDATE").flat_map(|l| l.value.split(',')).filter_map(time).map(|t| t.wall).collect(),
        })
    }).collect();
    (!changes.is_empty()).then(|| (block.text("TZID").trim_matches('"').to_lowercase(), Zone::Place(Arc::new(changes))))
}

/// The time in a line, and the zone it is meant in.
fn when(line: Line, zones: &Zones) -> Option<(Stamp, Zone)> {
    let stamp = time(line.value)?;
    if stamp.utc {
        return Some((stamp, Zone::Utc));
    }
    let zone = line.param("TZID").filter(|_| !stamp.only_date).map(str::to_lowercase).map(|id| {
        let known = zones.get(&id).cloned();
        known.unwrap_or(if ["utc", "etc/utc", "gmt", "etc/gmt"].contains(&id.as_str()) { Zone::Utc } else { Zone::Here })
    });
    Some((stamp, zone.unwrap_or_default()))
}

/// The day of a time, as somebody in the zone of the event counts it.
fn day_in(zone: &Zone, (stamp, of): (Stamp, Zone)) -> i64 {
    let there = if of == *zone { None } else { of.to_utc(stamp.wall).and_then(|utc| zone.at_utc(utc)) };
    there.unwrap_or(stamp.wall).div_euclid(1440)
}

fn entry_of(block: &Block, zones: &Zones) -> Option<Entry> {
    let (start, zone) = when(block.get("DTSTART")?, zones)?;
    let all_day = start.only_date;
    let end = block.get("DTEND").and_then(|l| when(l, zones)).map(|(end, there)| match (zone.to_utc(start.wall), there.to_utc(end.wall)) {
        (Some(from), Some(to)) if !all_day => to - from,
        _ => end.wall - start.wall,
    });
    let minutes = end.or_else(|| duration(block.text("DURATION"))).filter(|m| *m > 0);
    let minutes = if all_day { minutes.map_or(1440, |m| (m + 1439) / 1440 * 1440) } else { minutes.unwrap_or(60) };
    let title = match one_line(block.text("SUMMARY")) {
        t if t.is_empty() => "(No title)".to_string(),
        t => t,
    };
    let alarm = |b: &Block| {
        let line = b.get("TRIGGER").filter(|l| l.param("RELATED").is_none_or(|r| !r.eq_ignore_ascii_case("END")))?;
        duration(line.value).and_then(|m| i32::try_from(-m).ok())
    };
    let reminders = in_order(block.inside.iter().filter(|b| b.name.eq_ignore_ascii_case("VALARM")).filter_map(alarm));
    let dates = block.all("EXDATE").flat_map(|l| l.value.split(',').map(move |value| Line { value, ..*l }));
    let except = dates.filter_map(|l| when(l, zones)).map(|t| day_in(&zone, t)).collect();
    Some(Entry {
        uid: match block.text("UID") {
            "" => format!("{title}@{}", start.day()),
            uid => uid.to_string(),
        },
        title,
        place: one_line(block.text("LOCATION")),
        notes: plain(block.text("DESCRIPTION")),
        url: block.text("URL").to_string(),
        start: start.wall,
        minutes: minutes.min(LONGEST * 1440),
        all_day,
        rule: Rule::parse(block.text("RRULE")),
        except,
        reminders,
        calendar: plain(block.text("X-AETHER-CALENDAR")),
        focus: block.text("X-AETHER-FOCUS") == "1",
        zone,
    })
}

/// All events in the file. What is damaged is left out.
pub fn read(raw: &str) -> Vec<Entry> {
    let lines = lines(raw);
    let blocks = blocks(&lines);
    let zones: Zones = blocks.iter().filter(|b| b.name.eq_ignore_ascii_case("VTIMEZONE")).filter_map(zone_of).collect();
    let mut out: Vec<Entry> = Vec::new();
    // One time of a series that was changed or called off has the name of the series and says which day it was.
    let mut instead: HashMap<String, Vec<(Stamp, Zone)>> = HashMap::new();
    for block in blocks.iter().filter(|b| b.name.eq_ignore_ascii_case("VEVENT")) {
        if let Some(was) = block.get("RECURRENCE-ID").and_then(|l| when(l, &zones)) {
            instead.entry(block.text("UID").to_string()).or_default().push(was);
        }
        if !block.text("STATUS").eq_ignore_ascii_case("CANCELLED") {
            out.extend(entry_of(block, &zones));
        }
    }
    for entry in out.iter_mut().filter(|e| e.rule.is_some()) {
        let zone = &entry.zone;
        entry.except.extend(instead.get(&entry.uid).into_iter().flatten().map(|was| day_in(zone, was.clone())));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_and_durations() {
        assert_eq!(time("20261231").map(|t| (t.only_date, t.utc)), Some((true, false)));
        assert_eq!(time("20261231T0930Z").map(|t| (t.wall.rem_euclid(1440), t.utc)), Some((570, true)));
        assert!(["2026123", "20261301", "20260230", "20261231T2560", "2026\u{e9}1231", "+0261231"].iter().all(|t| time(t).is_none()));
        assert_eq!(["PT1H30M", "-P1DT2H", "P2W", "-PT0S", "PT", "P5", "X", "PT99999999H"].map(duration), [Some(90), Some(-1560), Some(20160), Some(0), Some(0), None, None, None]);
        assert_eq!(["+0700", "-0530", "+9999", "0700", ""].map(offset), [Some(420), Some(-330), None, None, None]);
    }

    #[test]
    fn everything_about_an_event_is_read() {
        let raw = "BEGIN:VEVENT\r\nUID:a\r\nSUMMARY:Trip\\, long\r\nDTSTART;VALUE=DATE:20261230\r\nDTEND;VALUE=DATE:20270102\r\nDESCRIPTION:One\\nTw\r\n o\r\nBEGIN:VALARM\r\nTRIGGER:-PT15M\r\nDESCRIPTION:no\r\nEND:VALARM\r\nEND:VEVENT\r\n";
        let e = &read(raw)[0];
        assert_eq!((e.title.as_str(), e.notes.as_str(), e.minutes, e.all_day, &e.reminders[..]), ("Trip, long", "One\nTwo", 3 * 1440, true, &[15][..]));
        let long = read("BEGIN:VEVENT\nDTSTART:20261230T100000\nDURATION:PT45M\nEND:VEVENT")[0].clone();
        assert_eq!((long.minutes, long.title.as_str()), (45, "(No title)"));
    }

    #[test]
    fn a_changed_time_replaces_the_one_of_the_series() {
        let raw = "BEGIN:VEVENT\nUID:s\nSUMMARY:Series\nDTSTART:20261201T080000Z\nRRULE:FREQ=DAILY;COUNT=4\nEND:VEVENT\n\
                   BEGIN:VEVENT\nUID:s\nSUMMARY:Moved\nRECURRENCE-ID:20261202T080000Z\nDTSTART:20261202T120000Z\nEND:VEVENT\n\
                   BEGIN:VEVENT\nUID:s\nSTATUS:CANCELLED\nRECURRENCE-ID:20261203T080000Z\nDTSTART:20261203T080000Z\nEND:VEVENT\n";
        let (a, b) = (CalDate::new(2026, 12, 1), CalDate::new(2026, 12, 9));
        let mut starts: Vec<(i64, String)> = read(raw).iter().flat_map(|e| e.times(a, b, &|_| 0).into_iter().map(|t| (t.start.rem_euclid(1440) / 60, e.title.clone()))).collect();
        starts.sort();
        assert_eq!(starts, [(8, "Series".into()), (8, "Series".into()), (12, "Moved".into())]);
    }
}

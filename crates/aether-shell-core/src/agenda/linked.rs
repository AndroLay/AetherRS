//! Events that come from somewhere else, as the shell fetched them last: `cal_cache.ics` from links, `cal_oauth_cache.tsv` from
//! the accounts the person signed in to. Whoever only shows them needs no internet.

use std::path::Path;

use aether_core::few::SortFew;
use aether_ical::{CalDate, CalEvent, Entry};

pub const ACCOUNTS: &str = "cal_oauth_cache.tsv";

/// What came from links. None: there are no links, or nothing came yet. The file stays when the last link is removed.
pub fn links_text(dir: &Path) -> Option<String> {
    let list = crate::ini::read_text(&dir.join("calendars.txt")).ok()??;
    let any = list.lines().map(str::trim).any(|l| !l.is_empty() && !l.starts_with('#'));
    any.then(|| crate::ini::read_text(&dir.join("cal_cache.ics")).ok().flatten())?
}

/// All of it, each event once.
pub fn entries(dir: &Path) -> Vec<Entry> {
    let mut all = links_text(dir).map(|text| aether_ical::read(&text)).unwrap_or_default();
    all.extend(joined(load_accounts(&dir.join(ACCOUNTS))));
    all
}

/// True: something else is written there now.
pub fn save_accounts(path: &Path, events: &[CalEvent]) -> bool {
    if events.is_empty() {
        return std::fs::remove_file(path).is_ok();
    }
    let clean = |s: &str| s.replace(['\t', '\r', '\n'], " ");
    let mut out = String::new();
    for ev in events {
        let url = ev.meeting_url.as_deref().unwrap_or("");
        out.push_str(&format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
            clean(&ev.uid),
            clean(&ev.title),
            ev.date.year,
            ev.date.month,
            ev.date.day,
            ev.start_min,
            ev.end_min,
            if ev.all_day { 1 } else { 0 },
            clean(&ev.location),
            clean(url),
            ev.part,
        ));
    }
    std::fs::read_to_string(path).ok().as_deref() != Some(out.as_str()) && aether_core::save::keep(path, out)
}

pub fn load_accounts(path: &Path) -> Vec<CalEvent> {
    let Ok(txt) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for line in txt.lines() {
        let p: Vec<&str> = line.split('\t').collect();
        if p.len() < 10 {
            continue;
        }
        let (Ok(y), Ok(m), Ok(d), Ok(sm), Ok(em)) = (
            p[2].parse::<i32>(),
            p[3].parse::<u8>(),
            p[4].parse::<u8>(),
            p[5].parse::<u16>(),
            p[6].parse::<u16>(),
        ) else {
            continue;
        };
        out.push(CalEvent {
            uid: p[0].to_string(),
            title: p[1].to_string(),
            date: CalDate::new(y, m, d),
            start_min: sm,
            end_min: em,
            all_day: p[7] == "1",
            part: p.get(10).and_then(|part| part.parse().ok()).unwrap_or(0),
            location: p[8].to_string(),
            meeting_url: if p[9].is_empty() { None } else { Some(p[9].to_string()) },
        });
    }
    out
}

/// The file has a line for every day of an event. Here it is one event again.
fn joined(mut lines: Vec<CalEvent>) -> Vec<Entry> {
    lines.sort_few_by(|a, b| (&a.uid, a.date.to_epoch_days(), a.start_min).cmp(&(&b.uid, b.date.to_epoch_days(), b.start_min)));
    let mut out: Vec<Entry> = Vec::new();
    for e in lines {
        let day = e.date.to_epoch_days() * 1440;
        let (start, end) = (day + i64::from(e.start_min), day + i64::from(e.end_min.max(e.start_min)));
        match out.last_mut() {
            Some(last) if e.part > 0 && last.uid == e.uid && last.start + last.minutes == start => last.minutes = end - last.start,
            _ => out.push(Entry {
                uid: e.uid,
                title: e.title,
                place: e.location,
                url: e.meeting_url.unwrap_or_default(),
                start,
                minutes: end - start,
                all_day: e.all_day,
                ..Default::default()
            }),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(uid: &str, day: u8, from: u16, until: u16, part: u16) -> CalEvent {
        CalEvent {
            uid: uid.into(),
            title: "Trip".into(),
            date: CalDate::new(2026, 12, day),
            start_min: from,
            end_min: until,
            all_day: from == 0 && until == 1440 && part == 0,
            part,
            location: String::new(),
            meeting_url: None,
        }
    }

    #[test]
    fn days_become_one_event_again() {
        let all = joined(vec![line("b", 30, 0, 600, 2), line("a", 28, 60, 120, 0), line("b", 28, 1080, 1440, 0), line("b", 29, 0, 1440, 1), line("a", 29, 60, 120, 0)]);
        assert_eq!(all.iter().map(|e| (e.uid.as_str(), e.minutes)).collect::<Vec<_>>(), [("a", 60), ("a", 60), ("b", 360 + 1440 + 600)]);
        assert_eq!(all[2].start, CalDate::new(2026, 12, 28).to_epoch_days() * 1440 + 1080);
    }

    #[test]
    fn one_that_began_before_the_list_begins_is_kept() {
        assert_eq!(joined(vec![line("b", 30, 0, 600, 2)]).len(), 1);
    }
}

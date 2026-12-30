//! The events and calendars, as they are now.

use std::path::PathBuf;

use aether_core::local_time::ahead;
use aether_ical::{CalDate, Entry};
use aether_shell_core::agenda::{Agenda, Calendar, Task, LINKED};

pub struct Event {
    pub entry: Entry,
    /// From a link: it can only be read.
    pub linked: bool,
}

/// One time that an event happens, in minutes since 1970.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shown {
    /// Which of `Data::events`.
    pub of: usize,
    pub start: i64,
    pub end: i64,
    /// As in `aether_ical::Time`.
    pub day: i64,
    pub all_day: bool,
}

impl Shown {
    pub fn first_day(&self) -> i64 {
        self.start.div_euclid(1440)
    }

    /// Something that ends at midnight does not touch the next day.
    pub fn last_day(&self) -> i64 {
        (self.end - 1).max(self.start).div_euclid(1440)
    }

    /// It stands above the hours, not between them.
    pub fn whole_days(&self) -> bool {
        self.all_day || self.end - self.start >= 1440
    }
}

#[derive(Default)]
pub struct Data {
    pub events: Vec<Event>,
    pub calendars: Vec<Calendar>,
    pub tasks: Vec<Task>,
}

/// How full a day is, and the color of its first event.
pub type Fill = (u8, u32);

impl Data {
    /// Reads AetherRS's own calendar again. What came from links stays.
    pub fn read_own(&mut self) -> std::io::Result<()> {
        let agenda = Agenda::here();
        self.calendars = agenda.calendars();
        let own = agenda.events()?;
        self.events.retain(|e| e.linked);
        self.events.splice(0..0, own.into_iter().map(|entry| Event { entry, linked: false }));
        Ok(())
    }

    pub fn put_linked(&mut self, entries: Vec<Entry>) {
        self.events.retain(|e| !e.linked);
        self.events.extend(entries.into_iter().map(|entry| Event { entry, linked: true }));
    }

    /// Everything on these days, in order.
    pub fn times(&self, from: i64, to: i64) -> Vec<Shown> {
        let mut out = Vec::new();
        let (a, b) = (CalDate::from_epoch_days(from), CalDate::from_epoch_days(to));
        for (of, e) in self.events.iter().enumerate() {
            if self.calendar(e).is_some_and(|c| c.shown) {
                let times = e.entry.times(a, b, &ahead);
                out.extend(times.into_iter().map(|t| Shown { of, start: t.start, end: t.end, day: t.day, all_day: e.entry.all_day }));
            }
        }
        out.sort_by_key(|t| (t.start, std::cmp::Reverse(t.end), t.of));
        out
    }

    /// The calendar of an event. One whose calendar is gone belongs to the first.
    pub fn calendar(&self, e: &Event) -> Option<&Calendar> {
        let id = if e.linked { LINKED } else { e.entry.calendar.as_str() };
        self.calendars.iter().find(|c| c.id == id).or(self.calendars.first())
    }

    pub fn color(&self, of: usize) -> u32 {
        self.events.get(of).and_then(|e| self.calendar(e)).map_or(0x7D_86A8, |c| c.color)
    }

    pub fn has_linked(&self) -> bool {
        self.events.iter().any(|e| e.linked)
    }

    /// For every day of a year.
    pub fn year(&self, year: i32) -> Vec<Fill> {
        let first = CalDate::new(year, 1, 1).to_epoch_days();
        let days = CalDate::new(year + 1, 1, 1).to_epoch_days() - first;
        let mut out = vec![(0u8, 0u32); days as usize];
        for t in self.times(first, first + days - 1) {
            for day in t.first_day().max(first)..=t.last_day().min(first + days - 1) {
                let (n, color) = &mut out[(day - first) as usize];
                if *n == 0 {
                    *color = self.color(t.of);
                }
                *n = n.saturating_add(1);
            }
        }
        out
    }
}

/// What the shell fetched from links last. Can take a moment: not on the thread of the window.
pub fn read_linked() -> Vec<Entry> {
    let file: PathBuf = aether_core::ini::install_dir().join("cal_cache.ics");
    aether_core::ini::read_text(&file).ok().flatten().map(|text| aether_ical::read(&text)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() -> Data {
        let calendar = |id: &str, shown| Calendar { id: id.into(), name: String::new(), color: 0x10_2030, shown };
        let event = |calendar: &str, start, minutes| Event {
            entry: Entry { calendar: calendar.into(), start, minutes, ..Default::default() },
            linked: false,
        };
        Data {
            events: vec![event("", 20_000 * 1440 + 600, 60), event("off", 20_000 * 1440, 60), event("gone", 20_000 * 1440 + 1380, 60)],
            calendars: vec![calendar("", true), calendar("off", false), calendar(LINKED, true)],
            tasks: Vec::new(),
        }
    }

    #[test]
    fn hidden_calendars_and_lost_ones() {
        let mut d = data();
        let t = d.times(20_000, 20_001);
        assert_eq!(t.iter().map(|t| t.of).collect::<Vec<_>>(), [0, 2]);
        // It ends at midnight, so the next day has nothing of it.
        assert_eq!((t[1].first_day(), t[1].last_day()), (20_000, 20_000));
        d.put_linked(vec![Entry { start: 20_001 * 1440, minutes: 30, ..Default::default() }]);
        assert!(d.has_linked());
        assert_eq!(d.times(20_000, 20_001).len(), 3);
        d.put_linked(Vec::new());
        assert_eq!(d.events.len(), 3);
    }

    #[test]
    fn how_full_a_year_is() {
        let d = data();
        let year = CalDate::from_epoch_days(20_000).year;
        let first = CalDate::new(year, 1, 1).to_epoch_days();
        let all = d.year(year);
        assert_eq!(all[(20_000 - first) as usize], (2, 0x10_2030));
        assert_eq!(all.iter().filter(|(n, _)| *n > 0).count(), 1);
        assert!(all.len() == 365 || all.len() == 366);
    }
}

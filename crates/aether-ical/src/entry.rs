//! Something in a calendar as it is kept: once, with its rule, not once for every day.

use crate::date::CalDate;
use crate::in_order;
use crate::rule::{Rule, Until};
use crate::zone::{Local, Zone};

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Entry {
    pub uid: String,
    pub title: String,
    pub place: String,
    pub notes: String,
    pub url: String,
    /// The first time, in minutes since 1970 as a clock in `zone` shows them.
    pub start: i64,
    /// How long it takes, in minutes. Whole days when `all_day`.
    pub minutes: i64,
    pub all_day: bool,
    pub zone: Zone,
    pub rule: Option<Rule>,
    /// Days on which it does not happen after all, in days since 1970.
    pub except: Vec<i64>,
    /// So many minutes before it begins. Below zero: after, as nine o'clock on a day that has no hours.
    pub reminders: Vec<i32>,
    /// The calendar it belongs to. Empty: the first one.
    pub calendar: String,
    /// Time to work on something without being disturbed.
    pub focus: bool,
}

/// One time that an entry happens, as the clock of this PC shows it, in minutes since 1970.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Time {
    pub start: i64,
    pub end: i64,
    /// The day to put into `except` so that it doesn't happen.
    pub day: i64,
}

impl Entry {
    /// Every time it happens on one of these days, in order. One that began before and still goes on is there too.
    pub fn times(&self, from: CalDate, to: CalDate, local: Local) -> Vec<Time> {
        let (a, b) = (from.to_epoch_days(), to.to_epoch_days());
        let (first, clock) = (self.start.div_euclid(1440), self.start.rem_euclid(1440));
        // Another time zone can be a day ahead or behind.
        let days = match &self.rule {
            Some(rule) => rule.days(first, a - self.minutes / 1440 - 2, b + 1),
            None => vec![first],
        };
        let mut out = Vec::new();
        for day in days.into_iter().filter(|day| !self.except.contains(day)) {
            let wall = day * 1440 + clock;
            if let Some(Until::Utc(until)) = self.rule.as_ref().and_then(|r| r.until) {
                let utc = self.zone.to_utc(wall).unwrap_or_else(|| wall - i64::from(local(wall)));
                if utc > until && !self.all_day {
                    break;
                }
            }
            let start = if self.all_day { wall } else { self.zone.to_local(wall, local) };
            let end = start + self.minutes;
            if start < (b + 1) * 1440 && end.max(start + 1) > a * 1440 {
                out.push(Time { start, end, day });
            }
        }
        in_order(out)
    }

    /// The same, but with the clock of this PC. For one that is kept here from now on.
    pub fn moved_here(mut self, local: Local) -> Entry {
        if self.zone != Zone::Here && !self.all_day {
            let there = self.start;
            self.start = self.zone.to_local(there, local);
            let days = self.start.div_euclid(1440) - there.div_euclid(1440);
            self.except.iter_mut().for_each(|day| *day += days);
            if let Some(rule) = &mut self.rule {
                rule.weekdays.iter_mut().for_each(|(_, day)| *day = (i64::from(*day) + days).rem_euclid(7) as u8);
            }
        }
        self.zone = Zone::Here;
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rule::Freq;

    fn at(y: i32, m: u8, d: u8, hour: i64) -> i64 {
        CalDate::new(y, m, d).to_epoch_days() * 1440 + hour * 60
    }

    #[test]
    fn what_goes_on_is_found_on_every_day() {
        let trip = Entry { start: at(2026, 12, 28, 18), minutes: 5 * 1440, ..Default::default() };
        let day = CalDate::new(2026, 12, 31);
        assert_eq!(trip.times(day, day, &|_| 0), [Time { start: at(2026, 12, 28, 18), end: at(2027, 1, 2, 18), day: CalDate::new(2026, 12, 28).to_epoch_days() }]);
        let later = CalDate::new(2027, 1, 3);
        assert!(trip.times(later, later, &|_| 0).is_empty());
    }

    #[test]
    fn a_meeting_elsewhere_follows_the_clocks_here() {
        // 15 o'clock in UTC every Monday; the clocks here go one hour ahead on 29 March.
        let meeting = Entry { start: at(2026, 3, 23, 15), minutes: 60, zone: Zone::Utc, rule: Some(Rule::new(Freq::Weekly)), ..Default::default() };
        let here = |utc: i64| if utc < at(2026, 3, 29, 1) { 60 } else { 120 };
        let times = meeting.times(CalDate::new(2026, 3, 23), CalDate::new(2026, 3, 31), &here);
        assert_eq!(times.iter().map(|t| t.start).collect::<Vec<_>>(), [at(2026, 3, 23, 16), at(2026, 3, 30, 17)]);
        let without = Entry { except: vec![times[0].day], ..meeting };
        assert_eq!(without.times(CalDate::new(2026, 3, 23), CalDate::new(2026, 3, 31), &here).len(), 1);
    }

    #[test]
    fn moved_here_it_stays_on_its_day() {
        let late = Entry { start: at(2026, 12, 7, 23), minutes: 60, zone: Zone::Utc, rule: Rule::parse("FREQ=WEEKLY;BYDAY=MO"), ..Default::default() };
        let (a, b) = (CalDate::new(2026, 12, 1), CalDate::new(2026, 12, 31));
        let before = late.times(a, b, &|_| 420);
        assert_eq!(late.moved_here(&|_| 420).times(a, b, &|_| 420).iter().map(|t| t.start).collect::<Vec<_>>(), before.iter().map(|t| t.start).collect::<Vec<_>>());
    }
}

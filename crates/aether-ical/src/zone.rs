//! Where a time is meant, and how that place changes its clocks (`VTIMEZONE`).

use std::sync::Arc;

use crate::rule::Rule;

/// How many minutes the clocks of this PC are ahead of UTC at a moment, in minutes since 1970 in UTC. Daylight saving time counts.
pub type Local<'a> = &'a dyn Fn(i64) -> i32;

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum Zone {
    /// Wherever somebody is: 9 o'clock stays 9 o'clock.
    #[default]
    Here,
    Utc,
    Place(Arc<Vec<Change>>),
}

/// Clocks change to `to` minutes ahead of UTC. Times are what a clock there shows, in minutes since 1970.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Change {
    pub first: i64,
    pub from: i32,
    pub to: i32,
    pub rule: Option<Rule>,
    /// Further times without a rule.
    pub more: Vec<i64>,
}

impl Change {
    /// The last time before `wall` that this happened.
    fn before(&self, wall: i64) -> Option<i64> {
        let time = self.first.rem_euclid(1440);
        let ruled = self.rule.as_ref().filter(|_| wall >= self.first).and_then(|rule| {
            let today = wall.div_euclid(1440);
            let days = rule.days(self.first.div_euclid(1440), today - 366, today);
            days.into_iter().rev().map(|day| day * 1440 + time).find(|&at| at <= wall)
        });
        let fixed = self.more.iter().copied().chain([self.first]).filter(|&at| at <= wall).max();
        ruled.max(fixed)
    }
}

/// Minutes ahead of UTC when a clock there shows `wall`.
fn ahead(changes: &[Change], wall: i64) -> i32 {
    let last = changes.iter().filter_map(|c| Some((c.before(wall)?, c.to))).max_by_key(|(at, _)| *at);
    last.map(|(_, to)| to).or_else(|| changes.iter().min_by_key(|c| c.first).map(|c| c.from)).unwrap_or(0)
}

impl Zone {
    /// What the clock of this PC shows when a clock there shows `wall`.
    pub fn to_local(&self, wall: i64, local: Local) -> i64 {
        self.to_utc(wall).map_or(wall, |utc| utc + i64::from(local(utc)))
    }

    /// None: the same everywhere.
    pub fn to_utc(&self, wall: i64) -> Option<i64> {
        match self {
            Zone::Here => None,
            Zone::Utc => Some(wall),
            Zone::Place(changes) => Some(wall - i64::from(ahead(changes, wall))),
        }
    }

    /// What a clock there shows at a moment in UTC. None: that depends on where somebody is.
    pub fn at_utc(&self, utc: i64) -> Option<i64> {
        match self {
            Zone::Here => None,
            Zone::Utc => Some(utc),
            Zone::Place(changes) => {
                let about = utc + i64::from(ahead(changes, utc));
                Some(utc + i64::from(ahead(changes, about)))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::date::CalDate;

    pub fn wall(y: i32, m: u8, d: u8, hour: i64) -> i64 {
        CalDate::new(y, m, d).to_epoch_days() * 1440 + hour * 60
    }

    #[test]
    fn clocks_change_twice_a_year() {
        let change = |first, from, to, rule| Change { first, from, to, rule: Rule::parse(rule), more: Vec::new() };
        let berlin = Zone::Place(Arc::new(vec![
            change(wall(1996, 10, 27, 3), 120, 60, "FREQ=YEARLY;BYMONTH=10;BYDAY=-1SU"),
            change(wall(1981, 3, 29, 2), 60, 120, "FREQ=YEARLY;BYMONTH=3;BYDAY=-1SU"),
        ]));
        for (at, ahead) in [((2026, 1, 15), 1), ((2026, 3, 28), 1), ((2026, 3, 30), 2), ((2026, 7, 1), 2), ((2026, 10, 24), 2), ((2026, 10, 26), 1)] {
            let noon = wall(at.0, at.1, at.2, 12);
            assert_eq!(berlin.to_utc(noon), Some(noon - ahead * 60), "{at:?}");
            assert_eq!(berlin.at_utc(noon - ahead * 60), Some(noon));
        }
        assert_eq!(Zone::Here.to_local(5, &|_| 60), 5);
        assert_eq!(Zone::Utc.to_local(5, &|_| 60), 65);
        assert_eq!(Zone::Place(Arc::default()).to_utc(5), Some(5));
    }
}

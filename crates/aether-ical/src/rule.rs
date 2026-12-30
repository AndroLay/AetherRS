//! How often something comes back (`RRULE`), and on which days.

use crate::date::{CalDate, days_in_month, weekday};

/// So many periods are looked at, at most: 55 years of days. A calendar from the internet can ask for anything.
const MOST: i64 = 20_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Freq {
    Daily,
    Weekly,
    Monthly,
    Yearly,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Until {
    /// This day is the last one.
    Day(CalDate),
    /// Minutes since 1970 in UTC.
    Utc(i64),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rule {
    pub freq: Freq,
    /// Every second week: 2.
    pub every: i64,
    pub count: Option<u32>,
    pub until: Option<Until>,
    /// Days of the week, 0 = Monday, and which one of the month: 2 = the second, -1 = the last, 0 = all of them.
    pub weekdays: Vec<(i8, u8)>,
    /// Days of the month. -1 = the last.
    pub month_days: Vec<i8>,
    pub months: Vec<u8>,
    /// Which of the days in one period, when it isn't all of them. -1 = the last.
    pub places: Vec<i16>,
    /// The day a week begins with, 0 = Monday.
    pub week_start: u8,
}

const WEEKDAYS: [&str; 7] = ["MO", "TU", "WE", "TH", "FR", "SA", "SU"];

impl Rule {
    pub fn new(freq: Freq) -> Rule {
        Rule { freq, every: 1, count: None, until: None, weekdays: Vec::new(), month_days: Vec::new(), months: Vec::new(), places: Vec::new(), week_start: 0 }
    }

    /// From Monday to Friday.
    pub fn on_weekdays() -> Rule {
        Rule { weekdays: (0..5).map(|d| (0, d)).collect(), ..Rule::new(Freq::Weekly) }
    }

    /// None: it repeats in a way that isn't known here.
    pub fn parse(text: &str) -> Option<Rule> {
        let text = text.trim().to_ascii_uppercase();
        let parts = || text.split(';').filter_map(|part| part.split_once('='));
        let freq = match parts().find(|(k, _)| *k == "FREQ")?.1 {
            "DAILY" => Freq::Daily,
            "WEEKLY" => Freq::Weekly,
            "MONTHLY" => Freq::Monthly,
            "YEARLY" => Freq::Yearly,
            _ => return None,
        };
        let mut rule = Rule::new(freq);
        for (key, value) in parts() {
            match key {
                "INTERVAL" => rule.every = value.parse().unwrap_or(1).clamp(1, 1000),
                "COUNT" => rule.count = value.parse().ok(),
                "UNTIL" => {
                    rule.until = crate::read::time(value).map(|t| if t.utc { Until::Utc(t.wall) } else { Until::Day(CalDate::from_epoch_days(t.day())) });
                }
                "BYDAY" => rule.weekdays = value.split(',').filter_map(weekday_of).collect(),
                "BYMONTHDAY" => rule.month_days = numbers(value, 31),
                "BYMONTH" => rule.months = numbers(value, 12),
                "BYSETPOS" => rule.places = numbers(value, 366),
                "WKST" => rule.week_start = weekday_of(value).map_or(0, |(_, day)| day),
                _ => {}
            }
        }
        Some(rule)
    }

    /// As it stands in a file.
    pub fn text(&self) -> String {
        let mut out = String::from(match self.freq {
            Freq::Daily => "FREQ=DAILY",
            Freq::Weekly => "FREQ=WEEKLY",
            Freq::Monthly => "FREQ=MONTHLY",
            Freq::Yearly => "FREQ=YEARLY",
        });
        let mut add = |name: &str, values: Vec<String>| {
            if !values.is_empty() {
                out += &format!(";{name}={}", values.join(","));
            }
        };
        add("INTERVAL", (self.every > 1).then(|| self.every.to_string()).into_iter().collect());
        add("COUNT", self.count.iter().map(u32::to_string).collect());
        add("UNTIL", self.until.iter().map(|until| match until {
            Until::Day(day) => crate::write::day(*day),
            Until::Utc(at) => crate::write::utc(*at),
        }).collect());
        add("BYDAY", self.weekdays.iter().map(|&(nth, day)| {
            let nth = if nth == 0 { String::new() } else { nth.to_string() };
            nth + WEEKDAYS[usize::from(day) % 7]
        }).collect());
        add("BYMONTHDAY", self.month_days.iter().map(i8::to_string).collect());
        add("BYMONTH", self.months.iter().map(u8::to_string).collect());
        add("BYSETPOS", self.places.iter().map(i16::to_string).collect());
        add("WKST", (self.week_start != 0).then(|| WEEKDAYS[usize::from(self.week_start) % 7].into()).into_iter().collect());
        out
    }

    /// The days from `a` to `b` on which something happens that first happened on `start`. All as days since 1970.
    pub fn days(&self, start: i64, a: i64, b: i64) -> Vec<i64> {
        let last = match self.until {
            Some(Until::Day(day)) => b.min(day.to_epoch_days()),
            // In another time zone it can still be the day before. `Entry` looks at the time.
            Some(Until::Utc(at)) => b.min(at.div_euclid(1440) + 1),
            None => b,
        };
        let first = CalDate::from_epoch_days(start);
        let month = |day: CalDate| i64::from(day.year) * 12 + i64::from(day.month) - 1;
        let week = start - (i64::from(weekday(start)) - i64::from(self.week_start)).rem_euclid(7);
        // Periods before `a` can be left out, unless they have to be counted.
        let begin = match self.freq {
            _ if self.count.is_some() => 0,
            Freq::Daily => (a - start) / self.every,
            Freq::Weekly => (a - week) / (7 * self.every),
            Freq::Monthly => (month(CalDate::from_epoch_days(a)) - month(first)) / self.every,
            Freq::Yearly => i64::from(CalDate::from_epoch_days(a).year - first.year) / self.every,
        }
        .max(0);
        let (mut out, mut seen) = (Vec::new(), 0);
        for step in (begin..begin + MOST).map(|period| period * self.every) {
            let (begins, mut days) = match self.freq {
                Freq::Daily => (start + step, self.day(start + step)),
                Freq::Weekly => (week + 7 * step, self.week(week + 7 * step, weekday(start))),
                Freq::Monthly => {
                    let (year, m) = ((month(first) + step).div_euclid(12), (month(first) + step).rem_euclid(12) as u8 + 1);
                    let wanted = self.months.is_empty() || self.months.contains(&m);
                    (CalDate::new(year as i32, m, 1).to_epoch_days(), if wanted { self.month(year as i32, m, first.day) } else { Vec::new() })
                }
                Freq::Yearly => {
                    let year = first.year + step as i32;
                    let months = if self.months.is_empty() { &[first.month][..] } else { &self.months };
                    let days = months.iter().flat_map(|&m| self.month(year, m, first.day)).collect();
                    (CalDate::new(year, 1, 1).to_epoch_days(), days)
                }
            };
            if begins > last {
                break;
            }
            days.sort_unstable();
            days.dedup();
            for day in self.at_places(days).into_iter().filter(|&d| d >= start) {
                seen += 1;
                if day > last || self.count.is_some_and(|count| seen > count) {
                    return out;
                }
                if day >= a {
                    out.push(day);
                }
            }
        }
        out
    }

    fn has_weekday(&self, day: i64) -> bool {
        self.weekdays.is_empty() || self.weekdays.iter().any(|&(_, w)| w == weekday(day))
    }

    fn day(&self, day: i64) -> Vec<i64> {
        let date = CalDate::from_epoch_days(day);
        let of_end = date.day as i8 - days_in_month(date.year, date.month) as i8 - 1;
        let fits = self.has_weekday(day)
            && (self.months.is_empty() || self.months.contains(&date.month))
            && (self.month_days.is_empty() || self.month_days.iter().any(|&d| d == date.day as i8 || d == of_end));
        fits.then_some(day).into_iter().collect()
    }

    fn week(&self, begins: i64, usual: u8) -> Vec<i64> {
        let wanted = |day: i64| if self.weekdays.is_empty() { weekday(day) == usual } else { self.has_weekday(day) };
        (begins..begins + 7).filter(|&day| wanted(day) && (self.months.is_empty() || self.months.contains(&CalDate::from_epoch_days(day).month))).collect()
    }

    fn month(&self, year: i32, month: u8, usual: u8) -> Vec<i64> {
        let first = CalDate::new(year, month, 1).to_epoch_days();
        let len = i64::from(days_in_month(year, month));
        // Counted from 1, or from the end with a number below 0.
        let nth = |n: i64| if n > 0 { n - 1 } else { len + n };
        let day = |n: i64| (0..len).contains(&nth(n)).then_some(first + nth(n));
        if !self.month_days.is_empty() {
            return self.month_days.iter().filter_map(|&n| day(n.into())).filter(|&d| self.has_weekday(d)).collect();
        }
        if self.weekdays.is_empty() {
            return day(usual.into()).into_iter().collect(); // a month without the 31st is left out
        }
        self.weekdays.iter().flat_map(|&(n, w)| {
            let all: Vec<i64> = (first..first + len).filter(|&d| weekday(d) == w).collect();
            match n {
                0 => all,
                n if n > 0 => all.get(n as usize - 1).copied().into_iter().collect(),
                n => all.len().checked_sub(usize::from(n.unsigned_abs())).map(|i| all[i]).into_iter().collect(),
            }
        }).collect()
    }

    fn at_places(&self, days: Vec<i64>) -> Vec<i64> {
        if self.places.is_empty() {
            return days;
        }
        let len = days.len() as i64;
        let mut out: Vec<i64> = self.places.iter().filter_map(|&p| {
            let at = if p > 0 { i64::from(p) - 1 } else { len + i64::from(p) };
            days.get(usize::try_from(at).ok()?).copied()
        }).collect();
        out.sort_unstable();
        out.dedup();
        out
    }
}

/// "MO", "2SU", "-1FR".
fn weekday_of(text: &str) -> Option<(i8, u8)> {
    let text = text.trim();
    let (nth, name) = text.split_at_checked(text.len().checked_sub(2)?)?;
    let day = WEEKDAYS.iter().position(|w| *w == name)? as u8;
    let nth = if nth.is_empty() { 0 } else { nth.parse().ok().filter(|n| (-5..=5).contains(n))? };
    Some((nth, day))
}

fn numbers<T: TryFrom<i32>>(text: &str, most: i32) -> Vec<T> {
    text.split(',').filter_map(|n| n.trim().parse::<i32>().ok()).filter(|n| *n != 0 && n.abs() <= most).filter_map(|n| T::try_from(n).ok()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn days(rule: &str, start: (i32, u8, u8), a: (i32, u8, u8), b: (i32, u8, u8)) -> Vec<(u8, u8)> {
        let day = |(y, m, d)| CalDate::new(y, m, d).to_epoch_days();
        let found = Rule::parse(rule).unwrap().days(day(start), day(a), day(b));
        found.into_iter().map(CalDate::from_epoch_days).map(|d| (d.month, d.day)).collect()
    }

    #[test]
    fn days_of_a_rule() {
        let dec = ((2026, 12, 1), (2026, 12, 31));
        let of = |rule: &str, start| days(rule, start, dec.0, dec.1);
        assert_eq!(of("FREQ=WEEKLY;BYDAY=MO,FR;UNTIL=20261212", (2026, 11, 2)), [(12, 4), (12, 7), (12, 11)]);
        assert_eq!(of("FREQ=WEEKLY;INTERVAL=2", (2026, 11, 24)), [(12, 8), (12, 22)]);
        assert_eq!(of("FREQ=DAILY;COUNT=4", (2026, 11, 29)), [(12, 1), (12, 2)]);
        assert_eq!(of("FREQ=MONTHLY;BYDAY=2TU", (2026, 1, 13)), [(12, 8)]);
        assert_eq!(of("FREQ=MONTHLY;BYDAY=-1FR", (2026, 1, 30)), [(12, 25)]);
        assert_eq!(of("FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1", (2026, 1, 30)), [(12, 31)]);
        assert_eq!(of("FREQ=YEARLY", (2020, 12, 25)), [(12, 25)]);
        assert_eq!(of("FREQ=YEARLY;BYMONTH=12;BYMONTHDAY=-1", (2020, 12, 31)), [(12, 31)]);
        assert_eq!(days("FREQ=MONTHLY", (2027, 1, 31), (2027, 1, 1), (2027, 5, 31)), [(1, 31), (3, 31), (5, 31)]);
        assert_eq!(days("FREQ=YEARLY", (2024, 2, 29), (2025, 1, 1), (2028, 12, 31)), [(2, 29)]);
    }

    #[test]
    fn a_rule_is_written_as_it_was_read() {
        for text in ["FREQ=DAILY", "FREQ=WEEKLY;INTERVAL=2;COUNT=5;BYDAY=MO,WE", "FREQ=MONTHLY;UNTIL=20261231;BYDAY=-1FR", "FREQ=YEARLY;UNTIL=20261231T170000Z;BYMONTHDAY=-1;BYMONTH=2,12;BYSETPOS=1;WKST=SU"] {
            assert_eq!(Rule::parse(text).unwrap().text(), text);
        }
        assert!(Rule::parse("FREQ=SECONDLY").is_none() && Rule::parse("nothing").is_none());
    }

    #[test]
    fn a_strange_rule_ends() {
        let far = Rule::parse("FREQ=DAILY;COUNT=4000000000;BYMONTH=2;BYMONTHDAY=31").unwrap();
        assert!(far.days(0, 0, i64::from(i32::MAX)).is_empty());
        assert!(Rule::parse("FREQ=YEARLY;INTERVAL=1000").unwrap().days(-700_000, 20_000, 20_400).len() <= 1);
    }
}

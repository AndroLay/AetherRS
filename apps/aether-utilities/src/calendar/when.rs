//! Dates and times as this PC writes them. Days are counted since 1970, minutes since midnight.

use aether_core::local_time;
use aether_ical::CalDate;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::SYSTEMTIME;
use windows::Win32::Globalization::{
    GetDateFormatEx, GetLocaleInfoEx, GetTimeFormatEx, ENUM_DATE_FORMATS_FLAGS, LOCALE_IFIRSTDAYOFWEEK, TIME_NOSECONDS,
};

/// The day and the minute it is now.
pub fn now() -> (i64, i64) {
    let utc = local_time::now();
    let here = utc + i64::from(local_time::ahead(utc));
    (here.div_euclid(1440), here.rem_euclid(1440))
}

/// Milliseconds until the clock shows another minute.
pub fn next_minute() -> u32 {
    let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis() % 60_000;
    // A little later, so that it is surely over.
    60_050 - ms as u32
}

/// 0 = Monday, as chosen in Windows.
pub fn week_start() -> u8 {
    let mut b = [0u16; 4];
    // SAFETY: room for the one digit and its zero.
    let n = unsafe { GetLocaleInfoEx(PCWSTR::null(), LOCALE_IFIRSTDAYOFWEEK, Some(&mut b)) };
    if n > 0 { (b[0].wrapping_sub(u16::from(b'0')) as u8).min(6) } else { 0 }
}

fn moment(day: i64, minute: i64) -> SYSTEMTIME {
    let d = CalDate::from_epoch_days(day);
    SYSTEMTIME {
        wYear: d.year.clamp(1601, 9999) as u16,
        wMonth: d.month.into(),
        wDay: d.day.into(),
        wHour: (minute / 60) as u16,
        wMinute: (minute % 60) as u16,
        ..Default::default()
    }
}

/// How a date is written.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Form {
    /// Thursday, 31 December 2026
    Full,
    /// Thu, 31 Dec 2026
    Short,
    /// Thu, 31 Dec
    Brief,
    /// December 2026
    Month,
    /// Dec 2026
    BriefMonth,
    /// December
    LongMonth,
    /// Dec
    OnlyMonth,
    /// Thu
    Weekday,
    /// 31 Dec
    DayMonth,
}

pub fn date(day: i64, form: Form) -> String {
    let form = match form {
        Form::Full => w!("dddd, d MMMM yyyy"),
        Form::Short => w!("ddd, d MMM yyyy"),
        Form::Brief => w!("ddd, d MMM"),
        Form::Month => w!("MMMM yyyy"),
        Form::BriefMonth => w!("MMM yyyy"),
        Form::LongMonth => w!("MMMM"),
        Form::OnlyMonth => w!("MMM"),
        Form::Weekday => w!("ddd"),
        Form::DayMonth => w!("d MMM"),
    };
    let mut b = [0u16; 80];
    // SAFETY: a constant form, and the length of `b` goes along.
    let n = unsafe { GetDateFormatEx(aether_core::lang::locale(), ENUM_DATE_FORMATS_FLAGS(0), Some(&moment(day, 0)), form, Some(&mut b), PCWSTR::null()) };
    String::from_utf16_lossy(&b[..(n.max(1) - 1) as usize])
}

/// "14:30" or "2:30 PM", as in Windows. Midnight at the end of a day is 0:00.
pub fn time(minute: i64) -> String {
    let mut b = [0u16; 32];
    // SAFETY: the length of `b` goes along.
    let n = unsafe { GetTimeFormatEx(PCWSTR::null(), TIME_NOSECONDS, Some(&moment(0, minute.rem_euclid(1440))), PCWSTR::null(), Some(&mut b)) };
    String::from_utf16_lossy(&b[..(n.max(1) - 1) as usize])
}

/// "45m", "1h", "1h 30m", "2d"
pub fn long(minutes: i64) -> String {
    match (minutes / 1440, minutes / 60 % 24, minutes % 60) {
        (0, 0, m) => format!("{m}m"),
        (0, h, 0) => format!("{h}h"),
        (0, h, m) => format!("{h}h {m}m"),
        (d, 0, 0) => format!("{d}d"),
        (d, h, _) => format!("{d}d {h}h"),
    }
}

/// The first day of the month that this day is in, moved by some months.
pub fn month_of(day: i64, more: i32) -> i64 {
    let d = CalDate::from_epoch_days(day);
    let months = d.year * 12 + i32::from(d.month) - 1 + more;
    CalDate::new(months.div_euclid(12), months.rem_euclid(12) as u8 + 1, 1).to_epoch_days()
}

/// The same day of another month, or the last one there.
pub fn same_day_in(day: i64, month: i64) -> i64 {
    let d = CalDate::from_epoch_days(day);
    let m = CalDate::from_epoch_days(month);
    month + i64::from(d.day.min(aether_ical::days_in_month(m.year, m.month))) - 1
}

/// The first day of the week that this day is in.
pub fn week_of(day: i64, start: u8) -> i64 {
    day - (i64::from(aether_ical::weekday(day)) - i64::from(start)).rem_euclid(7)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(y: i32, m: u8, d: u8) -> i64 {
        CalDate::new(y, m, d).to_epoch_days()
    }

    #[test]
    fn months_and_weeks() {
        assert_eq!(month_of(day(2026, 12, 31), 0), day(2026, 12, 1));
        assert_eq!(month_of(day(2026, 12, 31), 2), day(2027, 2, 1));
        assert_eq!(month_of(day(2026, 1, 5), -1), day(2025, 12, 1));
        assert_eq!(same_day_in(day(2026, 12, 31), day(2027, 2, 1)), day(2027, 2, 28));
        // 31 December 2026 is a Thursday.
        assert_eq!(week_of(day(2026, 12, 31), 0), day(2026, 12, 28));
        assert_eq!(week_of(day(2026, 12, 31), 6), day(2026, 12, 27));
        assert_eq!(week_of(day(2026, 12, 28), 0), day(2026, 12, 28));
    }

    #[test]
    fn lengths() {
        assert_eq!([45, 60, 90, 1440, 1500].map(long), ["45m", "1h", "1h 30m", "1d", "1d 1h"]);
        assert!((50..=60_050).contains(&next_minute()));
    }
}

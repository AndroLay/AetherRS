//! The clock of this PC at any moment, daylight saving time included.

use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTimeEx};

/// Minutes from 1601, where Windows begins to count, to 1970.
const TO_1970: i64 = 11_644_473_600 / 60;
const TICKS: i64 = 60 * 10_000_000;

/// Minutes since 1970, in UTC.
pub fn now() -> i64 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    (since.as_secs() / 60) as i64
}

/// How many minutes the clock here is ahead of UTC at a moment, in minutes since 1970 in UTC.
pub fn ahead(utc: i64) -> i32 {
    // Between 1601 and the year 9999 Windows knows an answer.
    let ticks = (utc.clamp(-TO_1970 + 2880, 4_000_000_000) + TO_1970) * TICKS;
    let there = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let (mut utc, mut local, mut here) = (SYSTEMTIME::default(), SYSTEMTIME::default(), FILETIME::default());
    // SAFETY: three conversions of numbers; every place written to lives through the call.
    let done = unsafe {
        FileTimeToSystemTime(&there, &mut utc)
            .and_then(|()| SystemTimeToTzSpecificLocalTimeEx(None, &utc, &mut local))
            .and_then(|()| SystemTimeToFileTime(&local, &mut here))
    };
    let here = i64::from(here.dwHighDateTime) << 32 | i64::from(here.dwLowDateTime);
    if done.is_ok() { ((here - ticks) / TICKS) as i32 } else { 0 }
}

/// Date and time in the way of the chosen language.
pub fn short(t: std::time::SystemTime) -> String {
    use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows::Win32::Globalization::{GetDateFormatEx, GetTimeFormatEx, DATE_SHORTDATE, TIME_NOSECONDS};
    use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
    let since = t.duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64 / 100) + 116_444_736_000_000_000;
    let ft = FILETIME { dwLowDateTime: since as u32, dwHighDateTime: (since >> 32) as u32 };
    let (mut utc, mut st) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    let (mut d, mut c) = ([0u16; 64], [0u16; 64]);
    // SAFETY: local buffers and structures.
    unsafe {
        if FileTimeToSystemTime(&ft, &mut utc).is_err() || SystemTimeToTzSpecificLocalTime(None, &utc, &mut st).is_err() {
            return String::new();
        }
        GetDateFormatEx(crate::lang::locale(), DATE_SHORTDATE, Some(&st), None, Some(&mut d), None);
        GetTimeFormatEx(crate::lang::locale(), TIME_NOSECONDS, Some(&st), None, Some(&mut c));
    }
    format!("{}  {}", crate::wide::from_wide(&d), crate::wide::from_wide(&c))
}

/// What to say at this hour. The notch and Settings greet with the same words.
pub fn greeting(hour: u16) -> &'static str {
    match hour {
        0..=3 => "Good night",
        4..=10 => "Good morning",
        11..=17 => "Good afternoon",
        _ => "Good evening",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_hour_has_its_greeting() {
        for (hour, says) in [(0, "night"), (3, "night"), (4, "morning"), (10, "morning"), (11, "afternoon"), (17, "afternoon"), (18, "evening"), (23, "evening")] {
            assert_eq!(greeting(hour), format!("Good {says}"), "{hour}");
        }
    }

    #[test]
    fn the_clock_here_is_never_far_from_utc() {
        for at in [i64::MIN, -200_000_000, 0, now(), now() + 6 * 43_200, i64::MAX] {
            assert!(ahead(at).abs() <= 14 * 60, "{at}");
        }
    }
}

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clock_here_is_never_far_from_utc() {
        for at in [i64::MIN, -200_000_000, 0, now(), now() + 6 * 43_200, i64::MAX] {
            assert!(ahead(at).abs() <= 14 * 60, "{at}");
        }
    }
}

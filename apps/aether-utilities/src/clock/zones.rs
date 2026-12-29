//! The time in other cities. Windows knows the zones, with their summer times.

use std::cell::RefCell;
use windows::Win32::Foundation::SYSTEMTIME;
use windows::Win32::System::SystemInformation::{GetLocalTime, GetSystemTime};
use windows::Win32::System::Time::{EnumDynamicTimeZoneInformation, SystemTimeToTzSpecificLocalTimeEx, DYNAMIC_TIME_ZONE_INFORMATION};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct There {
    pub hour: u16,
    pub minute: u16,
    /// Days ahead of here: -1, 0, or 1.
    pub day: i32,
    /// Minutes ahead of here.
    pub ahead: i32,
}

thread_local! {
    static KNOWN: RefCell<Vec<(String, DYNAMIC_TIME_ZONE_INFORMATION)>> = const { RefCell::new(Vec::new()) };
}

fn zone(key: &str) -> Option<DYNAMIC_TIME_ZONE_INFORMATION> {
    KNOWN.with(|k| {
        if let Some(z) = k.borrow().iter().find(|z| z.0 == key) {
            return Some(z.1);
        }
        for i in 0..400 {
            let mut z = DYNAMIC_TIME_ZONE_INFORMATION::default();
            // SAFETY: output structure owned here.
            if unsafe { EnumDynamicTimeZoneInformation(i, &mut z) } != 0 {
                break;
            }
            if crate::wide::from_wide(&z.TimeZoneKeyName) == key {
                k.borrow_mut().push((key.to_string(), z));
                return Some(z);
            }
        }
        None
    })
}

fn minutes(t: &SYSTEMTIME) -> i64 {
    crate::widget_logic::days_from_civil(i32::from(t.wYear), u32::from(t.wMonth), u32::from(t.wDay)) * 1440 + i64::from(t.wHour) * 60 + i64::from(t.wMinute)
}

/// Now in a Windows time zone ("Tokyo Standard Time").
pub fn there(key: &str) -> Option<There> {
    let z = zone(key)?;
    // SAFETY: no parameters.
    let (utc, here) = unsafe { (GetSystemTime(), GetLocalTime()) };
    let mut t = SYSTEMTIME::default();
    // SAFETY: all structures are owned here.
    unsafe { SystemTimeToTzSpecificLocalTimeEx(Some(&z), &utc, &mut t) }.ok()?;
    let (a, b) = (minutes(&t), minutes(&here));
    Some(There { hour: t.wHour, minute: t.wMinute, day: (a.div_euclid(1440) - b.div_euclid(1440)) as i32, ahead: (a - b) as i32 })
}

/// "+2 h", "−5:30 h"; nothing for the same time.
pub fn difference(ahead: i32) -> String {
    let (sign, m) = (if ahead < 0 { "\u{2212}" } else { "+" }, ahead.abs());
    match (m / 60, m % 60) {
        (0, 0) => String::new(),
        (h, 0) => format!("{sign}{h} h"),
        (h, m) => format!("{sign}{h}:{m:02} h"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zones_are_known_and_differences_readable() {
        let (jakarta, tokyo) = (there("SE Asia Standard Time").unwrap(), there("Tokyo Standard Time").unwrap());
        assert!((tokyo.ahead - jakarta.ahead - 120).abs() <= 1);
        assert!(there("Nowhere Standard Time").is_none());
        assert_eq!([difference(120), difference(-330), difference(0)], ["+2 h", "\u{2212}5:30 h", ""]);
    }
}

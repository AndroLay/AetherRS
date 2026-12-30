//! Time and date as texts, in the form Windows' settings ask for.

use windows::Win32::Globalization::{
    DATE_LONGDATE, DATE_SHORTDATE, ENUM_DATE_FORMATS_FLAGS, GetDateFormatEx, GetLocaleInfoEx, GetUserDefaultLocaleName,
    LOCALE_IFIRSTDAYOFWEEK, LOCALE_STIMEFORMAT,
};
use windows::Win32::System::SystemInformation::GetLocalTime;
use crate::reg;
use crate::prelude::*;

/// DYNAMIC_TIME_ZONE_INFORMATION, for the TimeZoneKeyName that is English in every Windows language.
#[repr(C)]
#[allow(dead_code)]
pub(super) struct DynTzInfo {
    pub(super) bias: i32,
    pub(super) standard_name: [u16; 32],
    pub(super) standard_date: SYSTEMTIME,
    pub(super) standard_bias: i32,
    pub(super) daylight_name: [u16; 32],
    pub(super) daylight_date: SYSTEMTIME,
    pub(super) daylight_bias: i32,
    pub(super) time_zone_key_name: [u16; 128],
    pub(super) dynamic_daylight_time_disabled: u8,
}

impl Default for DynTzInfo {
    fn default() -> Self {
        // SAFETY: all-zero is a valid bit pattern for POD Win32 struct.
        unsafe { std::mem::zeroed() }
    }
}

/// The day a week begins with: 0 = Monday ... 6 = Sunday, as `w12_month_grid` counts.
pub fn first_weekday() -> i32 {
    let mut b = [0u16; 4];
    let n = unsafe { GetLocaleInfoEx(PCWSTR::null(), LOCALE_IFIRSTDAYOFWEEK, Some(&mut b[..])) };
    if n > 0 && (b'0' as u16..=b'6' as u16).contains(&b[0]) { (b[0] - b'0' as u16) as i32 } else { 0 }
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetDynamicTimeZoneInformation(lp_time_zone_information: *mut DynTzInfo) -> u32;
}

pub(super) const TIME_ZONE_ID_DAYLIGHT: u32 = 2;
pub(super) const TIME_ZONE_ID_INVALID: u32 = u32::MAX;

/// The date `st` as text (GetDateFormatEx). None on failure.
pub(super) fn date_text(locale: PCWSTR, flags: ENUM_DATE_FORMATS_FLAGS, st: &SYSTEMTIME, fmt: PCWSTR, cch: usize) -> Option<String> {
    let mut buf = vec![0u16; cch];
    let n = unsafe {
        GetDateFormatEx(locale, flags, Some(st as *const SYSTEMTIME), fmt, Some(&mut buf[..]), PCWSTR::null())
    };
    if n <= 0 {
        return None;
    }
    let len = (n as usize).saturating_sub(1).min(cch);
    Some(String::from_utf16_lossy(&buf[..len]))
}

/// The user's locale (e.g. `"id-ID"`, `"en-US"`, `"ja-JP"`).
pub(super) fn user_locale_name() -> String {
    let mut buf = [0u16; 85];
    let n = unsafe { GetUserDefaultLocaleName(&mut buf) };
    if n > 1 {
        from_wide(&buf[..(n as usize - 1)])
    } else {
        String::new()
    }
}

/// The short time format chosen in Windows (`LOCALE_STIMEFORMAT`, e.g. `"HH.mm"` or `"h:mm tt"`).
pub(super) fn win_time_fmt() -> (bool, &'static str) {
    let mut buf = [0u16; 64];
    let n = unsafe { GetLocaleInfoEx(PCWSTR::null(), LOCALE_STIMEFORMAT, Some(&mut buf[..])) };
    if n > 1 {
        let s = from_wide(&buf[..(n as usize - 1)]);
        crate::ui_logic::w12_parse_win_time_fmt(&s)
    } else {
        (true, ":")
    }
}

/// A time of day as the clock shows it, without seconds. `at` in minutes; whole days are left out.
pub fn time_text(at: i64) -> String {
    let fmt_mode = crate::prefs::look(crate::bar_fields::Look::ClockForm) as u8;
    let (win_24h, win_sep) = if fmt_mode == 0 { win_time_fmt() } else { (true, ":") };
    let minute = at.rem_euclid(1440) as u16;
    crate::ui_logic::w12_format_time(minute / 60, minute % 60, 0, fmt_mode, false, win_24h, win_sep)
}

/// "Thu, 31 Dec", in the language of the date.
pub fn short_day(year: i32, month: u8, day: u8) -> Option<String> {
    let st = SYSTEMTIME { wYear: year as u16, wMonth: month.into(), wDay: day.into(), ..Default::default() };
    date_text(PCWSTR::null(), ENUM_DATE_FORMATS_FLAGS(0), &st, windows::core::w!("ddd, d MMM"), 48)
}

/// Clock, time zone and date, from the Windows locale and AetherRS Settings. Written to TIME, TZ, TIME_TZ, DATE and
/// DATE_SHORT.
pub fn clock_update() {
    use crate::bar_fields::Look;
    let st = unsafe { GetLocalTime() };
    let fmt_mode = crate::prefs::look(Look::ClockForm) as u8;
    let show_sec = crate::prefs::look_on(Look::ClockSec);
    let tz_mode = crate::prefs::look(Look::ClockZone) as u8;
    let date_mode = crate::prefs::look(Look::ClockDate) as u8;

    let (win_24h, win_sep) = if fmt_mode == 0 { win_time_fmt() } else { (true, ":") };
    let time = crate::ui_logic::w12_format_time(
        st.wHour, st.wMinute, st.wSecond, fmt_mode, show_sec, win_24h, win_sep,
    );

    let mut dtzi = DynTzInfo::default();
    let r = unsafe { GetDynamicTimeZoneInformation(&mut dtzi) };
    let is_dst = r == TIME_ZONE_ID_DAYLIGHT;
    let bias = if r != TIME_ZONE_ID_INVALID {
        dtzi.bias + if is_dst { dtzi.daylight_bias } else { dtzi.standard_bias }
    } else {
        0
    };
    let off = -bias; // minutes ahead of UTC
    let key_name = from_wide(&dtzi.time_zone_key_name);
    let locale = user_locale_name();
    let geo = reg::get_string(r"Control Panel\International\Geo", "Name").unwrap_or_default();

    let tz = crate::ui_logic::w12_tz_label(&key_name, is_dst, off, &locale, &geo, tz_mode);
    let time_tz = if tz.is_empty() {
        time.clone()
    } else {
        format!("{} {}", time, tz)
    };

    // Long date (desktop widget & tooltip) follows user's Windows locale (or ISO if chosen).
    let long_d = if date_mode == 2 {
        Some(format!("{:04}-{:02}-{:02}", st.wYear, st.wMonth, st.wDay))
    } else {
        date_text(crate::lang::locale(), DATE_LONGDATE, &st, PCWSTR::null(), 64)
            .or_else(|| date_text(crate::lang::locale(), ENUM_DATE_FORMATS_FLAGS(0), &st, w!("dddd, d MMMM yyyy"), 64))
    };
    if let Some(d) = long_d {
        *DATE.borrow_mut() = d;
    }

    // Short date (second line of the taskbar clock): system locale (e.g. "Tue, Dec 1"), short numeric, or ISO.
    let short_d = match date_mode {
        1 => date_text(PCWSTR::null(), DATE_SHORTDATE, &st, PCWSTR::null(), 48),
        2 => Some(format!("{:04}-{:02}-{:02}", st.wYear, st.wMonth, st.wDay)),
        _ => date_text(crate::lang::locale(), ENUM_DATE_FORMATS_FLAGS(0), &st, w!("ddd, d MMM"), 48)
            .or_else(|| date_text(PCWSTR::null(), DATE_SHORTDATE, &st, PCWSTR::null(), 48)),
    };
    if let Some(d) = short_d {
        *DATE_SHORT.borrow_mut() = d;
    }

    *TIME.borrow_mut() = time;
    *TZ.borrow_mut() = tz;
    *TIME_TZ.borrow_mut() = time_tz;
}

pub static TIME: SyncCell<RefCell<String>> = SyncCell::new(RefCell::new(String::new()));
pub static TZ: SyncCell<RefCell<String>> = SyncCell::new(RefCell::new(String::new()));
pub static TIME_TZ: SyncCell<RefCell<String>> = SyncCell::new(RefCell::new(String::new()));
pub static DATE: SyncCell<RefCell<String>> = SyncCell::new(RefCell::new(String::new()));
pub static DATE_SHORT: SyncCell<RefCell<String>> = SyncCell::new(RefCell::new(String::new()));

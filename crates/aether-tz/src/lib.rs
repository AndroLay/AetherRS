//! `aether-tz`: zero-dependency universal Windows time-zone label resolver and clock formatter.
//!
//! Resolves canonical Windows `TimeZoneKeyName` values (from `GetDynamicTimeZoneInformation`),
//! DST state, UTC offset, user locale, and ISO-2 Geo region into clean, collision-free regional
//! abbreviations worldwide (e.g. `WIB`/`WITA`/`WIT` in Indonesia, `ICT` in Thailand/Vietnam,
//! `SGT`/`MYT`/`PHT` in SEA, `JST`/`KST` in East Asia, `EST`/`EDT`/`PST`/`PDT` in North America,
//! `GMT`/`BST`/`CET`/`CEST` in Europe, `IST` in India, or clean `UTC±H` fallbacks).

#![forbid(unsafe_code)]

/// Display mode for the time-zone suffix next to a clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TzLabelMode {
    /// Smart global abbreviation based on Windows `TimeZoneKeyName`, DST, locale, and Geo region.
    Auto = 0,
    /// Explicit `UTC`, `UTC+H`, or `UTC+H:MM` offset.
    UtcOffset = 1,
    /// Hide the time-zone label completely.
    Hidden = 2,
}

impl TzLabelMode {
    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::UtcOffset,
            2 => Self::Hidden,
            _ => Self::Auto,
        }
    }
}

/// Hour formatting mode for local clocks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClockFormat {
    /// Follow the active Windows user locale (`LOCALE_STIMEFORMAT`).
    System = 0,
    /// Always use 24-hour time (`HH:MM` or `HH:MM:SS`).
    Hour24 = 1,
    /// Always use 12-hour time (`h:MM AM/PM` or `h:MM:SS AM/PM`).
    Hour12 = 2,
}

impl ClockFormat {
    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Hour24,
            2 => Self::Hour12,
            _ => Self::System,
        }
    }
}

/// Format an offset in minutes ahead of UTC into a universal `UTC`, `UTC+H`, or `UTC+H:MM` label.
pub fn format_utc_offset(off_min: i32) -> String {
    if off_min == 0 {
        return "UTC".to_string();
    }
    let sign = if off_min >= 0 { '+' } else { '-' };
    let abs = off_min.unsigned_abs();
    let h = abs / 60;
    let m = abs % 60;
    if m == 0 {
        format!("UTC{}{}", sign, h)
    } else {
        format!("UTC{}{}:{:02}", sign, h, m)
    }
}

/// Parse Windows `LOCALE_STIMEFORMAT` (e.g. `"HH.mm"`, `"h:mm tt"`, `"HH:mm"`) into `(is_24h, sep)`.
pub fn parse_win_time_fmt(fmt: &str) -> (bool, &'static str) {
    let is_24h = fmt.contains('H') || !fmt.contains('h');
    let sep = if fmt.contains('.') && !fmt.contains(':') { "." } else { ":" };
    (is_24h, sep)
}

/// Format local clock time with optional seconds and System / 24h / 12h modes.
pub fn format_time(
    hour: u16,
    minute: u16,
    second: u16,
    mode: ClockFormat,
    show_sec: bool,
    win_24h: bool,
    win_sep: &str,
) -> String {
    let use_24h = match mode {
        ClockFormat::Hour24 => true,
        ClockFormat::Hour12 => false,
        ClockFormat::System => win_24h,
    };
    let sep = if mode == ClockFormat::System && !win_sep.is_empty() { win_sep } else { ":" };
    if use_24h {
        if show_sec {
            format!("{:02}{}{:02}{}{:02}", hour, sep, minute, sep, second)
        } else {
            format!("{:02}{}{:02}", hour, sep, minute)
        }
    } else {
        let pm = hour >= 12;
        let h12 = match hour % 12 {
            0 => 12,
            h => h,
        };
        let suffix = if pm { "PM" } else { "AM" };
        if show_sec {
            format!("{}{}{:02}{}{:02} {}", h12, sep, minute, sep, second, suffix)
        } else {
            format!("{}{}{:02} {}", h12, sep, minute, suffix)
        }
    }
}

/// Universal, collision-free time-zone label from Windows `TimeZoneKeyName` (English canonical key),
/// DST state, UTC offset (minutes ahead of UTC), user locale (e.g. `"id-ID"`, `"en-US"`), and
/// Windows Geo ISO-2 country code (e.g. `"ID"`, `"SG"`, `"JP"`, `"US"`).
pub fn tz_label(
    key_name: &str,
    is_dst: bool,
    off_min: i32,
    locale: &str,
    geo: &str,
    mode: TzLabelMode,
) -> String {
    match mode {
        TzLabelMode::Hidden => return String::new(),
        TzLabelMode::UtcOffset => return format_utc_offset(off_min),
        TzLabelMode::Auto => {}
    }

    let loc = locale.to_ascii_lowercase();
    let geo_up = geo.trim().to_ascii_uppercase();
    let is_id = geo_up == "ID" || loc.starts_with("id") || loc.ends_with("-id");

    // Indonesian regional labels (WIB/WITA/WIT) apply when the user's region/locale is Indonesia
    // so users in Thailand/Vietnam (+7), Singapore/Malaysia/China (+8), or Japan/Korea (+9)
    // automatically see their own local abbreviations with zero collision.
    if is_id {
        match off_min {
            420 => return "WIB".to_string(),
            480 => return "WITA".to_string(),
            540 => return "WIT".to_string(),
            _ => {}
        }
    }

    let key = key_name.trim();
    let mapped: Option<&str> = match key {
        "UTC" | "Coordinated Universal Time" => Some("UTC"),
        "GMT Standard Time" => Some(if is_dst { "BST" } else { "GMT" }),
        "Greenwich Standard Time" => Some("GMT"),
        "W. Europe Standard Time"
        | "Central Europe Standard Time"
        | "Central European Standard Time"
        | "Romance Standard Time" => Some(if is_dst { "CEST" } else { "CET" }),
        "FLE Standard Time"
        | "GTB Standard Time"
        | "E. Europe Standard Time"
        | "Egypt Standard Time"
        | "Middle East Standard Time"
        | "Jordan Standard Time"
        | "Syria Standard Time"
        | "West Bank Standard Time" => Some(if is_dst { "EEST" } else { "EET" }),
        "Israel Standard Time" => Some(if is_dst { "IDT" } else { "IST" }),
        "Turkey Standard Time" => Some("TRT"),
        "Russian Standard Time" => Some("MSK"),
        "Atlantic Standard Time" => Some(if is_dst { "ADT" } else { "AST" }),
        "Newfoundland Standard Time" => Some(if is_dst { "NDT" } else { "NST" }),
        "Eastern Standard Time" | "US Eastern Standard Time" | "Eastern Standard Time (Mexico)" => {
            Some(if is_dst { "EDT" } else { "EST" })
        }
        "Central Standard Time" | "Central Standard Time (Mexico)" => {
            Some(if is_dst { "CDT" } else { "CST" })
        }
        "Mountain Standard Time" | "US Mountain Standard Time" | "Mountain Standard Time (Mexico)" => {
            Some(if is_dst { "MDT" } else { "MST" })
        }
        "Pacific Standard Time" | "Pacific Standard Time (Mexico)" => {
            Some(if is_dst { "PDT" } else { "PST" })
        }
        "Alaskan Standard Time" => Some(if is_dst { "AKDT" } else { "AKST" }),
        "Hawaiian Standard Time" => Some("HST"),
        "SE Asia Standard Time" => Some("ICT"),
        "Singapore Standard Time" => match geo_up.as_str() {
            "MY" => Some("MYT"),
            "PH" => Some("PHT"),
            "BN" => Some("BNT"),
            _ if loc.starts_with("ms") => Some("MYT"),
            _ if loc.starts_with("fil") || loc.ends_with("-ph") => Some("PHT"),
            _ => Some("SGT"),
        },
        "China Standard Time" => match geo_up.as_str() {
            "HK" => Some("HKT"),
            "MO" => Some("MST"),
            _ if loc.ends_with("-hk") => Some("HKT"),
            _ => Some("CST"),
        },
        "Taipei Standard Time" => Some("CST"),
        "Tokyo Standard Time" => Some("JST"),
        "Korea Standard Time" => Some("KST"),
        "India Standard Time" | "Sri Lanka Standard Time" => Some("IST"),
        "Pakistan Standard Time" => Some("PKT"),
        "Bangladesh Standard Time" => Some("BST"),
        "Nepal Standard Time" => Some("NPT"),
        "Myanmar Standard Time" => Some("MMT"),
        "Arabian Standard Time" => Some("GST"),
        "Arab Standard Time" | "Arabic Standard Time" => Some("AST"),
        "Iran Standard Time" => Some(if is_dst { "IRDT" } else { "IRST" }),
        "W. Australia Standard Time" => Some("AWST"),
        "Cen. Australia Standard Time" | "AUS Central Standard Time" => {
            Some(if is_dst { "ACDT" } else { "ACST" })
        }
        "AUS Eastern Standard Time" | "E. Australia Standard Time" | "Tasmania Standard Time" => {
            Some(if is_dst { "AEDT" } else { "AEST" })
        }
        "New Zealand Standard Time" => Some(if is_dst { "NZDT" } else { "NZST" }),
        "E. South America Standard Time" => Some("BRT"),
        "Argentina Standard Time" => Some("ART"),
        "SA Pacific Standard Time" => Some("COT"),
        "South Africa Standard Time" => Some("SAST"),
        "W. Central Africa Standard Time" => Some("WAT"),
        "E. Africa Standard Time" => Some("EAT"),
        _ => None,
    };

    if let Some(code) = mapped {
        return code.to_string();
    }
    format_utc_offset(off_min)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disambiguates_shared_offsets_globally() {
        assert_eq!(tz_label("SE Asia Standard Time", false, 420, "id-ID", "ID", TzLabelMode::Auto), "WIB");
        assert_eq!(tz_label("SE Asia Standard Time", false, 420, "th-TH", "TH", TzLabelMode::Auto), "ICT");
        assert_eq!(tz_label("Singapore Standard Time", false, 480, "en-SG", "SG", TzLabelMode::Auto), "SGT");
        assert_eq!(tz_label("Singapore Standard Time", false, 480, "ms-MY", "MY", TzLabelMode::Auto), "MYT");
        assert_eq!(tz_label("Tokyo Standard Time", false, 540, "ja-JP", "JP", TzLabelMode::Auto), "JST");
        assert_eq!(tz_label("Eastern Standard Time", true, -240, "en-US", "US", TzLabelMode::Auto), "EDT");
        assert_eq!(tz_label("India Standard Time", false, 330, "en-IN", "IN", TzLabelMode::UtcOffset), "UTC+5:30");
        assert_eq!(tz_label("UTC", false, 0, "en-US", "US", TzLabelMode::Hidden), "");
    }

    #[test]
    fn formats_system_24h_and_12h_clocks() {
        assert_eq!(parse_win_time_fmt("HH.mm"), (true, "."));
        assert_eq!(format_time(14, 5, 9, ClockFormat::System, false, true, "."), "14.05");
        assert_eq!(format_time(14, 5, 9, ClockFormat::Hour24, true, false, ":"), "14:05:09");
        assert_eq!(format_time(0, 5, 9, ClockFormat::Hour12, false, true, ":"), "12:05 AM");
    }
}

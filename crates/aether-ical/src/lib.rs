//! `aether-ical`: zero-dependency RFC 5545 iCalendar (`.ics`) parser for Google Calendar,
//! Microsoft Outlook/365, Apple iCloud, Nextcloud, and local `.ics` files.

/// Civil calendar date `(year, month 1..=12, day 1..=31)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct CalDate {
    pub year: i32,
    pub month: u8,
    pub day: u8,
}

impl CalDate {
    pub fn new(year: i32, month: u8, day: u8) -> Self {
        Self { year, month, day }
    }

    /// Convert to days since 1970-01-01 (Howard Hinnant's civil algorithm).
    pub fn to_epoch_days(self) -> i64 {
        let y = self.year as i64 - if self.month <= 2 { 1 } else { 0 };
        let era = if y >= 0 { y } else { y - 399 } / 400;
        let yoe = (y - era * 400) as u64;
        let m = self.month as u64;
        let d = self.day as u64;
        let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146_097 + doe as i64 - 719_468
    }

    /// Convert days since 1970-01-01 back to `CalDate`.
    pub fn from_epoch_days(z: i64) -> Self {
        let z = z + 719_468;
        let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
        let doe = (z - era * 146_097) as u64;
        let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
        let y = yoe as i64 + era * 400;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        let year = (y + if m <= 2 { 1 } else { 0 }) as i32;
        Self { year, month: m as u8, day: d as u8 }
    }

    pub fn add_days(self, delta: i64) -> Self {
        Self::from_epoch_days(self.to_epoch_days() + delta)
    }
}

/// Single parsed calendar event ready for taskbar Calendar and Aether Island rendering.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CalEvent {
    pub uid: String,
    pub title: String,
    pub date: CalDate,
    /// Minutes from midnight (`0..1440`) in local time; `0` when `all_day == true`.
    pub start_min: u16,
    /// End time in minutes from midnight (`0..=1440`); `1440` for all-day events.
    pub end_min: u16,
    pub all_day: bool,
    pub location: String,
    /// Optional meeting URL (Google Meet, Microsoft Teams, Zoom, Webex, etc.).
    pub meeting_url: Option<String>,
}

impl CalEvent {
    pub fn time_label(&self) -> String {
        if self.all_day {
            "All day".to_string()
        } else {
            format!("{:02}:{:02}", self.start_min / 60, self.start_min % 60)
        }
    }

    pub fn time_range_label(&self) -> String {
        if self.all_day {
            "All day".to_string()
        } else {
            format!(
                "{:02}:{:02}–{:02}:{:02}",
                self.start_min / 60,
                self.start_min % 60,
                (self.end_min / 60).min(23),
                self.end_min % 60
            )
        }
    }
}

/// Unfold RFC 5545 continuation lines (CRLF/LF followed by a single space or tab).
fn unfold_lines(raw: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in raw.replace("\r\n", "\n").split('\n') {
        if let Some(rest) = line.strip_prefix(' ').or_else(|| line.strip_prefix('\t')) {
            if let Some(last) = out.last_mut() {
                last.push_str(rest);
                continue;
            }
        }
        out.push(line.to_string());
    }
    out
}

fn unescape_ics(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') | Some('N') => out.push(' '),
                Some(',') => out.push(','),
                Some(';') => out.push(';'),
                Some('\\') => out.push('\\'),
                Some(other) => out.push(other),
                None => break,
            }
        } else {
            out.push(c);
        }
    }
    out.trim().to_string()
}

fn parse_4(s: &str) -> Option<i32> {
    s.parse::<i32>().ok()
}

fn parse_2(s: &str) -> Option<u8> {
    s.parse::<u8>().ok()
}

/// Parse a timezone offset like `+0700`, `-0530`, or `+0200` into signed minutes from UTC.
fn parse_tz_offset_min(val: &str) -> Option<i32> {
    let v = val.trim();
    if v.len() < 5 {
        return None;
    }
    let sign = match v.as_bytes()[0] {
        b'+' => 1,
        b'-' => -1,
        _ => return None,
    };
    let hh = v.get(1..3)?.parse::<i32>().ok()?;
    let mm = v.get(3..5)?.parse::<i32>().ok()?;
    if hh > 14 || mm >= 60 {
        return None;
    }
    Some(sign * (hh * 60 + mm))
}

/// Extract optional `TZID=...` parameter from an ICS property key segment (e.g. `DTSTART;TZID=Asia/Jakarta`).
fn extract_tzid(key_part: &str) -> Option<&str> {
    for param in key_part.split(';').skip(1) {
        if let Some((k, v)) = param.split_once('=') {
            if k.eq_ignore_ascii_case("TZID") {
                return Some(v.trim().trim_matches('"'));
            }
        }
    }
    None
}

/// Parse an ICS date/datetime value into `(local_date, minutes_from_midnight, is_all_day)`.
/// `utc_off_min` is local minutes ahead of UTC (e.g. `+420` for WIB, `-300` for EST).
/// When `src_tz_off_min` is `Some(src_off)` (from a `VTIMEZONE` `TZID`), non-`Z` times are
/// converted from `src_off` into local `utc_off_min`.
fn parse_dt_tz(val: &str, utc_off_min: i32, src_tz_off_min: Option<i32>) -> Option<(CalDate, u16, bool)> {
    let v = val.trim();
    if v.len() < 8 {
        return None;
    }
    let y = parse_4(v.get(0..4)?)?;
    let m = parse_2(v.get(4..6)?)?;
    let d = parse_2(v.get(6..8)?)?;
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let date = CalDate::new(y, m, d);
    if v.len() == 8 || !v.as_bytes().get(8).is_some_and(|&b| b == b'T' || b == b't') {
        return Some((date, 0, true));
    }
    if v.len() < 13 {
        return Some((date, 0, true));
    }
    let hh = parse_2(v.get(9..11)?)? as i32;
    let mm = parse_2(v.get(11..13)?)? as i32;
    let mut total_min = hh * 60 + mm;
    let mut day_delta = 0i64;
    let shift = if v.ends_with('Z') || v.ends_with('z') {
        utc_off_min
    } else if let Some(src_off) = src_tz_off_min {
        utc_off_min - src_off
    } else {
        0
    };
    if shift != 0 {
        total_min += shift;
        while total_min >= 1440 {
            total_min -= 1440;
            day_delta += 1;
        }
        while total_min < 0 {
            total_min += 1440;
            day_delta -= 1;
        }
    }
    Some((date.add_days(day_delta), total_min.clamp(0, 1439) as u16, false))
}

fn parse_dt(val: &str, utc_off_min: i32) -> Option<(CalDate, u16, bool)> {
    parse_dt_tz(val, utc_off_min, None)
}

/// Extract a direct joinable meeting URL (Google Meet, Teams, Zoom, Webex, Discord, or generic HTTPS).
pub fn extract_meeting_url(text: &str) -> Option<String> {
    let preferred = [
        "meet.google.com/",
        "teams.microsoft.com/",
        "teams.live.com/",
        "zoom.us/",
        "webex.com/",
        "discord.gg/",
        "discord.com/channels/",
    ];
    let mut fallback: Option<String> = None;
    for token in text.split(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '\'' | '(' | ')' | '[' | ']')) {
        let cleaned = token.trim_end_matches(|c: char| matches!(c, '.' | ',' | ';' | ')'));
        if !(cleaned.starts_with("https://") || cleaned.starts_with("http://")) {
            continue;
        }
        let low = cleaned.to_ascii_lowercase();
        if preferred.iter().any(|p| low.contains(p)) {
            return Some(cleaned.to_string());
        }
        if fallback.is_none() && cleaned.len() >= 12 {
            fallback = Some(cleaned.to_string());
        }
    }
    fallback
}

/// Parse an iCalendar (`.ics`) document into concrete `CalEvent` instances inside
/// `[window_start, window_end]` (inclusive), honoring `VTIMEZONE`/`TZID`, `EXDATE`,
/// `STATUS:CANCELLED`, and expanding `DAILY` / `WEEKLY` (including `BYDAY`) / `MONTHLY`
/// recurrences so calendars remain fast and strictly bounded in memory.
pub fn parse_ics(
    raw: &str,
    utc_off_min: i32,
    window_start: CalDate,
    window_end: CalDate,
) -> Vec<CalEvent> {
    let lines = unfold_lines(raw);
    let win_a = window_start.to_epoch_days();
    let win_b = window_end.to_epoch_days();

    // Pass 1: extract VTIMEZONE TZID -> TZOFFSETTO map (preferring STANDARD offset when both exist).
    let mut tz_offsets: std::collections::HashMap<String, i32> = std::collections::HashMap::new();
    let mut in_tz = false;
    let mut in_std = false;
    let mut cur_tzid = String::new();
    let mut cur_off: Option<i32> = None;
    let mut std_off: Option<i32> = None;
    for line in &lines {
        let trimmed = line.trim();
        if trimmed.eq_ignore_ascii_case("BEGIN:VTIMEZONE") {
            in_tz = true;
            in_std = false;
            cur_tzid.clear();
            cur_off = None;
            std_off = None;
            continue;
        }
        if trimmed.eq_ignore_ascii_case("END:VTIMEZONE") {
            if in_tz && !cur_tzid.is_empty() {
                if let Some(off) = std_off.or(cur_off) {
                    tz_offsets.insert(cur_tzid.to_ascii_lowercase(), off);
                }
            }
            in_tz = false;
            in_std = false;
            continue;
        }
        if !in_tz {
            continue;
        }
        if trimmed.eq_ignore_ascii_case("BEGIN:STANDARD") {
            in_std = true;
            continue;
        }
        if trimmed.eq_ignore_ascii_case("END:STANDARD") {
            in_std = false;
            continue;
        }
        if let Some((kp, vp)) = trimmed.split_once(':') {
            let key = kp.split(';').next().unwrap_or("").to_ascii_uppercase();
            if key == "TZID" {
                cur_tzid = vp.trim().trim_matches('"').to_string();
            } else if key == "TZOFFSETTO" {
                if let Some(off) = parse_tz_offset_min(vp) {
                    if in_std {
                        std_off = Some(off);
                    } else if cur_off.is_none() {
                        cur_off = Some(off);
                    }
                }
            }
        }
    }

    let mut out = Vec::new();
    let mut in_event = false;
    let mut uid = String::new();
    let mut summary = String::new();
    let mut dtstart = String::new();
    let mut dtstart_tz: Option<i32> = None;
    let mut dtend = String::new();
    let mut dtend_tz: Option<i32> = None;
    let mut location = String::new();
    let mut description = String::new();
    let mut url = String::new();
    let mut rrule = String::new();
    let mut cancelled = false;
    let mut exdates: Vec<i64> = Vec::new();

    for line in lines {
        let trimmed = line.trim();
        if trimmed.eq_ignore_ascii_case("BEGIN:VEVENT") {
            in_event = true;
            uid.clear();
            summary.clear();
            dtstart.clear();
            dtstart_tz = None;
            dtend.clear();
            dtend_tz = None;
            location.clear();
            description.clear();
            url.clear();
            rrule.clear();
            cancelled = false;
            exdates.clear();
            continue;
        }
        if trimmed.eq_ignore_ascii_case("END:VEVENT") {
            if in_event && !cancelled && !dtstart.is_empty() {
                if let Some((start_date, start_min, all_day)) = parse_dt_tz(&dtstart, utc_off_min, dtstart_tz) {
                    let end_min = if all_day {
                        1440
                    } else if let Some((ed, em, _)) = parse_dt_tz(&dtend, utc_off_min, dtend_tz.or(dtstart_tz)) {
                        if ed == start_date && em > start_min {
                            em
                        } else {
                            (start_min + 60).min(1440)
                        }
                    } else {
                        (start_min + 60).min(1440)
                    };
                    let title = if summary.is_empty() { "(No title)".to_string() } else { summary.clone() };
                    let meeting_url = extract_meeting_url(&url)
                        .or_else(|| extract_meeting_url(&location))
                        .or_else(|| extract_meeting_url(&description));
                    let base = CalEvent {
                        uid: if uid.is_empty() { format!("{}@{}", title, start_date.to_epoch_days()) } else { uid.clone() },
                        title,
                        date: start_date,
                        start_min,
                        end_min,
                        all_day,
                        location: location.clone(),
                        meeting_url,
                    };
                    expand_event(base, &rrule, &exdates, utc_off_min, win_a, win_b, &mut out);
                }
            }
            in_event = false;
            continue;
        }
        if !in_event {
            continue;
        }
        let Some((key_part, val_part)) = trimmed.split_once(':') else {
            continue;
        };
        let key = key_part.split(';').next().unwrap_or("").to_ascii_uppercase();
        match key.as_str() {
            "UID" => uid = val_part.trim().to_string(),
            "SUMMARY" => summary = unescape_ics(val_part),
            "DTSTART" => {
                dtstart = val_part.trim().to_string();
                dtstart_tz = extract_tzid(key_part).and_then(|tz| tz_offsets.get(&tz.to_ascii_lowercase()).copied());
            }
            "DTEND" => {
                dtend = val_part.trim().to_string();
                dtend_tz = extract_tzid(key_part).and_then(|tz| tz_offsets.get(&tz.to_ascii_lowercase()).copied());
            }
            "LOCATION" => location = unescape_ics(val_part),
            "DESCRIPTION" => description = unescape_ics(val_part),
            "URL" => url = val_part.trim().to_string(),
            "RRULE" => rrule = val_part.trim().to_ascii_uppercase(),
            "STATUS" => {
                if val_part.trim().eq_ignore_ascii_case("CANCELLED") {
                    cancelled = true;
                }
            }
            "EXDATE" => {
                let ex_tz = extract_tzid(key_part).and_then(|tz| tz_offsets.get(&tz.to_ascii_lowercase()).copied());
                for tok in val_part.split(',') {
                    if let Some((ed, _, _)) = parse_dt_tz(tok, utc_off_min, ex_tz) {
                        exdates.push(ed.to_epoch_days());
                    }
                }
            }
            _ => {}
        }
    }

    out.sort_by(|a, b| {
        a.date
            .cmp(&b.date)
            .then_with(|| b.all_day.cmp(&a.all_day))
            .then_with(|| a.start_min.cmp(&b.start_min))
            .then_with(|| a.title.cmp(&b.title))
    });
    // Deduplicate identical instances from overlapping feeds
    out.dedup_by(|a, b| a.date == b.date && a.start_min == b.start_min && a.title == b.title);
    out
}

/// Convert `CalDate` epoch days to weekday index (`0 = MO .. 6 = SU`; 1970-01-01 was Thursday = 3).
fn weekday_mon0(epoch_days: i64) -> u8 {
    ((epoch_days + 3).rem_euclid(7)) as u8
}

fn parse_byday_mask(v: &str) -> u8 {
    let mut mask = 0u8;
    for tok in v.split(',') {
        let code = tok.trim().trim_start_matches(|c: char| c == '+' || c == '-' || c.is_ascii_digit());
        let bit = match code {
            "MO" => 1 << 0,
            "TU" => 1 << 1,
            "WE" => 1 << 2,
            "TH" => 1 << 3,
            "FR" => 1 << 4,
            "SA" => 1 << 5,
            "SU" => 1 << 6,
            _ => 0,
        };
        mask |= bit;
    }
    mask
}

fn expand_event(
    base: CalEvent,
    rrule: &str,
    exdates: &[i64],
    utc_off_min: i32,
    win_a: i64,
    win_b: i64,
    out: &mut Vec<CalEvent>,
) {
    let d0 = base.date.to_epoch_days();
    if rrule.is_empty() {
        if d0 >= win_a && d0 <= win_b && !exdates.contains(&d0) {
            out.push(base);
        }
        return;
    }

    let mut freq = "";
    let mut interval: i64 = 1;
    let mut count: Option<usize> = None;
    let mut until_days: Option<i64> = None;
    let mut byday_mask: u8 = 0;
    for part in rrule.split(';') {
        if let Some((k, v)) = part.split_once('=') {
            match k {
                "FREQ" => freq = v,
                "INTERVAL" => interval = v.parse::<i64>().unwrap_or(1).clamp(1, 365),
                "COUNT" => count = v.parse::<usize>().ok(),
                "BYDAY" => byday_mask = parse_byday_mask(v),
                "UNTIL" => {
                    if let Some((ud, _, _)) = parse_dt(v, utc_off_min) {
                        until_days = Some(ud.to_epoch_days());
                    }
                }
                _ => {}
            }
        }
    }

    if freq == "WEEKLY" && byday_mask != 0 {
        let max_d = until_days.map_or(win_b, |u| u.min(win_b));
        if d0 > max_d {
            return;
        }
        // Anchor week start (Monday) from d0.
        let week0_mon = d0 - weekday_mon0(d0) as i64;
        let max_count = count.unwrap_or(usize::MAX);
        let mut emitted = 0usize;
        let mut week_idx: i64 = 0;
        if count.is_none() && week0_mon < win_a {
            let weeks_behind = (win_a - week0_mon) / (interval * 7);
            week_idx = weeks_behind.max(0);
        }
        for _ in 0..520 {
            let mon = week0_mon + week_idx * interval * 7;
            if mon > max_d {
                break;
            }
            for dow in 0..7u8 {
                if (byday_mask & (1 << dow)) == 0 {
                    continue;
                }
                let d = mon + dow as i64;
                if d < d0 {
                    continue;
                }
                if d > max_d || emitted >= max_count {
                    return;
                }
                emitted += 1;
                if d >= win_a && !exdates.contains(&d) {
                    let mut ev = base.clone();
                    ev.date = CalDate::from_epoch_days(d);
                    out.push(ev);
                }
            }
            week_idx += 1;
        }
        return;
    }

    let step_days: Option<i64> = match freq {
        "DAILY" => Some(interval),
        "WEEKLY" => Some(interval * 7),
        _ => None,
    };

    if let Some(step) = step_days {
        let max_d = until_days.map_or(win_b, |u| u.min(win_b));
        if d0 > max_d {
            return;
        }
        let first_idx = if d0 < win_a { ((win_a - d0 + step - 1) / step) as usize } else { 0 };
        let limit = count.unwrap_or(first_idx + 128).min(first_idx + 128);
        for idx in first_idx..limit {
            let d = d0 + idx as i64 * step;
            if d > max_d {
                break;
            }
            if d >= win_a && !exdates.contains(&d) {
                let mut ev = base.clone();
                ev.date = CalDate::from_epoch_days(d);
                out.push(ev);
            }
        }
    } else if freq == "MONTHLY" {
        let max_d = until_days.map_or(win_b, |u| u.min(win_b));
        let mut y = base.date.year;
        let mut m = base.date.month as i32;
        let day = base.date.day;
        let max_iter = count.unwrap_or(240).min(240);
        for _ in 0..max_iter {
            let candidate = CalDate::new(y, m as u8, day.min(days_in_month(y, m as u8)));
            let cd = candidate.to_epoch_days();
            if cd > max_d {
                break;
            }
            if cd >= win_a && !exdates.contains(&cd) {
                let mut ev = base.clone();
                ev.date = candidate;
                out.push(ev);
            }
            m += interval as i32;
            while m > 12 {
                m -= 12;
                y += 1;
            }
        }
    } else if d0 >= win_a && d0 <= win_b && !exdates.contains(&d0) {
        out.push(base);
    }
}

fn days_in_month(y: i32, m: u8) -> u8 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            let leap = (y % 4 == 0 && y % 100 != 0) || (y % 400 == 0);
            if leap { 29 } else { 28 }
        }
        _ => 30,
    }
}

/// Return all events occurring on `date`.
pub fn events_on_date(events: &[CalEvent], date: CalDate) -> Vec<&CalEvent> {
    events.iter().filter(|e| e.date == date).collect()
}

/// Find the next ongoing or upcoming timed event today, returning `(event, minutes_until_start)`
/// where `<= 0` means the event is currently in progress.
pub fn next_upcoming(events: &[CalEvent], today: CalDate, now_min: u16) -> Option<(&CalEvent, i32)> {
    let mut best: Option<(&CalEvent, i32)> = None;
    for ev in events {
        if ev.date != today || ev.all_day {
            continue;
        }
        if ev.end_min <= now_min {
            continue;
        }
        let delta = ev.start_min as i32 - now_min as i32;
        match best {
            None => best = Some((ev, delta)),
            Some((_, bd)) if delta < bd => best = Some((ev, delta)),
            _ => {}
        }
    }
    best
}

/// Compact human-friendly countdown string (`"Now"`, `"In 5m"`, `"In 1h 20m"`).
pub fn format_countdown(mins_until: i32) -> String {
    if mins_until <= 0 {
        "Now".to_string()
    } else if mins_until < 60 {
        format!("In {}m", mins_until)
    } else {
        let h = mins_until / 60;
        let m = mins_until % 60;
        if m == 0 {
            format!("In {}h", h)
        } else {
            format!("In {}h {}m", h, m)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_google_outlook_utc_and_meeting_links() {
        let ics = "\
BEGIN:VCALENDAR\r\n\
BEGIN:VEVENT\r\n\
UID:abc-1\r\n\
SUMMARY:Weekly Engineering\\, Sync\r\n\
DTSTART:20261201T073000Z\r\n\
DTEND:20261201T081500Z\r\n\
DESCRIPTION:Join here: https://meet.google.com/abc-defg-hij\r\n\
  for weekly updates\r\n\
END:VEVENT\r\n\
BEGIN:VEVENT\r\n\
UID:abc-2\r\n\
SUMMARY:Holiday\r\n\
DTSTART;VALUE=DATE:20261202\r\n\
END:VEVENT\r\n\
END:VCALENDAR\r\n";

        let start = CalDate::new(2026, 12, 1);
        let end = CalDate::new(2026, 12, 10);
        // UTC+7 (420 min): 07:30Z -> 14:30 local
        let evs = parse_ics(ics, 420, start, end);
        assert_eq!(evs.len(), 2);
        assert_eq!(evs[0].title, "Weekly Engineering, Sync");
        assert_eq!(evs[0].start_min, 14 * 60 + 30);
        assert_eq!(evs[0].end_min, 15 * 60 + 15);
        assert_eq!(evs[0].meeting_url.as_deref(), Some("https://meet.google.com/abc-defg-hij"));
        assert!(evs[1].all_day);

        let (up, delta) = next_upcoming(&evs, start, 14 * 60 + 18).unwrap();
        assert_eq!(up.title, "Weekly Engineering, Sync");
        assert_eq!(delta, 12);
        assert_eq!(format_countdown(delta), "In 12m");
        assert_eq!(format_countdown(-5), "Now");
    }

    #[test]
    fn expands_weekly_recurrence_inside_window() {
        let ics = "\
BEGIN:VCALENDAR
BEGIN:VEVENT
UID:rec-1
SUMMARY:Team Standup
DTSTART:20261117T090000
DTEND:20261117T093000
RRULE:FREQ=WEEKLY;INTERVAL=1
END:VEVENT
END:VCALENDAR";
        let evs = parse_ics(ics, 0, CalDate::new(2026, 12, 1), CalDate::new(2026, 12, 20));
        assert_eq!(evs.len(), 3); // Dec 1, Dec 8, Dec 15
        assert_eq!(evs[0].date, CalDate::new(2026, 12, 1));
        assert_eq!(evs[1].date, CalDate::new(2026, 12, 8));
        assert_eq!(evs[2].date, CalDate::new(2026, 12, 15));
    }

    #[test]
    fn honors_vtimezone_exdate_byday_and_cancelled() {
        let ics = "\
BEGIN:VCALENDAR
BEGIN:VTIMEZONE
TZID:America/New_York
BEGIN:STANDARD
TZOFFSETTO:-0500
END:STANDARD
END:VTIMEZONE
BEGIN:VEVENT
UID:tz-1
SUMMARY:NY Sync
DTSTART;TZID=America/New_York:20261201T090000
DTEND;TZID=America/New_York:20261201T100000
RRULE:FREQ=WEEKLY;BYDAY=TU,TH;COUNT=4
EXDATE;TZID=America/New_York:20261203T090000
END:VEVENT
BEGIN:VEVENT
UID:cancelled-1
SUMMARY:Cancelled Meeting
STATUS:CANCELLED
DTSTART:20261202T100000Z
END:VEVENT
END:VCALENDAR";

        let evs = parse_ics(ics, 420, CalDate::new(2026, 12, 1), CalDate::new(2026, 12, 15));
        assert_eq!(evs.len(), 3);
        assert_eq!(evs[0].date, CalDate::new(2026, 12, 1));
        assert_eq!(evs[0].start_min, 21 * 60);
        assert_eq!(evs[1].date, CalDate::new(2026, 12, 8));
        assert_eq!(evs[2].date, CalDate::new(2026, 12, 10));
        assert!(!evs.iter().any(|e| e.title.contains("Cancelled")));
    }

    #[test]
    fn survives_malformed_and_adversarial_ics() {
        let garbage = "\
BEGIN:VEVENT
DTSTART:notadate
RRULE:FREQ=WEEKLY;INTERVAL=0;BYDAY=ZZ,99MO;COUNT=999999
EXDATE:garbage,,,202612
END:VEVENT
BEGIN:VTIMEZONE
TZID:Broken
TZOFFSETTO:+9999
END:VTIMEZONE
BEGIN:VEVENT
DTSTART:20269999T999999Z
END:VEVENT
\0\x01\x02:::::BEGIN:VEVENT";
        let evs = parse_ics(garbage, 420, CalDate::new(2026, 12, 1), CalDate::new(2026, 12, 31));
        assert!(evs.is_empty());
    }
}

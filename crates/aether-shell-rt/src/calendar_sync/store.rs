//! What is known about the calendars, and the questions the calendar, the notch and the widgets ask.

use aether_ical::{format_countdown, next_upcoming, parse_ics, CalDate, CalEvent};

use super::{current_utc_offset_min, notch_alerts_enabled, today_and_min, ConnectedProviders, STORE};

pub(super) struct Store {
    pub events: Vec<CalEvent>,
    pub feed_count: usize,
    pub accounts: Vec<String>,
    pub providers: ConnectedProviders,
    pub auth_status: String,
    pub alerted: Vec<String>,
}

pub(super) fn merge_into_store(
    ics_blobs: &[String],
    extra_events: Vec<CalEvent>,
    ics_count: usize,
    accounts: Vec<String>,
    providers: ConnectedProviders,
) {
    let (today, _) = today_and_min();
    let win_a = today.add_days(-31);
    let win_b = today.add_days(62);
    let off = current_utc_offset_min();
    let mut merged = extra_events;
    for raw in ics_blobs {
        merged.extend(parse_ics(raw, off, win_a, win_b));
    }
    merged.sort_by(|a, b| {
        a.date
            .cmp(&b.date)
            .then_with(|| b.all_day.cmp(&a.all_day))
            .then_with(|| a.start_min.cmp(&b.start_min))
            .then_with(|| a.title.cmp(&b.title))
    });
    merged.dedup_by(|a, b| a.date == b.date && a.start_min == b.start_min && a.title == b.title);
    let total_sources = ics_count + accounts.len();
    if let Ok(mut s) = STORE.lock() {
        s.events = merged;
        s.feed_count = total_sources;
        s.accounts = accounts;
        s.providers = providers;
    }
}

pub fn connected_providers() -> ConnectedProviders {
    STORE.lock().map(|s| s.providers).unwrap_or_default()
}

pub fn feed_count() -> usize {
    STORE.lock().map(|s| s.feed_count).unwrap_or(0)
}

pub fn account_labels() -> Vec<String> {
    STORE.lock().map(|s| s.accounts.clone()).unwrap_or_default()
}

pub fn has_oauth_accounts() -> bool {
    STORE.lock().map(|s| !s.accounts.is_empty()).unwrap_or(false)
}

pub fn auth_status() -> Option<String> {
    STORE
        .lock()
        .ok()
        .map(|s| s.auth_status.clone())
        .filter(|s| !s.is_empty())
}

pub fn has_events_on(y: i32, m: u8, d: u8) -> bool {
    let target = CalDate::new(y, m, d);
    STORE
        .lock()
        .map(|s| s.events.iter().any(|e| e.date == target))
        .unwrap_or(false)
}

pub fn events_for_day(y: i32, m: u8, d: u8) -> Vec<CalEvent> {
    let target = CalDate::new(y, m, d);
    STORE
        .lock()
        .map(|s| s.events.iter().filter(|e| e.date == target).cloned().collect())
        .unwrap_or_default()
}

/// Today's & tomorrow's upcoming events for the Notch Calendar tab.
pub fn upcoming_list(max: usize) -> Vec<(CalEvent, bool /* is_today */)> {
    let (today, now_min) = today_and_min();
    let tomorrow = today.add_days(1);
    let Ok(s) = STORE.lock() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for ev in &s.events {
        if ev.date == today && (ev.all_day || ev.end_min > now_min) {
            out.push((ev.clone(), true));
        } else if ev.date == tomorrow {
            out.push((ev.clone(), false));
        }
        if out.len() >= max {
            break;
        }
    }
    out
}

/// Next ongoing or imminent event today (`<= 180` minutes away) for Notch peek & countdown.
pub fn next_imminent() -> Option<(CalEvent, i32)> {
    let (today, now_min) = today_and_min();
    let s = STORE.lock().ok()?;
    let (ev, delta) = next_upcoming(&s.events, today, now_min)?;
    if delta <= 180 {
        Some((ev.clone(), delta))
    } else {
        None
    }
}

/// Called once per minute on `T_CLOCK`: returns a one-shot Notch reminder text when a synced
/// event is 10 minutes away or starting right now.
pub fn poll_notch_reminder() -> Option<String> {
    if !notch_alerts_enabled() {
        return None;
    }
    let (today, now_min) = today_and_min();
    let mut s = STORE.lock().ok()?;
    let (uid, title, delta) = {
        let (ev, delta) = next_upcoming(&s.events, today, now_min)?;
        (ev.uid.clone(), ev.title.clone(), delta)
    };
    let bucket = if delta == 10 {
        "10m"
    } else if delta == 0 {
        "now"
    } else {
        return None;
    };
    let key = format!("{}:{}:{}:{}:{}", uid, today.year, today.month, today.day, bucket);
    if s.alerted.iter().any(|k| k == &key) {
        return None;
    }
    if s.alerted.len() > 128 {
        s.alerted.drain(..64);
    }
    s.alerted.push(key);
    let prefix = if delta == 0 {
        "Starting now".to_string()
    } else {
        format_countdown(delta)
    };
    Some(format!("{} \u{00B7} {}", prefix, title))
}

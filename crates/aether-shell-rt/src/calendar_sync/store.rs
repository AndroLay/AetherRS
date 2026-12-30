//! What is known about the calendars, and the questions the calendar, the notch and the widgets ask.

use aether_core::few::SortFew;
use aether_core::lang::tr;
use aether_ical::{next_upcoming, parse_ics, CalDate, CalEvent};

use super::remind::Reminders;
use super::{notch_alerts_enabled, today_and_min, ConnectedProviders, STORE};

pub(super) struct Store {
    pub events: Vec<CalEvent>,
    pub feed_count: usize,
    pub accounts: Vec<String>,
    pub providers: ConnectedProviders,
    pub auth_status: String,
    pub reminders: Reminders,
    /// A sync is running.
    pub syncing: bool,
    /// Somebody asked for a sync while one was running.
    pub sync_again: bool,
    /// Goes up with every signing out. What was fetched under an older number belongs to accounts that are gone.
    pub signed_out: u64,
}

/// What a sync found.
pub(super) struct Found {
    pub events: Vec<CalEvent>,
    pub sources: usize,
    pub accounts: Vec<String>,
    pub providers: ConnectedProviders,
}

impl Store {
    /// A sync wants to start. The number it has to hand in with its result, or `None`: one is running, and runs once more.
    pub fn begin(&mut self) -> Option<u64> {
        if self.syncing {
            self.sync_again = true;
            return None;
        }
        self.syncing = true;
        self.sync_again = false;
        Some(self.signed_out)
    }

    /// The sync is over. True: it has to run once more.
    pub fn end(&mut self) -> bool {
        self.syncing = false;
        std::mem::take(&mut self.sync_again)
    }

    /// There is nothing to fetch. A sync that is still running looks once more, so that its result doesn't stay.
    pub fn no_sources(&mut self) {
        self.sync_again = self.syncing;
        self.events.clear();
        self.feed_count = 0;
        self.accounts.clear();
        self.providers = ConnectedProviders::default();
    }

    /// Puts a result in, unless somebody signed out since it was asked for.
    pub fn put(&mut self, number: u64, found: Found) {
        if number == self.signed_out {
            self.events = found.events;
            self.feed_count = found.sources;
            self.accounts = found.accounts;
            self.providers = found.providers;
        }
    }
}

/// The events of all sources in order, each once. Reads whole calendars: never call it while `STORE` is locked.
pub(super) fn merged(
    ics_blobs: &[String],
    extra_events: Vec<CalEvent>,
    ics_count: usize,
    accounts: Vec<String>,
    providers: ConnectedProviders,
) -> Found {
    let (today, _) = today_and_min();
    let win_a = today.add_days(-31);
    let win_b = today.add_days(62);
    let mut merged = extra_events;
    for raw in ics_blobs {
        merged.extend(parse_ics(raw, &aether_core::local_time::ahead, win_a, win_b));
    }
    merged.sort_few_by(|a, b| {
        a.date
            .cmp(&b.date)
            .then_with(|| b.all_day.cmp(&a.all_day))
            .then_with(|| a.start_min.cmp(&b.start_min))
            .then_with(|| a.title.cmp(&b.title))
    });
    merged.dedup_by(|a, b| a.date == b.date && a.start_min == b.start_min && a.title == b.title);
    Found { events: merged, sources: ics_count + accounts.len(), accounts, providers }
}

pub fn feed_count() -> usize {
    STORE.lock().map(|s| s.feed_count).unwrap_or(0)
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

/// Minutes since 1970, as the clock of this PC shows them.
fn now_here() -> i64 {
    let (today, minute) = today_and_min();
    today.to_epoch_days() * 1440 + i64::from(minute)
}

/// For every tick of the clock: what the notch has to say about events that are near.
/// It shows one message at a time, so this is the nearest event and how many others there are.
pub fn due_reminder() -> Option<String> {
    let now = now_here();
    let (due, others) = {
        let mut s = STORE.lock().ok()?;
        let s = &mut *s;
        s.reminders.due(&s.events, now)?
    };
    if !notch_alerts_enabled() {
        return None;
    }
    keep_looked(now);
    let left = due.start - now;
    let when = match left {
        ..0 => tr("Started already").into_owned(),
        0 => tr("Starting now").into_owned(),
        _ => tr(&format!("In {left} min")).into_owned(),
    };
    let others = if others > 0 { format!(" +{others}") } else { String::new() };
    Some(format!("{when} \u{00B7} {}{others}", due.title))
}

const LOOKED: &str = "CalendarLooked";

/// Written after a reminder and at the end of the program, not every minute.
fn keep_looked(at: i64) {
    let _ = crate::reg::set_string(crate::reg::OUR_KEY, LOOKED, &at.to_string());
}

/// Before the first look: what fell due since the last time is told too.
pub(super) fn load_looked() {
    let was = crate::reg::get_string(crate::reg::OUR_KEY, LOOKED).and_then(|v| v.parse().ok());
    if let (Some(was), Ok(mut s)) = (was, STORE.lock()) {
        s.reminders.go_on_from(was);
    }
}

/// At the end of the program.
pub fn save_looked() {
    let looked = STORE.lock().ok().and_then(|s| s.reminders.looked());
    if let Some(at) = looked {
        keep_looked(at);
    }
}

#[cfg(test)]
mod sync_tests {
    use super::*;

    fn store() -> Store {
        Store {
            events: Vec::new(),
            feed_count: 0,
            accounts: Vec::new(),
            providers: ConnectedProviders::default(),
            auth_status: String::new(),
            reminders: Reminders::NEW,
            syncing: false,
            sync_again: false,
            signed_out: 0,
        }
    }

    fn found(account: &str) -> Found {
        Found { events: Vec::new(), sources: 1, accounts: vec![account.into()], providers: ConnectedProviders::default() }
    }

    #[test]
    fn a_request_during_a_sync_makes_it_run_once_more() {
        let mut s = store();
        assert_eq!(s.begin(), Some(0));
        assert_eq!((s.begin(), s.begin()), (None, None));
        assert!(s.end());
        assert_eq!(s.begin(), Some(0));
        assert!(!s.end());
    }

    #[test]
    fn what_was_fetched_before_signing_out_is_thrown_away() {
        let mut s = store();
        let old = s.begin().unwrap();
        s.signed_out += 1;
        s.no_sources();
        s.put(old, found("a"));
        assert!(s.accounts.is_empty() && s.feed_count == 0);
        assert!(s.end());
        let new = s.begin().unwrap();
        s.put(new, found("b"));
        assert_eq!(s.accounts, ["b"]);
    }
}

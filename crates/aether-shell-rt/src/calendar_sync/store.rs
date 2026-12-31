//! What is known about the calendars, and the questions the calendar, the notch and the widgets ask.

use aether_core::few::SortFew;
use aether_core::lang::tr;
use aether_shell_core::agenda::{Agenda, Reminder, AUMID};
use crate::notifications::{NtNotif, Snooze};
use aether_ical::{next_upcoming, parse_ics, CalDate, CalEvent};

use super::remind::Reminders;
use super::{notch_alerts_enabled, today_and_min, ConnectedProviders, STORE};

/// In front of the `uid` of an event from AetherRS's own calendar. The others come from links and accounts.
pub(super) const OWN: &str = "local:";

/// What the shell has to know about an own event besides its times.
pub(super) struct Own {
    pub uid: String,
    /// Its reminders, in minutes before it begins.
    pub before: Vec<i32>,
    /// The focus timer runs during it.
    pub focus: bool,
}

pub(super) struct Store {
    /// All of them in order, each day of an event for itself.
    pub events: Vec<CalEvent>,
    pub own: Vec<Own>,
    /// The day on which the own events were read, in days since 1970.
    pub own_day: i64,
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
        self.events.retain(is_own);
        self.feed_count = 0;
        self.accounts.clear();
        self.providers = ConnectedProviders::default();
    }

    /// Puts a result in, unless somebody signed out since it was asked for.
    pub fn put(&mut self, number: u64, found: Found) {
        if number == self.signed_out {
            self.events.retain(is_own);
            self.events.extend(found.events);
            in_order(&mut self.events);
            self.feed_count = found.sources;
            self.accounts = found.accounts;
            self.providers = found.providers;
        }
    }

    /// The events of AetherRS's own calendar. Those from links and accounts stay as they are.
    pub fn put_own(&mut self, events: Vec<CalEvent>, own: Vec<Own>) {
        self.events.retain(|e| !is_own(e));
        self.events.extend(events);
        in_order(&mut self.events);
        self.own = own;
    }
}

pub(super) fn is_own(e: &CalEvent) -> bool {
    e.uid.starts_with(OWN)
}

fn in_order(events: &mut [CalEvent]) {
    events.sort_few_by(|a, b| {
        a.date
            .cmp(&b.date)
            .then_with(|| b.all_day.cmp(&a.all_day))
            .then_with(|| a.start_min.cmp(&b.start_min))
            .then_with(|| a.title.cmp(&b.title))
    });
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
    in_order(&mut merged);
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

/// How many events a day has.
pub fn events_on(y: i32, m: u8, d: u8) -> usize {
    let target = CalDate::new(y, m, d);
    STORE.lock().map_or(0, |s| s.events.iter().filter(|e| e.date == target).count())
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

/// For every tick of the clock: tells about the events that are near.
/// While nobody looks, or while nothing may be shown, it waits: nothing is lost then, it comes afterwards.
pub fn remind() {
    if crate::away::now() || !crate::popups::may_show() {
        return;
    }
    let now = now_here();
    let (due, snoozed, day_changed, focus) = {
        let Some(mut s) = STORE.lock().ok().filter(|s| s.reminders.looked() != Some(now)) else { return };
        let s = &mut *s;
        let (own, waiting) = (&s.own, s.reminders.later.len());
        let focus = s.reminders.focus(focus_time(own, &s.events, now), now, || aether_shell_core::focus::current().run != aether_shell_core::focus::Run::Idle);
        let due = s.reminders.due(&s.events, now, |e| before(own, e));
        let snoozed = (s.reminders.later.len() != waiting).then(|| s.reminders.later.clone());
        let today = now.div_euclid(1440);
        (due, snoozed, std::mem::replace(&mut s.own_day, today) != today, focus)
    };
    if let Some(begin) = focus {
        // The notch, the widget and Clock hear of it as if somebody had pressed the button.
        aether_shell_core::focus::change(|f| {
            f.stop();
            if begin {
                f.toggle(aether_shell_core::focus::now_ms());
            }
        });
    }
    if let Some(all) = snoozed {
        keep_snoozed(&all);
    }
    if day_changed {
        // Those that repeat are only known for some time ahead.
        super::sync::own_changed();
    }
    if due.is_empty() || !notch_alerts_enabled() {
        return;
    }
    keep_looked(now);
    let more = due.len().saturating_sub(AT_ONCE);
    due.into_iter().take(AT_ONCE).for_each(|r| crate::notifications::remind(note(r, now)));
    if more > 0 {
        let title = tr(&format!("{more} more events have passed")).into_owned();
        crate::notifications::remind(NtNotif { app: tr("Calendar").into_owned(), aumid: AUMID.into(), key: "reminder:more".into(), title, ..Default::default() });
    }
}

/// The focus time in the calendar that it is now, from and until. Of two at once, the one that began later.
fn focus_time(own: &[Own], events: &[CalEvent], now: i64) -> Option<(i64, i64)> {
    if !own.iter().any(|o| o.focus) {
        return None;
    }
    let focus = events.iter().filter(|e| !e.all_day && own.iter().any(|o| o.focus && o.uid == e.uid));
    let times = focus.map(|e| {
        let day = e.date.to_epoch_days() * 1440;
        (day + i64::from(e.start_min), day + i64::from(e.end_min))
    });
    times.filter(|(start, end)| *start <= now && now < *end).max()
}

/// Cards after a long time away. The rest is only counted.
const AT_ONCE: usize = 5;
const SNOOZE: i64 = 10;

/// The reminders of an event, in minutes before it begins. One from a link has the usual two.
fn before<'a>(own: &'a [Own], e: &CalEvent) -> &'a [i32] {
    match own.iter().find(|o| o.uid == e.uid) {
        Some(o) => &o.before,
        None if e.all_day || e.uid.starts_with(OWN) => &[],
        None => &[10, 0],
    }
}

/// A reminder as a notification: "Tomorrow, 10:00 – 11:00 · Room 1". The time and not how long it is until then, because
/// it stays in the list.
fn note(r: Reminder, now: i64) -> NtNotif {
    let day = r.start.div_euclid(1440);
    let mut when = match day - now.div_euclid(1440) {
        0 => Vec::new(),
        1 => vec![tr("Tomorrow").into_owned()],
        _ => {
            let d = CalDate::from_epoch_days(day);
            crate::clock::short_day(d.year, d.month, d.day).into_iter().collect()
        }
    };
    when.push(match r.end - 1 {
        _ if r.all_day => tr("All day").into_owned(),
        last if last.div_euclid(1440) == day => format!("{} \u{2013} {}", crate::clock::time_text(r.start), crate::clock::time_text(r.end)),
        _ => crate::clock::time_text(r.start),
    });
    let mut body = when.join(", ");
    if !r.place.is_empty() {
        body = format!("{body} \u{00B7} {}", r.place);
    }
    NtNotif {
        app: tr("Calendar").into_owned(),
        aumid: AUMID.into(),
        key: format!("reminder:{}:{}", r.uid, r.start),
        title: r.title.clone(),
        body,
        reminder: Some(Box::new(Snooze { what: r, later: snooze })),
        ..Default::default()
    }
}

/// Once more in ten minutes, also after a restart.
fn snooze(mut r: Reminder) {
    r.at = now_here() + SNOOZE;
    let Ok(mut s) = STORE.lock() else { return };
    s.reminders.later.push(r);
    let all = s.reminders.later.clone();
    drop(s);
    keep_snoozed(&all);
}

fn keep_snoozed(all: &[Reminder]) {
    if let Err(e) = Agenda::here().keep_snoozed(all) {
        crate::log::log(&format!("calendar: a snoozed reminder could not be kept: {e}"));
    }
}

const LOOKED: &str = "CalendarLooked";

/// Written after a reminder and at the end of the program, not every minute.
fn keep_looked(at: i64) {
    let _ = crate::reg::set_string(crate::reg::OUR_KEY, LOOKED, &at.to_string());
}

/// Before the first look: what fell due since the last time is told too.
pub(super) fn load_looked() {
    let was = crate::reg::get_string(crate::reg::OUR_KEY, LOOKED).and_then(|v| v.parse().ok());
    let later = Agenda::here().snoozed();
    let Ok(mut s) = STORE.lock() else { return };
    if s.reminders.looked().is_some() {
        return; // the settings were read again
    }
    s.reminders.later = later;
    if let Some(was) = was {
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
            own: Vec::new(),
            own_day: 0,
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
    fn own_events_stay_whatever_happens_to_the_accounts() {
        let event = |uid: &str, start_min| CalEvent {
            uid: uid.into(), title: uid.into(), date: CalDate::new(2026, 12, 31), start_min, end_min: 1440,
            all_day: false, part: 0, location: String::new(), meeting_url: None,
        };
        let uids = |s: &Store| s.events.iter().map(|e| e.uid.clone()).collect::<Vec<_>>();
        let mut s = store();
        s.put_own(vec![event("local:b", 60)], vec![Own { uid: "local:b".into(), before: vec![5], focus: true }]);
        s.put(0, Found { events: vec![event("c", 90), event("a", 30)], ..found("x") });
        assert_eq!(uids(&s), ["a", "local:b", "c"]);
        assert_eq!((before(&s.own, &s.events[0]), before(&s.own, &s.events[1])), (&[10, 0][..], &[5][..]));
        let now = CalDate::new(2026, 12, 31).to_epoch_days() * 1440;
        assert_eq!(focus_time(&s.own, &s.events, now + 59), None);
        assert_eq!(focus_time(&s.own, &s.events, now + 60), Some((now + 60, now + 1440)));
        s.put_own(vec![event("local:d", 0)], Vec::new());
        assert_eq!(uids(&s), ["local:d", "a", "c"]);
        s.no_sources();
        assert_eq!(uids(&s), ["local:d"]);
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

//! Which reminders are due. All that fell due since the last look, not those of this very minute: the PC may have slept,
//! or have been off.
//!
//! Times are minutes since 1970 as the clock of this PC shows them.

use aether_core::few::SortFew;
use aether_ical::CalEvent;
use aether_shell_core::agenda::Reminder;

use super::store::OWN;

/// What ended longer ago than this is no longer worth a word.
const TOO_LATE: i64 = 1440;
/// So many are remembered as told, in case the clock is set back.
const TOLD: usize = 256;

pub(super) struct Reminders {
    /// Up to here everything has been told. None: this is the first look.
    looked: Option<i64>,
    told: Vec<u64>,
    /// Those that shall come once more.
    pub later: Vec<Reminder>,
    /// The focus timer ends with the focus time it is now.
    in_focus: bool,
}

impl Reminders {
    pub const NEW: Reminders = Reminders { looked: None, told: Vec::new(), later: Vec::new(), in_focus: false };

    /// Go on where the shell ended the last time.
    pub fn go_on_from(&mut self, looked: i64) {
        self.looked.get_or_insert(looked);
    }

    pub fn looked(&self) -> Option<i64> {
        self.looked
    }

    /// What the focus times in the calendar ask of the focus timer: true = begin, false = stop. `time` is the one it is
    /// now, `runs` whether the timer runs or is paused. A timer that somebody started or stopped meanwhile stays as it
    /// is, but one that runs in a focus time ends with it. Has to be asked before `due`.
    pub fn focus(&mut self, time: Option<(i64, i64)>, now: i64, runs: impl Fn() -> bool) -> Option<bool> {
        let Some((start, _)) = time else {
            return (std::mem::take(&mut self.in_focus) && runs()).then_some(false);
        };
        let begins = start > self.looked.unwrap_or(now - 1);
        let runs = runs();
        self.in_focus |= runs || begins;
        (begins && !runs).then_some(true)
    }

    /// What has to be told now, the nearest first. `before` gives the reminders of an event, in minutes before it begins.
    /// The clock can tick every second, so a minute that was looked at costs nothing.
    pub fn due<'a>(&mut self, events: &[CalEvent], now: i64, before: impl Fn(&CalEvent) -> &'a [i32]) -> Vec<Reminder> {
        let last = self.looked.unwrap_or(now - 1).min(now);
        if last == now {
            return Vec::new();
        }
        self.looked = Some(now);
        let mut due: Vec<Reminder> = Vec::new();
        for e in events.iter().filter(|e| e.part == 0) {
            let day = e.date.to_epoch_days() * 1440;
            let (start, end) = (day + i64::from(e.start_min), day + i64::from(e.end_min));
            // Only the last one: "in 10 minutes" says nothing any more when it has begun.
            let at = before(e).iter().map(|b| start - i64::from(*b)).filter(|at| (last + 1..=now).contains(at)).max();
            let Some(at) = at.filter(|at| end + TOO_LATE >= now && self.tell(e, start, *at)) else { continue };
            due.push(Reminder { uid: e.uid.clone(), title: e.title.clone(), place: e.location.clone(), start, end, all_day: e.all_day, at });
        }
        let gone = |r: &Reminder| r.uid.starts_with(OWN) && !events.iter().any(|e| e.uid == r.uid);
        let (again, later) = std::mem::take(&mut self.later).into_iter().partition(|r| r.at <= now);
        self.later = later;
        let again: Vec<Reminder> = again;
        due.extend(again.into_iter().filter(|r| !gone(r) && r.end + TOO_LATE >= now));
        due.sort_few_by_key(|r| (r.start < now, (r.start - now).abs()));
        due
    }

    /// Not told yet? From now on it is.
    fn tell(&mut self, e: &CalEvent, start: i64, at: i64) -> bool {
        use std::hash::{Hash, Hasher};
        let mut key = std::hash::DefaultHasher::new();
        (&e.uid, start, at).hash(&mut key);
        let key = key.finish();
        if self.told.contains(&key) {
            return false;
        }
        if self.told.len() >= TOLD {
            self.told.drain(..TOLD / 2);
        }
        self.told.push(key);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aether_ical::CalDate;

    const DAY: CalDate = CalDate { year: 2026, month: 12, day: 31 };

    fn event(title: &str, start_min: u16) -> CalEvent {
        CalEvent {
            uid: title.into(),
            title: title.into(),
            date: DAY,
            start_min,
            end_min: start_min + 30,
            all_day: false,
            part: 0,
            location: String::new(),
            meeting_url: None,
        }
    }

    fn at(minute: i64) -> i64 {
        DAY.to_epoch_days() * 1440 + minute
    }

    /// Title, and how many minutes before the event it was due.
    fn told(r: &mut Reminders, events: &[CalEvent], minute: i64) -> Vec<(String, i64)> {
        r.due(events, at(minute), |_| &[10, 0]).into_iter().map(|d| (d.title, d.start - d.at)).collect()
    }

    #[test]
    fn two_reminders_for_each_event_even_for_two_at_once() {
        let events = [event("a", 600), event("b", 600)];
        let mut r = Reminders::NEW;
        assert!(told(&mut r, &events, 589).is_empty());
        assert_eq!(told(&mut r, &events, 590), [("a".to_string(), 10), ("b".to_string(), 10)]);
        assert!(told(&mut r, &events, 590).is_empty(), "the same minute again");
        assert!((591..600).all(|m| told(&mut r, &events, m).is_empty()));
        assert_eq!(told(&mut r, &events, 600).len(), 2);
    }

    #[test]
    fn the_focus_timer_goes_with_the_calendar() {
        let mut r = Reminders::NEW;
        let mut at = |now: i64, runs: bool| {
            let what = r.focus((600..660).contains(&now).then_some((600, 660)), now, || runs);
            r.due(&[], now, |_| &[]);
            what
        };
        assert_eq!((at(599, false), at(600, false), at(601, true)), (None, Some(true), None));
        // Stopped by hand: it stays off, and nothing is left to stop.
        assert_eq!((at(602, false), at(659, false), at(660, false)), (None, None, None));

        let mut r = Reminders::NEW;
        r.go_on_from(500);
        // The PC slept at the beginning. At the end, the timer that still runs is stopped.
        assert_eq!(r.focus(Some((600, 660)), 610, || false), Some(true));
        assert_eq!(r.focus(None, 660, || true), Some(false));
        assert_eq!(r.focus(None, 661, || true), None, "one that was started afterwards");
    }

    #[test]
    fn what_fell_due_while_the_pc_slept_is_told_once() {
        let events = [event("a", 600), event("b", 700), event("c", 900)];
        let mut r = Reminders::NEW;
        r.go_on_from(at(500));
        assert_eq!(told(&mut r, &events, 695), [("b".to_string(), 10), ("a".to_string(), 0)]);
        // The clock is set back: nothing comes twice.
        assert!(told(&mut r, &events, 500).is_empty());
        assert!(told(&mut r, &events, 695).is_empty());
        assert_eq!(told(&mut r, &events, 700), [("b".to_string(), 0)]);
    }

    #[test]
    fn what_is_over_for_days_is_not_told() {
        let events: Vec<CalEvent> = (0..20).map(|i| event(&i.to_string(), i * 60)).collect();
        let long_ago = || {
            let mut r = Reminders::NEW;
            r.go_on_from(at(-10_000));
            r
        };
        assert_eq!(told(&mut long_ago(), &events, 1200).len(), 20);
        assert!(told(&mut long_ago(), &events, 4 * 1440).is_empty());
    }

    #[test]
    fn a_snoozed_reminder_comes_once_more_unless_its_event_is_gone() {
        let events = [event("local:a", 600)];
        let mut r = Reminders::NEW;
        let mut first = r.due(&events, at(600), |_| &[0]).remove(0);
        first.at = at(610);
        r.later = vec![first.clone(), Reminder { uid: "local:gone".into(), ..first.clone() }];
        assert!(told(&mut r, &events, 609).is_empty() && r.later.len() == 2);
        assert_eq!(r.due(&events, at(611), |_| &[]), [first]);
        assert!(r.later.is_empty() && told(&mut r, &events, 612).is_empty());
    }
}

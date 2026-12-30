//! Which reminders are due. All that fell due since the last look, not those of this very minute: the PC may have slept, or have been off.
//!
//! Times are minutes since 1970 as the clock of this PC shows them.

use aether_ical::CalEvent;

/// Minutes before an event from a link.
const BEFORE: [i64; 2] = [10, 0];
/// What ended longer ago than this is no longer worth a word.
const TOO_LATE: i64 = 1440;
/// So many are remembered as told, in case the clock is set back.
const TOLD: usize = 256;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Due {
    pub title: String,
    pub start: i64,
    /// The reminder that fell due, in minutes before `start`.
    pub before: i64,
}

#[derive(Default)]
pub(super) struct Reminders {
    /// Up to here everything has been told. None: this is the first look.
    looked: Option<i64>,
    told: Vec<u64>,
}

impl Reminders {
    pub const NEW: Reminders = Reminders { looked: None, told: Vec::new() };

    /// Go on where the shell ended the last time.
    pub fn go_on_from(&mut self, looked: i64) {
        self.looked.get_or_insert(looked);
    }

    pub fn looked(&self) -> Option<i64> {
        self.looked
    }

    /// What has to be told now: the nearest event, and how many others there are.
    pub fn due(&mut self, events: &[CalEvent], now: i64) -> Option<(Due, usize)> {
        let mut all = self.all_due(events, now);
        let others = all.len().checked_sub(1)?;
        Some((all.swap_remove(0), others))
    }

    /// The nearest first. The clock can tick every second, so a minute that was looked at costs nothing.
    fn all_due(&mut self, events: &[CalEvent], now: i64) -> Vec<Due> {
        let last = self.looked.unwrap_or(now - 1).min(now);
        if last == now {
            return Vec::new();
        }
        self.looked = Some(now);
        let mut due: Vec<Due> = Vec::new();
        for e in events.iter().filter(|e| !e.all_day && e.part == 0) {
            let day = e.date.to_epoch_days() * 1440;
            let (start, end) = (day + i64::from(e.start_min), day + i64::from(e.end_min));
            // Only the last one: "in 10 minutes" says nothing any more when it has begun.
            let Some(before) = BEFORE.into_iter().filter(|b| (last + 1..=now).contains(&(start - b))).min() else { continue };
            if end + TOO_LATE < now || !self.tell(e, start, before) {
                continue;
            }
            due.push(Due { title: e.title.clone(), start, before });
        }
        due.sort_by_key(|d| (d.start < now, (d.start - now).abs()));
        due
    }

    /// Not told yet? From now on it is.
    fn tell(&mut self, e: &CalEvent, start: i64, before: i64) -> bool {
        use std::hash::{Hash, Hasher};
        let mut key = std::hash::DefaultHasher::new();
        (&e.uid, start, before).hash(&mut key);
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

    fn told(r: &mut Reminders, events: &[CalEvent], minute: i64) -> Vec<(String, i64)> {
        r.all_due(events, at(minute)).into_iter().map(|d| (d.title, d.before)).collect()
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
    fn after_a_long_time_the_others_are_counted() {
        let events: Vec<CalEvent> = (0..20).map(|i| event(&i.to_string(), i * 60)).collect();
        let mut r = Reminders::NEW;
        r.go_on_from(at(-10_000));
        let (first, others) = r.due(&events, at(1200)).unwrap();
        assert_eq!((first.title.as_str(), others), ("19", 19));
        let mut late = Reminders::NEW;
        late.go_on_from(at(-10_000));
        assert!(late.due(&events, at(4 * 1440)).is_none(), "over for days");
    }
}

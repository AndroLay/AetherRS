//! What happens to the cards. Nothing here calls Windows; the time comes from the caller.

use super::state::*;
use crate::notifications::NtNotif;
use std::rc::Rc;

/// Cards at once, and how many more may wait.
const MOST: usize = 3;
const MOST_WAITING: usize = 6;
/// How long a card stays at least after the mouse has left.
const READ_ON_MS: u64 = 2_000;
/// A reminder wants an answer, so it stays longer.
const REMINDER_MS: u64 = 60_000;

impl State {
    /// A new card. `false`: there is no room, so it waits or is dropped, and the window stays as it is.
    pub fn come(&mut self, n: NtNotif, now: u64) -> bool {
        if self.list.len() >= MOST {
            if self.waiting.len() < MOST_WAITING {
                self.waiting.push_back(n);
            }
            return false;
        }
        self.add(n, now);
        true
    }

    fn add(&mut self, n: NtNotif, now: u64) {
        let stay = if n.reminder.is_some() { self.set.stay_ms.max(REMINDER_MS) } else { self.set.stay_ms };
        self.list.push(Card { n: Rc::new(n), until: now + stay });
    }

    /// The next ones take the free places.
    pub fn fill(&mut self, now: u64) {
        while self.list.len() < MOST {
            let Some(n) = self.waiting.pop_front() else { break };
            self.add(n, now);
        }
    }

    pub fn drop_old(&mut self, now: u64) {
        self.list.retain(|c| c.until > now);
        self.hot = NO_HIT;
    }

    pub fn forget_cards(&mut self) {
        self.list.clear();
        self.waiting.clear();
    }

    /// Takes out the card that was clicked.
    pub fn click(&mut self, i: usize) -> Option<Card> {
        let c = (i < self.list.len()).then(|| self.list.remove(i));
        self.hot = NO_HIT;
        c
    }

    /// The mouse is over `hit` now. `false`: it was there already.
    pub fn hover(&mut self, hit: Hit, now: u64) -> bool {
        if hit == std::mem::replace(&mut self.hot, hit) {
            return false;
        }
        if hit.0 < 0 {
            // Read once more after the mouse has left.
            self.list.iter_mut().for_each(|c| c.until = c.until.max(now + READ_ON_MS));
        }
        true
    }

    /// When the next card goes. `Some(None)`: the mouse is on them, so they all stay. `None`: there is no card.
    pub fn next_end(&self) -> Option<Option<u64>> {
        let next = self.list.iter().map(|c| c.until).min()?;
        Some((self.hot.0 < 0).then_some(next))
    }
}

impl Shown {
    /// How far it is there, 0 to 1. `ms` is how long the way takes.
    pub fn part(&self, now: u64, ms: f32) -> f32 {
        if ms <= 0.0 || self.since == 0 {
            return self.to;
        }
        let t = (now.saturating_sub(self.since) as f32 / ms).min(1.0);
        self.from + (self.to - self.from) * (1.0 - (1.0 - t).powi(3))
    }

    /// Starts on the way there, from where it is.
    pub fn come(&mut self, now: u64, ms: f32) {
        if self.to < 1.0 {
            (self.from, self.to, self.since) = (self.part(now, ms), 1.0, now);
        }
    }

    /// Starts on the way out. `false`: there is no window, or it is leaving already.
    pub fn leave(&mut self, now: u64, ms: f32) -> bool {
        if self.h.0.is_null() || self.to == 0.0 {
            return false;
        }
        (self.from, self.to, self.since) = (self.part(now, ms), 0.0, now);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::HWND;

    fn note(title: &str) -> NtNotif {
        NtNotif { title: title.into(), ..Default::default() }
    }

    fn titles(s: &State) -> Vec<&str> {
        s.list.iter().map(|c| c.n.title.as_str()).collect()
    }

    fn three() -> State {
        let mut s = State::NEW;
        for t in ["1", "2", "3"] {
            assert!(s.come(note(t), 1_000));
        }
        s
    }

    #[test]
    fn the_fourth_card_waits_for_a_place() {
        let mut s = three();
        assert!(!s.come(note("4"), 1_000));
        s.click(0);
        s.fill(3_000);
        assert_eq!(titles(&s), ["2", "3", "4"]);
        assert_eq!(s.list[2].until, 8_000, "its time begins when it is shown");
    }

    #[test]
    fn no_more_than_six_wait() {
        let mut s = three();
        for i in 0..20 {
            s.come(note(&i.to_string()), 1_000);
        }
        assert_eq!(s.waiting.len(), 6);
        assert_eq!(s.waiting[5].title, "5", "the later ones are only in the list behind the clock");
    }

    #[test]
    fn a_card_under_the_mouse_stays_and_then_two_seconds_more() {
        let mut s = three();
        assert_eq!(s.next_end(), Some(Some(6_000)));
        assert!(s.hover((1, Part::Open), 5_000));
        assert!(!s.hover((1, Part::Open), 5_500), "nothing new to draw");
        assert_eq!(s.next_end(), Some(None));
        assert!(s.hover(NO_HIT, 9_000));
        assert_eq!(s.next_end(), Some(Some(11_000)));
        s.drop_old(11_000);
        assert_eq!(s.next_end(), None);
    }

    #[test]
    fn a_click_beside_the_cards_takes_nothing() {
        let mut s = three();
        assert!(s.click(3).is_none());
        assert_eq!(s.list.len(), 3);
    }

    #[test]
    fn a_window_turns_round_where_it_is() {
        let mut w = Shown { h: HWND(1 as _), ..Shown::NONE };
        w.come(1_000, 170.0);
        assert_eq!(w.part(1_170, 170.0), 1.0);
        w.come(5_000, 170.0);
        assert_eq!(w.since, 1_000, "volume again and again does not start over");
        assert!(w.leave(6_000, 170.0));
        assert!(!w.leave(6_010, 170.0));
        let half = w.part(6_050, 170.0);
        w.come(6_050, 170.0);
        assert_eq!(w.from, half);
        assert_eq!(w.part(6_050, 0.0), 1.0, "without animations it is there at once");
    }

    #[test]
    fn nothing_leaves_without_a_window() {
        assert!(!Shown::NONE.clone().leave(1, 170.0));
    }
}

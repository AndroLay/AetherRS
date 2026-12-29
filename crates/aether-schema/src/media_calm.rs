//! Telling a real play or pause from a page that flips between the two many times a second.
//!
//! Some web players do that for minutes. Every flip made the taskbar lay itself out again. After a few flips in a
//! row the media worker stops listening and looks every `LOOK_MS` instead, until the state holds still.

/// This many changes within `WINDOW_MS` are no longer someone pressing play.
const FLIPS: usize = 4;
const WINDOW_MS: u64 = 4_000;
/// How often to look while it flickers.
pub const LOOK_MS: u32 = 2_000;
/// Looks in a row with the same answer before events are trusted again.
const STILL: u32 = 4;

#[derive(Default, Debug)]
pub struct Calm {
    raw: i32,
    shown: i32,
    changes: Vec<u64>,
    /// Some(looks with the same answer) while it flickers.
    noisy: Option<u32>,
}

impl Calm {
    /// Take the state just read and return the one to show. `asked`: the user pressed a button, so it counts at once.
    pub fn see(&mut self, state: i32, now: u64, asked: bool) -> i32 {
        let changed = state != self.raw;
        self.raw = state;
        if asked {
            self.changes.clear();
            self.shown = state;
            return state;
        }
        if let Some(same) = self.noisy.as_mut() {
            *same = if changed { 0 } else { *same + 1 };
            let same = *same;
            if same > 0 {
                self.shown = state;
            }
            if same >= STILL {
                self.noisy = None;
                self.changes.clear();
            }
            return self.shown;
        }
        if changed {
            self.changes.retain(|t| now.saturating_sub(*t) < WINDOW_MS);
            self.changes.push(now);
            if self.changes.len() >= FLIPS {
                self.noisy = Some(0);
                return self.shown;
            }
        }
        self.shown = state;
        state
    }

    pub fn noisy(&self) -> bool {
        self.noisy.is_some()
    }

    /// Another player: start over.
    pub fn reset(&mut self) {
        *self = Calm::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn play_and_pause_show_at_once() {
        let mut c = Calm::default();
        assert_eq!(c.see(4, 0, false), 4);
        assert_eq!(c.see(5, 1500, false), 5);
        assert_eq!(c.see(4, 9000, false), 4);
        assert!(!c.noisy());
    }

    #[test]
    fn flicker_is_held_until_it_stops() {
        let mut c = Calm::default();
        let mut shown = Vec::new();
        for i in 0..40u64 {
            shown.push(c.see(if i % 2 == 0 { 4 } else { 5 }, i * 200, false));
        }
        assert!(c.noisy());
        let switches = shown.windows(2).filter(|w| w[0] != w[1]).count();
        assert!(switches <= 3, "{switches} changes reached the taskbar");
        // It ends on "paused": shown after the second look, events are back after four.
        let mut t = 10_000;
        let mut looks = 0;
        c.see(5, t, false);
        while c.noisy() {
            t += LOOK_MS as u64;
            looks += 1;
            assert_eq!(c.see(5, t, false), 5);
        }
        assert!(looks <= 4, "{looks}");
        assert_eq!(c.see(4, t + 500, false), 4, "a real play counts at once again");
    }

    #[test]
    fn the_users_own_button_always_counts() {
        let mut c = Calm::default();
        for i in 0..10u64 {
            c.see(if i % 2 == 0 { 4 } else { 5 }, i * 100, false);
        }
        assert!(c.noisy());
        assert_eq!(c.see(4, 1200, true), 4);
        c.reset();
        assert!(!c.noisy());
    }
}

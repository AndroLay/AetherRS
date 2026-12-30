//! The focus session: times of work with rests between them. There is one for the whole desktop; Clock, the notch, the
//! taskbar, and the widget show and control the same one, and it goes on when Clock is closed.
//!
//! It is one line in the registry. While it runs, only the moment of its end is stored, so nobody has to count.

use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::core::w;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, PostMessageW, RegisterWindowMessageW, HWND_BROADCAST};

const NAME: &str = "Focus";
/// Longest length of one part.
pub const LONGEST: u32 = 12 * 3600;
/// An end that was missed for longer than this (the PC slept): the next part waits for the user.
const MISSED_MS: u64 = 10 * 60_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Work,
    Rest,
    Long,
}

impl Phase {
    pub fn label(self) -> &'static str {
        match self {
            Phase::Work => "Focus",
            Phase::Rest => "Rest",
            Phase::Long => "Long rest",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Run {
    Idle,
    /// Until this moment (milliseconds since 1970).
    Until(u64),
    /// With so much left (milliseconds).
    Paused(u64),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Focus {
    /// Lengths in seconds.
    pub work: u32,
    pub rest: u32,
    pub long: u32,
    /// So many times of work, then the long rest.
    pub rounds: u32,
    /// The next part starts by itself.
    pub goes_on: bool,
    pub phase: Phase,
    /// 1 = the first.
    pub round: u32,
    pub run: Run,
    /// Finished times of work on `day` (YYYYMMDD).
    pub day: u32,
    pub done: u32,
}

impl Default for Focus {
    fn default() -> Self {
        Focus { work: 25 * 60, rest: 5 * 60, long: 15 * 60, rounds: 4, goes_on: true, phase: Phase::Work, round: 1, run: Run::Idle, day: 0, done: 0 }
    }
}

impl Focus {
    pub fn length(&self, p: Phase) -> u32 {
        match p {
            Phase::Work => self.work,
            Phase::Rest => self.rest,
            Phase::Long => self.long,
        }
    }

    pub fn total_ms(&self) -> u64 {
        u64::from(self.length(self.phase)) * 1000
    }

    pub fn left_ms(&self, now: u64) -> u64 {
        match self.run {
            Run::Idle => self.total_ms(),
            Run::Until(end) => end.saturating_sub(now),
            Run::Paused(left) => left,
        }
    }

    pub fn running(&self) -> bool {
        matches!(self.run, Run::Until(_))
    }

    pub fn due(&self, now: u64) -> bool {
        matches!(self.run, Run::Until(end) if end <= now)
    }

    /// Start, pause, or go on.
    pub fn toggle(&mut self, now: u64) {
        self.run = match self.run {
            Run::Until(_) => Run::Paused(self.left_ms(now).max(1)),
            _ => Run::Until(now + self.left_ms(now)),
        };
    }

    /// Back to the first round.
    pub fn stop(&mut self) {
        (self.phase, self.round, self.run) = (Phase::Work, 1, Run::Idle);
    }

    fn next(&mut self) {
        (self.phase, self.round) = match self.phase {
            Phase::Work if self.round >= self.rounds => (Phase::Long, self.round),
            Phase::Work => (Phase::Rest, self.round),
            Phase::Rest => (Phase::Work, self.round + 1),
            Phase::Long => (Phase::Work, 1),
        };
    }

    /// On to the next part without finishing this one.
    pub fn skip(&mut self, now: u64) {
        let was = self.run;
        self.next();
        self.run = if matches!(was, Run::Until(_)) { Run::Until(now + self.total_ms()) } else { Run::Idle };
    }

    /// The time of this part is over.
    pub fn finish(&mut self, now: u64, today: u32) {
        let late = match self.run {
            Run::Until(end) => now.saturating_sub(end),
            _ => 0,
        };
        if self.phase == Phase::Work {
            self.done = self.done_on(today) + 1;
            self.day = today;
        }
        self.next();
        self.run = if self.goes_on && late < MISSED_MS { Run::Until(now + self.total_ms()) } else { Run::Idle };
    }

    pub fn done_on(&self, today: u32) -> u32 {
        if self.day == today { self.done } else { 0 }
    }

    /// Another length. A part that is under way keeps its own.
    pub fn set_length(&mut self, p: Phase, secs: u32) {
        let secs = secs.clamp(1, LONGEST);
        match p {
            Phase::Work => self.work = secs,
            Phase::Rest => self.rest = secs,
            Phase::Long => self.long = secs,
        }
    }

    pub fn to_text(&self) -> String {
        let phase = ["W", "R", "L"][self.phase as usize];
        let (run, ms) = match self.run {
            Run::Idle => ("I", 0),
            Run::Until(t) => ("U", t),
            Run::Paused(t) => ("P", t),
        };
        format!("1|{}|{}|{}|{}|{}|{phase}|{}|{run}|{ms}|{}|{}", self.work, self.rest, self.long, self.rounds, u8::from(self.goes_on), self.round, self.day, self.done)
    }

    pub fn from_text(s: &str) -> Option<Focus> {
        let v: Vec<&str> = s.split('|').collect();
        let [version, work, rest, long, rounds, goes_on, phase, round, run, ms, day, done] = v.as_slice() else { return None };
        let secs = |s: &str| s.parse::<u32>().ok().filter(|n| (1..=LONGEST).contains(n));
        let ms = ms.parse::<u64>().ok()?;
        let rounds = rounds.parse::<u32>().ok()?.clamp(1, 12);
        let f = Focus {
            work: secs(work)?,
            rest: secs(rest)?,
            long: secs(long)?,
            rounds,
            goes_on: *goes_on == "1",
            phase: match *phase {
                "W" => Phase::Work,
                "R" => Phase::Rest,
                "L" => Phase::Long,
                _ => return None,
            },
            round: round.parse::<u32>().ok()?.clamp(1, rounds),
            run: match *run {
                "I" => Run::Idle,
                "U" => Run::Until(ms),
                "P" => Run::Paused(ms),
                _ => return None,
            },
            day: day.parse().ok()?,
            done: done.parse().ok()?,
        };
        (*version == "1").then_some(f)
    }
}

/// "25" = minutes, "1:30" = minutes and seconds, "1:00:00" with hours. In seconds.
pub fn read_length(s: &str) -> Option<u32> {
    let v: Vec<u32> = s.trim().split(':').map(|p| p.trim().parse::<u32>().ok().filter(|n| *n < 1000)).collect::<Option<_>>()?;
    let secs = match v.as_slice() {
        [m] => m * 60,
        [m, s] => m * 60 + s,
        [h, m, s] => h * 3600 + m * 60 + s,
        _ => return None,
    };
    (1..=LONGEST).contains(&secs).then_some(secs)
}

/// "25 min", "1:30", "1:00:00"
pub fn show_length(secs: u32) -> String {
    match (secs / 3600, secs / 60 % 60, secs % 60) {
        (0, m, 0) => format!("{m} min"),
        (0, m, s) => format!("{m}:{s:02}"),
        (h, m, s) => format!("{h}:{m:02}:{s:02}"),
    }
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |t| t.as_millis() as u64)
}

pub fn today() -> u32 {
    // SAFETY: no parameters.
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    u32::from(t.wYear) * 10_000 + u32::from(t.wMonth) * 100 + u32::from(t.wDay)
}

/// Sent to every window when the session was changed by any program.
pub fn changed_msg() -> u32 {
    // SAFETY: NUL-terminated literal.
    unsafe { RegisterWindowMessageW(w!("AetherRS.FocusChanged")) }
}

/// Read lately; painting asks several times.
static KEPT: Mutex<Option<(Instant, Focus)>> = Mutex::new(None);

fn read() -> Focus {
    crate::reg::get_string(crate::reg::OUR_KEY, NAME).and_then(|s| Focus::from_text(&s)).unwrap_or_default()
}

pub fn current() -> Focus {
    let mut k = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    match &*k {
        Some((t, f)) if t.elapsed() < Duration::from_secs(1) => f.clone(),
        _ => {
            let f = read();
            *k = Some((Instant::now(), f.clone()));
            f
        }
    }
}

/// Another program changed it.
pub fn forget() {
    *KEPT.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// Change the session and tell everybody.
pub fn change(f: impl FnOnce(&mut Focus)) -> Focus {
    let before = read();
    let mut now = before.clone();
    f(&mut now);
    *KEPT.lock().unwrap_or_else(|e| e.into_inner()) = Some((Instant::now(), now.clone()));
    if now != before {
        let _ = crate::reg::set_string(crate::reg::OUR_KEY, NAME, &now.to_text());
        // SAFETY: a message without pointers.
        let _ = unsafe { PostMessageW(Some(HWND_BROADCAST), changed_msg(), WPARAM(0), LPARAM(0)) };
    }
    now
}

/// End the part that is over, once. `None` = nothing is due, or another program was quicker.
pub fn finish_if_due() -> Option<Focus> {
    let now = now_ms();
    let mut did = false;
    let f = change(|f| {
        if f.due(now) {
            f.finish(now, today());
            did = true;
        }
    });
    did.then_some(f)
}

/// The desktop ends the parts and rings, with a notch or without. Where it doesn't run, Clock does.
pub fn desktop_is_there() -> bool {
    // SAFETY: NUL-terminated literal.
    notch_is_there() || unsafe { FindWindowW(w!("AetherRSShellMsg"), None) }.is_ok_and(|h| !h.0.is_null())
}

/// Somebody at another program sees in the notch why Clock rings.
pub fn notch_is_there() -> bool {
    // SAFETY: NUL-terminated literal.
    unsafe { FindWindowW(w!("AetherRSShellNotch"), None) }.is_ok_and(|h| !h.0.is_null())
}

/// What to say when a new part begins.
pub fn news(f: &Focus) -> String {
    match (f.phase, f.running()) {
        (Phase::Work, true) => format!("Back to focus \u{00B7} round {} of {}", f.round, f.rounds),
        (Phase::Work, false) => "Rest is over \u{00B7} ready to focus again".into(),
        (Phase::Rest, _) => format!("Time for a rest \u{00B7} {}", show_length(f.rest)),
        (Phase::Long, _) => format!("Time for a long rest \u{00B7} {}", show_length(f.long)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounds_lead_to_the_long_rest_and_begin_again() {
        let mut f = Focus { rounds: 2, ..Default::default() };
        f.toggle(1_000);
        assert_eq!(f.run, Run::Until(1_000 + 1_500_000));
        let mut t = 1_501_000;
        for (phase, round) in [(Phase::Rest, 1), (Phase::Work, 2), (Phase::Long, 2), (Phase::Work, 1)] {
            assert!(f.due(t));
            f.finish(t, 20261224);
            assert_eq!((f.phase, f.round), (phase, round));
            t += f.total_ms();
        }
        assert_eq!((f.done_on(20261224), f.done_on(20261225)), (2, 0));
    }

    #[test]
    fn a_pause_keeps_what_is_left() {
        let mut f = Focus::default();
        f.toggle(0);
        f.toggle(600_000);
        assert_eq!(f.run, Run::Paused(900_000));
        f.toggle(5_000_000);
        assert_eq!(f.left_ms(5_000_000), 900_000);
        // Skipping counts nothing.
        f.skip(5_000_000);
        assert_eq!((f.phase, f.done, f.running()), (Phase::Rest, 0, true));
        f.stop();
        assert_eq!((f.phase, f.round, f.run), (Phase::Work, 1, Run::Idle));
    }

    #[test]
    fn after_a_long_sleep_or_by_choice_the_next_part_waits() {
        let mut f = Focus { run: Run::Until(1_000), ..Default::default() };
        f.finish(1_000 + 3 * 3_600_000, 1);
        assert_eq!((f.phase, f.run), (Phase::Rest, Run::Idle));
        let mut f = Focus { goes_on: false, run: Run::Until(1_000), ..Default::default() };
        f.finish(1_000, 1);
        assert_eq!(f.run, Run::Idle);
    }

    #[test]
    fn it_survives_being_written_down() {
        for run in [Run::Idle, Run::Until(1_798_000_000_123), Run::Paused(5)] {
            let f = Focus { work: 61, rounds: 3, round: 2, phase: Phase::Long, run, day: 20261224, done: 7, goes_on: false, ..Default::default() };
            assert_eq!(Focus::from_text(&f.to_text()), Some(f));
        }
        for bad in ["", "1|2|3", "2|1500|300|900|4|1|W|1|I|0|0|0", "1|0|300|900|4|1|W|1|I|0|0|0", "1|1500|300|900|4|1|X|1|I|0|0|0"] {
            assert_eq!(Focus::from_text(bad), None, "{bad}");
        }
    }

    #[test]
    fn lengths_are_read_and_shown() {
        assert_eq!((read_length("25"), read_length("1:30"), read_length("1:00:05")), (Some(1500), Some(90), Some(3605)));
        assert_eq!((read_length("0"), read_length("a"), read_length("99999"), read_length("13:00:00")), (None, None, None, None));
        assert_eq!((show_length(1500), show_length(90), show_length(3605)), ("25 min".into(), "1:30".into(), "1:00:05".into()));
    }
}

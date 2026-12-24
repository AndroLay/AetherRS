//! What `aetherboot` decides while it looks after the shell: whether it is frozen, and when Windows has started the
//! programs of the sign-in. The decisions know no windows and no clocks, so tests can play every case.

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{SendMessageTimeoutW, SMTO_BLOCK, WM_NULL};

/// Whether a window still handles messages.
pub fn answers(h: HWND) -> bool {
    // SAFETY: an empty message; a window that is gone by now makes it fail at once.
    unsafe { SendMessageTimeoutW(h, WM_NULL, WPARAM(0), LPARAM(0), SMTO_BLOCK, ASK_MS, None) }.0 != 0
}

/// How often the shell is asked whether it still answers, and how soon again after a missing answer.
pub const EVERY_MS: u32 = 4_000;
pub const AGAIN_MS: u32 = 1_000;
/// How long one question may take.
pub const ASK_MS: u32 = 2_000;
/// Frozen for this long: the shell is ended and started again. The longest pause ever logged was 1.2 s.
pub const PATIENCE_MS: u64 = 10_000;
/// After waking up the PC is busy; nothing is counted for this long.
pub const AFTER_SLEEP_MS: u64 = 30_000;
/// A shell that has no window after this long never got ready.
pub const START_MS: u64 = 60_000;

/// What one look at the shell showed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seen {
    Answers,
    Silent,
    /// Its window is not there.
    Missing,
}

#[derive(Default)]
pub struct Watch {
    silent_ms: u64,
    misses: u32,
    rest_until: u64,
    /// It had a window once: a missing one means that it is closing, not that it never got ready.
    was_there: bool,
}

impl Watch {
    /// One look, `gap_ms` after the last one, of which the PC slept `slept_ms`; `up_ms` = how long the shell has been
    /// running. `true` = end it and start it again.
    pub fn look(&mut self, seen: Seen, gap_ms: u64, slept_ms: u64, up_ms: u64) -> bool {
        if slept_ms > 1_000 {
            self.rest_until = up_ms + AFTER_SLEEP_MS;
        }
        // This program was held up as well, so it says nothing about the shell alone.
        let late = gap_ms > u64::from(EVERY_MS + ASK_MS) * 2;
        if seen == Seen::Answers || late || up_ms < self.rest_until {
            self.was_there |= seen == Seen::Answers;
            self.silent_ms = 0;
            self.misses = 0;
            return false;
        }
        if seen == Seen::Missing {
            return !self.was_there && up_ms >= START_MS;
        }
        self.was_there = true;
        self.misses += 1;
        // The time before the first missing answer was fine.
        self.silent_ms += if self.misses == 1 { u64::from(ASK_MS).min(gap_ms) } else { gap_ms };
        self.misses >= 4 && self.silent_ms >= PATIENCE_MS
    }

    pub fn silent_ms(&self) -> u64 {
        self.silent_ms
    }

    pub fn wait_ms(&self) -> u32 {
        if self.misses == 0 { EVERY_MS } else { AGAIN_MS }
    }
}

/// How far Windows is with the programs of the sign-in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Startup {
    /// Everything has been started, and it has been quiet since.
    Done,
    /// A list or a program is still being worked on. However long that takes: it would be lost without Explorer.
    Open,
    /// Nothing is open, but our own entry has not been seen, so more may come.
    Unclear,
}

/// Stands beside the numbers of Windows: our own `Run` entry has been started.
pub const OWN: u32 = 1;
/// Explorer's own step for them has begun or ended.
pub const STEP: u32 = 2;
pub const STEP_END: u32 = 3;

/// Windows writes down when it starts the programs of the sign-in: 9705/9706 = a list began/ended, 9707/9708 = a
/// program began/ended starting. `log` = (event, how long ago in ms), the oldest first.
pub fn startup(log: &[(u32, u64)], quiet_ms: u64) -> Startup {
    // What is still open. An end without its beginning is older than the log that was read.
    let open = |begin: u32, end: u32| {
        log.iter().fold(0u32, |n, e| if e.0 == begin { n + 1 } else if e.0 == end { n.saturating_sub(1) } else { n })
    };
    if open(STEP, STEP_END) > 0 || open(9705, 9706) > 0 || open(9707, 9708) > 0 || log.iter().any(|e| e.1 < quiet_ms) {
        Startup::Open
    } else if log.iter().any(|e| matches!(e.0, OWN | STEP_END)) {
        Startup::Done
    } else {
        Startup::Unclear
    }
}

/// How far back the programs of a sign-in are looked for.
pub const STARTUP_LOG_MS: u64 = 300_000;

/// The last `back_ms` of what Windows wrote about the programs of the sign-in; see `startup`.
pub fn startup_log(quiet_ms: u64, back_ms: u64) -> Option<Vec<(u32, u64)>> {
    use windows::Win32::System::EventLog::{EvtQuery, EvtQueryChannelPath};
    let ids = "(EventID=9705 or EventID=9706 or EventID=9707 or EventID=9708 or EventID=9648 or EventID=9649)";
    let read = |ms: u64| -> Option<Vec<u32>> {
        let q = crate::wide::to_wide_z(&format!("*[System[{ids} and TimeCreated[timediff(@SystemTime) <= {ms}]]]"));
        let channel = crate::wide::to_wide_z("Microsoft-Windows-Shell-Core/Operational");
        // SAFETY: both texts end with a zero and live for the call.
        let set = unsafe { EvtQuery(None, crate::wide::pcw(&channel), crate::wide::pcw(&q), EvtQueryChannelPath.0) }.ok()?;
        let mut out = Vec::new();
        while let Some((id, words)) = next_event(set) {
            match id {
                // Explorer notes many steps this way.
                9648 | 9649 if words.contains("desktopstartupapps") => out.push(if id == 9648 { STEP } else { STEP_END }),
                9648 | 9649 => {}
                _ => out.push(id),
            }
            if id == 9708 && words.contains("aetherboot.exe") {
                out.push(OWN);
            }
        }
        // SAFETY: opened above, used by nobody else.
        let _ = unsafe { windows::Win32::System::EventLog::EvtClose(set) };
        Some(out)
    };
    let fresh = !read(quiet_ms)?.is_empty();
    Some(read(back_ms)?.into_iter().map(|id| (id, if fresh { 0 } else { quiet_ms })).collect())
}

/// The number of the next event, and everything it says, in small letters.
fn next_event(set: windows::Win32::System::EventLog::EVT_HANDLE) -> Option<(u32, String)> {
    use windows::Win32::System::EventLog::{EvtClose, EvtNext, EvtRender, EvtRenderEventXml, EVT_HANDLE};
    let (mut one, mut got) = ([0isize; 1], 0u32);
    // SAFETY: room for one event, as the function is told by the slice.
    unsafe { EvtNext(set, &mut one, 1_000, 0, &mut got) }.ok()?;
    let ev = EVT_HANDLE(one[0]);
    let mut buf = vec![0u16; 8192];
    let (mut used, mut parts) = (0u32, 0u32);
    // SAFETY: the size is given in bytes and matches the buffer.
    let ok = unsafe { EvtRender(None, ev, EvtRenderEventXml.0, (buf.len() * 2) as u32, Some(buf.as_mut_ptr().cast()), &mut used, &mut parts) };
    // SAFETY: got from EvtNext, used by nobody else.
    let _ = unsafe { EvtClose(ev) };
    ok.ok()?;
    let xml = String::from_utf16_lossy(&buf[..(used as usize / 2).min(buf.len())]);
    let rest = &xml[xml.find("<EventID")?..];
    let id = rest[rest.find('>')? + 1..].split('<').next()?.trim().parse().ok()?;
    Some((id, xml.to_ascii_lowercase()))
}

//! What `aetherboot` decides when the shell has ended, and how long it waits at sign-in and for one app of Windows. Like
//! `watch.rs` it knows no windows and no clocks: `aetherboot` looks, this decides, and tests can play every case.

use crate::takeover::watch::Startup;

/// A shell that ended this soon was not closed by the user, whatever it says.
pub const TOO_SOON_MS: u64 = 20_000;
/// More than `MOST` ends within this time: the shell does not work.
pub const WITHIN_MS: u64 = 120_000;
pub const MOST: u32 = 3;

/// What was found when the shell had ended.
#[derive(Clone, Copy, Debug, Default)]
pub struct Ended {
    pub code: u32,
    /// How long it ran.
    pub ran_ms: u64,
    /// The user or a program asked for Windows.
    pub go_back: bool,
    /// The installer put a new version in place and asked the old one to end.
    pub new_version: bool,
    /// AetherRS was turned off in Settings.
    pub turned_off: bool,
    pub updating: bool,
    /// Another shell is running already.
    pub another: bool,
    /// Explorer is wanted for one app.
    pub for_one_app: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    /// To the start of the loop, which brings Windows back when that was asked, waits for an update and finds a shell.
    Again,
    /// The same, and an Explorer that Windows starts meanwhile is closed.
    NewVersion,
    TurnedOff,
    ForOneApp,
    /// The user closed it: Windows leads.
    Closed,
    /// It failed. `Restarts` says whether it is started again.
    Failed,
}

impl Ended {
    pub fn next(&self) -> Next {
        if self.go_back {
            return Next::Again;
        }
        if self.code != 0 {
            return Next::Failed;
        }
        if self.new_version {
            Next::NewVersion
        } else if self.turned_off {
            Next::TurnedOff
        } else if self.updating || self.another {
            Next::Again
        } else if self.for_one_app {
            Next::ForOneApp
        } else if self.ran_ms >= TOO_SOON_MS {
            Next::Closed
        } else {
            Next::Failed
        }
    }
}

/// How often the shell failed lately.
pub struct Restarts {
    count: u32,
    since: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Try {
    /// Start it again after so many milliseconds.
    After(u32),
    /// The same, but without what other programs show, in case one of them is the reason.
    WithoutAddons(u32),
    /// It does not work: back to Explorer.
    GiveUp,
}

impl Restarts {
    pub fn new(now: u64) -> Self {
        Self { count: 0, since: now }
    }

    /// The shell failed at `now`.
    pub fn failed(&mut self, now: u64) -> Try {
        if now.saturating_sub(self.since) > WITHIN_MS {
            *self = Self::new(now);
        }
        self.count += 1;
        match self.count {
            1 => Try::After(50),
            // Twice in a row; again and again: give the PC a moment.
            2 => Try::WithoutAddons(1_500),
            n if n > MOST => Try::GiveUp,
            _ => Try::After(1_500),
        }
    }
}

/// How long Windows may take for the programs of the sign-in. `early`: AetherRS is on the screen already and nobody
/// waits, but Windows has not even begun yet.
#[derive(Clone, Copy, Debug)]
pub struct Patience {
    /// Nothing is open, but it is not certain that this was all; or Windows' notes can't be read.
    unclear_ms: u64,
    /// Something is open.
    open_ms: u64,
    /// At least this long when apps from the Store start as well: they are not written down.
    pub store_ms: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wait {
    On,
    /// Everything is started: switch.
    Started,
    /// There is nothing more to wait for: switch.
    Enough,
    /// Programs are still being started after a very long time. Explorer has to stay, or they would be lost.
    ExplorerStays,
}

impl Patience {
    pub fn new(early: bool) -> Self {
        if early {
            Self { unclear_ms: 240_000, open_ms: 900_000, store_ms: 45_000 }
        } else {
            Self { unclear_ms: 20_000, open_ms: 120_000, store_ms: 20_000 }
        }
    }

    /// `now` = what Windows wrote down (`None`: it can't be read), `gone_ms` = how long this has been waiting.
    pub fn look(&self, now: Option<Startup>, gone_ms: u64) -> Wait {
        match now {
            Some(Startup::Done) => Wait::Started,
            Some(Startup::Open) if gone_ms >= self.open_ms => Wait::ExplorerStays,
            Some(Startup::Unclear) | None if gone_ms >= self.unclear_ms => Wait::Enough,
            _ => Wait::On,
        }
    }
}

/// Explorer is there for one app. When is it no longer needed?
#[derive(Default)]
pub struct OneApp {
    seen: bool,
    idle_ms: u64,
}

impl OneApp {
    /// One look, `gap_ms` after the last one; `gone_ms` = how long this has been going on. `true` = the app has been closed
    /// for 20 s, or never appeared within 60 s.
    pub fn over(&mut self, open: bool, gap_ms: u64, gone_ms: u64) -> bool {
        if open {
            self.seen = true;
            self.idle_ms = 0;
        } else {
            self.idle_ms += gap_ms;
        }
        if self.seen { self.idle_ms >= 20_000 } else { gone_ms >= 60_000 }
    }

    pub fn seen(&self) -> bool {
        self.seen
    }
}

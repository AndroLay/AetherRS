//! What is known about updates and what is being done, for the page that shows it. The page reads `with` and is told when something changed.

use std::sync::Mutex;
use std::sync::atomic::{AtomicIsize, Ordering};

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};
use crate::updates::kinds::{AppUpdate, Phase, Step, WinUpdate, Work};

use crate::updates::kinds;
use crate::updates::fetch::Stop;

/// To the Settings window: `with` has something new.
pub const WM_UPDATES: u32 = WM_APP + 61;

#[derive(Default)]
pub struct State {
    pub apps: Phase,
    pub app_list: Vec<AppUpdate>,
    /// Progress and results by app id.
    pub steps: Vec<(String, Step)>,
    pub win: Phase,
    pub win_list: Vec<WinUpdate>,
    /// The apps that are in work right now: one can download while another one is installed.
    pub active: Vec<String>,
    /// Which of them shall stop, and how.
    pub wishes: Vec<(String, Stop)>,
    /// The running Windows installation; None = none is running.
    pub win_step: Option<Work>,
    /// The user wants the Windows installation to pause.
    pub win_paused: bool,
    /// Progress and results by title.
    pub win_steps: Vec<(String, Step)>,
    /// Failed app ids that currently have a matching running process we can offer to close gracefully.
    pub closable: Vec<String>,
    /// Result of the last Windows installation.
    pub win_result: Option<String>,
    /// Recent Windows Update history from `IUpdateSearcher::QueryHistory`.
    pub win_history: Vec<kinds::WinUpdateHistory>,
    pub win_history_loaded: bool,
    pub win_history_loading: bool,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
static WINDOW: AtomicIsize = AtomicIsize::new(0);

pub fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(State::default))
}

/// The window that is told, for a copy of this program that has to report to it.
pub(crate) fn window() -> isize {
    WINDOW.load(Ordering::SeqCst)
}

/// Window that gets `WM_UPDATES`.
pub fn set_window(h: HWND) {
    WINDOW.store(h.0 as isize, Ordering::SeqCst);
}

pub(crate) fn tell() {
    let h = window();
    if h != 0 {
        // SAFETY: a window that is gone only makes the call fail.
        let _ = unsafe { PostMessageW(Some(HWND(h as *mut _)), WM_UPDATES, WPARAM(0), LPARAM(0)) };
    }
}

pub(crate) fn worker(name: &str, f: impl FnOnce() + Send + 'static) {
    let _ = std::thread::Builder::new().name(name.into()).spawn(move || {
        f();
        tell();
    });
}

pub(crate) fn put(list: &mut Vec<(String, Step)>, key: &str, s: Step) {
    match list.iter_mut().find(|(i, _)| i == key) {
        Some(e) => e.1 = s,
        None => list.push((key.to_string(), s)),
    }
}

impl State {
    pub fn step(&self, id: &str) -> Option<&Step> {
        self.steps.iter().find(|(i, _)| i == id).map(|(_, s)| s)
    }

    pub fn win_step_of(&self, title: &str) -> Option<&Step> {
        self.win_steps.iter().find(|(i, _)| i == title).map(|(_, s)| s)
    }

    pub fn set_step(&mut self, id: &str, s: Step) {
        put(&mut self.steps, id, s);
    }

    /// The turn of `id` has come. False when it was paused or updated in the meantime.
    pub fn begin(&mut self, id: &str) -> bool {
        let go = matches!(self.step(id), Some(Step::Working(_)));
        if go {
            self.leave(id);
            self.active.push(id.to_string());
        }
        go
    }

    pub(crate) fn leave(&mut self, id: &str) {
        self.active.retain(|i| i != id);
        self.wishes.retain(|w| w.0 != id);
    }

    pub fn wish(&self, id: &str) -> Option<Stop> {
        self.wishes.iter().find(|w| w.0 == id).map(|w| w.1)
    }

    /// Downloaded; now it waits until the installer before it is done. False when the user stopped it in this moment.
    pub fn waits(&mut self, id: &str) -> bool {
        let wish = self.wish(id);
        self.leave(id);
        self.set_step(id, Step::Working(Work { can_pause: true, ..Work::from("Waiting for its turn…") }));
        match wish {
            Some(w) => self.stop(id, w),
            None => return true,
        }
        false
    }

    /// Progress of the app in work. True when there is something new to show.
    pub fn progress(&mut self, id: &str, w: Work) -> bool {
        // Too late: it is being installed already.
        if !w.can_pause {
            self.wishes.retain(|x| x.0 != id);
        }
        let new = self.wish(id).is_none() && matches!(self.step(id), Some(Step::Working(old)) if *old != w);
        if new {
            self.set_step(id, Step::Working(w));
        }
        new
    }

    pub fn can_close(&self, id: &str) -> bool {
        matches!(self.step(id), Some(Step::Failed(_))) && self.closable.iter().any(|c| c == id)
    }

    pub fn finish(&mut self, id: &str, out: &kinds::Outcome) {
        let at = self.step(id).and_then(|s| if let Step::Working(w) = s { w.part } else { None });
        self.leave(id);
        self.closable.retain(|c| c != id);
        match out {
            Ok(kinds::End::Done { restart }) => self.set_step(id, Step::Done { restart: *restart }),
            Ok(kinds::End::Stopped(Stop::Pause)) => self.set_step(id, Step::Paused(at)),
            // As if nothing had happened: it can be updated another time.
            Ok(kinds::End::Stopped(Stop::Cancel)) => self.steps.retain(|s| s.0 != id),
            Err(e) => self.set_step(id, Step::Failed(e.clone())),
        }
    }

    /// Pause or cancel one app: at once while it waits, otherwise as soon as its download has stopped.
    pub fn stop(&mut self, id: &str, how: Stop) {
        let w = match self.step(id) {
            Some(Step::Working(w)) if w.can_pause => w.clone(),
            Some(Step::Paused(_)) if how == Stop::Cancel => Work::default(),
            _ => return,
        };
        if self.active.iter().any(|i| i == id) {
            let text = if how == Stop::Pause { "Pausing\u{2026}" } else { "Cancelling\u{2026}" };
            self.wishes.push((id.to_string(), how));
            self.set_step(id, Step::Working(Work { text: text.into(), can_pause: false, ..w }));
        } else if how == Stop::Pause {
            self.set_step(id, Step::Paused(w.part));
        } else {
            self.steps.retain(|s| s.0 != id);
        }
    }

    /// Is there something to cancel?
    pub fn can_cancel(&self, id: &str) -> bool {
        self.can_pause(id) || matches!(self.step(id), Some(Step::Paused(_)))
    }

    pub fn can_pause(&self, id: &str) -> bool {
        matches!(self.step(id), Some(Step::Working(w)) if w.can_pause)
    }

    /// Apps that would stop now.
    pub fn pausable(&self) -> Vec<String> {
        self.steps.iter().map(|(i, _)| i.clone()).filter(|i| self.can_pause(i)).collect()
    }

    /// Everything that runs, 0..1, and whether it is paused: for the button on the taskbar.
    pub fn overall(&self) -> Option<(f32, bool)> {
        if let Some(w) = &self.win_step {
            return Some((w.part.unwrap_or(0) as f32 / 1000.0, self.win_paused));
        }
        if !self.busy() {
            return None;
        }
        let of = |s: &Step| match s {
            Step::Working(w) => w.part.unwrap_or(0) as f32 / 1000.0,
            Step::Paused(_) => 0.0,
            _ => 1.0,
        };
        let going: Vec<f32> = self.steps.iter().filter(|s| !matches!(s.1, Step::Paused(_))).map(|s| of(&s.1)).collect();
        Some((going.iter().sum::<f32>() / going.len().max(1) as f32, false))
    }

    pub fn busy(&self) -> bool {
        self.steps.iter().any(|(_, s)| matches!(s, Step::Working(_)))
    }

    /// Apps that can still be updated: not done and not being worked on.
    pub fn open_ids(&self) -> Vec<String> {
        let open = |a: &&AppUpdate| !matches!(self.step(&a.id), Some(Step::Working(_) | Step::Done { .. }));
        self.app_list.iter().filter(open).map(|a| a.id.clone()).collect()
    }
}

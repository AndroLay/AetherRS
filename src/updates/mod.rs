//! Updates of Windows and of installed programs, for Settings > Updates and the daily reminder of the shell.
//! All work happens on worker threads; the window reads `with` and is told by a message when something changed.

pub mod apps;
pub mod pending;
pub mod windows_update;
#[rustfmt::skip]
#[allow(clippy::all)]
mod winget_api;

use apps::AppUpdate;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::Mutex;
use windows_update::WinUpdate;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::UI::WindowsAndMessaging::{IsWindow, PostMessageW, SendMessageW, WM_APP, WM_COPYDATA};

/// To the Settings window: `with` has something new.
pub const WM_UPDATES: u32 = WM_APP + 61;
/// WM_COPYDATA id of a progress line from the installing copy (administrator rights).
pub const COPY_PROGRESS: usize = 0x4155_5044;
/// Command line of that copy; followed by the window to report to.
pub const ARG_INSTALL: &str = "--install-windows-updates";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    /// Not looked yet.
    #[default]
    Idle,
    Checking,
    /// Looked; the list is current.
    Known,
    Failed(String),
}

/// Something that is being worked on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Work {
    pub text: String,
    /// How far it is, in thousandths. None = nobody knows.
    pub part: Option<u16>,
    pub can_pause: bool,
}

impl From<&str> for Work {
    fn from(t: &str) -> Self {
        Self { text: t.into(), ..Default::default() }
    }
}

/// What happens to one app or one Windows update right now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    Working(Work),
    /// Stopped by the user; it can go on.
    Paused(Option<u16>),
    Done { restart: bool },
    Failed(String),
}

#[derive(Default)]
pub struct State {
    pub apps: Phase,
    pub app_list: Vec<AppUpdate>,
    /// Progress and results by app id.
    pub steps: Vec<(String, Step)>,
    pub win: Phase,
    pub win_list: Vec<WinUpdate>,
    /// The app that is in work, and whether the user wants to pause it.
    pub active: Option<String>,
    pub stop_active: bool,
    /// The running Windows installation; None = none is running.
    pub win_step: Option<Work>,
    /// The user wants the Windows installation to pause.
    pub win_paused: bool,
    /// Progress and results by title.
    pub win_steps: Vec<(String, Step)>,
    /// Result of the last Windows installation.
    pub win_result: Option<String>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
static WINDOW: AtomicIsize = AtomicIsize::new(0);

pub fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(State::default))
}

/// Window that gets `WM_UPDATES`.
pub fn set_window(h: HWND) {
    WINDOW.store(h.0 as isize, Ordering::SeqCst);
}

fn tell() {
    let h = WINDOW.load(Ordering::SeqCst);
    if h != 0 {
        // SAFETY: a window that is gone only makes the call fail.
        let _ = unsafe { PostMessageW(Some(HWND(h as *mut _)), WM_UPDATES, WPARAM(0), LPARAM(0)) };
    }
}

fn worker(name: &str, f: impl FnOnce() + Send + 'static) {
    let _ = std::thread::Builder::new().name(name.into()).spawn(move || {
        f();
        tell();
    });
}

fn put(list: &mut Vec<(String, Step)>, key: &str, s: Step) {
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
            (self.active, self.stop_active) = (Some(id.to_string()), false);
        }
        go
    }

    /// Progress of the app in work. True when there is something new to show.
    pub fn progress(&mut self, id: &str, w: Work) -> bool {
        // Too late: it is being installed already.
        self.stop_active &= w.can_pause;
        let new = !self.stop_active && matches!(self.step(id), Some(Step::Working(old)) if *old != w);
        if new {
            self.set_step(id, Step::Working(w));
        }
        new
    }

    pub fn finish(&mut self, id: &str, out: &apps::Outcome) {
        let at = self.step(id).and_then(|s| if let Step::Working(w) = s { w.part } else { None });
        self.set_step(id, match out {
            Ok(apps::End::Done { restart }) => Step::Done { restart: *restart },
            Ok(apps::End::Paused) => Step::Paused(at),
            Err(e) => Step::Failed(e.clone()),
        });
        (self.active, self.stop_active) = (None, false);
    }

    /// Pause one app: at once while it waits, otherwise as soon as its download has stopped.
    pub fn pause(&mut self, id: &str) {
        let Some(Step::Working(w)) = self.step(id).filter(|_| self.can_pause(id)) else { return };
        if self.active.as_deref() == Some(id) {
            let w = Work { text: "Pausing\u{2026}".into(), can_pause: false, ..w.clone() };
            self.stop_active = true;
            self.set_step(id, Step::Working(w));
        } else {
            self.set_step(id, Step::Paused(None));
        }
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

/// Text next to "App updates".
pub fn apps_text(s: &State) -> String {
    match &s.apps {
        Phase::Idle => "See which installed apps have a newer version".into(),
        Phase::Checking => "Checking your apps…".into(),
        Phase::Failed(e) => e.clone(),
        Phase::Known if s.busy() => "Updating…".into(),
        Phase::Known => match s.open_ids().len() {
            0 => "Your apps are up to date".into(),
            1 => "1 app can be updated".into(),
            n => format!("{n} apps can be updated"),
        },
    }
}

/// Text next to one app: progress, result, or the versions.
pub fn app_text(s: &State, a: &AppUpdate) -> String {
    match s.step(&a.id) {
        Some(Step::Working(w)) => w.text.clone(),
        Some(Step::Paused(at)) => paused_text(*at),
        Some(Step::Done { restart: true }) => "Updated. Restart the PC to finish.".into(),
        Some(Step::Done { restart: false }) => format!("Updated to {}", a.to),
        Some(Step::Failed(e)) => e.clone(),
        None if a.to.is_empty() => format!("{} is installed, a newer version is available", a.from),
        None => format!("{} \u{2192} {}{}", a.from, a.to, if a.store { ", from the Microsoft Store" } else { "" }),
    }
}

fn percent(part: u16) -> u32 {
    (part as u32 + 5) / 10
}

pub fn paused_text(at: Option<u16>) -> String {
    match at {
        Some(p) if p > 0 => format!("Paused at {}%", percent(p)),
        _ => "Paused".into(),
    }
}

/// "Downloading, 43% of 280 MB". `size` in bytes, 0 = not known.
pub fn download_text(part: u16, size: u64) -> String {
    let mb = size as f64 / 1_048_576.0;
    let p = percent(part);
    match size {
        0 => format!("Downloading, {p}%"),
        _ if mb < 1.0 => format!("Downloading, {p}% of {} KB", size / 1024),
        _ if mb < 1000.0 => format!("Downloading, {p}% of {mb:.0} MB"),
        _ => format!("Downloading, {p}% of {:.1} GB", mb / 1024.0),
    }
}

/// Text next to one Windows update.
pub fn win_item_text(s: &State, title: &str, about: &str) -> String {
    match s.win_step_of(title) {
        Some(Step::Working(w)) => w.text.clone(),
        Some(Step::Paused(at)) => paused_text(*at),
        Some(Step::Done { .. }) => "Installed".into(),
        Some(Step::Failed(e)) => e.clone(),
        None => about.into(),
    }
}

/// Text next to "Windows Update". `restart` = an installed update waits for a restart.
pub fn win_text(s: &State, restart: bool) -> String {
    if let Some(w) = &s.win_step {
        return w.text.clone();
    }
    if let Some(t) = &s.win_result {
        return t.clone();
    }
    if restart {
        return "Restart the PC to finish an update".into();
    }
    match &s.win {
        Phase::Idle => "Security, feature and driver updates".into(),
        Phase::Checking => "Asking Windows Update. This can take a minute…".into(),
        Phase::Failed(e) => e.clone(),
        Phase::Known => match s.win_list.iter().filter(|u| !u.optional).count() {
            0 if s.win_list.is_empty() => "Windows is up to date".into(),
            0 => "Windows is up to date. Optional updates are listed below.".into(),
            1 => "1 update is ready to install".into(),
            n => format!("{n} updates are ready to install"),
        },
    }
}

/// Result line of the installing copy.
pub fn installed_text(r: &Result<windows_update::Installed, String>) -> String {
    match r {
        Err(e) => e.clone(),
        Ok(i) if i.done + i.failed == 0 && i.stopped => "Paused. What was downloaded is kept.".into(),
        Ok(i) if i.done + i.failed == 0 => "There was nothing to install".into(),
        Ok(i) => {
            let mut t = match i.done {
                0 => String::new(),
                1 => "1 update installed.".into(),
                n => format!("{n} updates installed."),
            };
            if i.failed > 0 {
                let f = if i.failed == 1 { "1 update failed.".to_string() } else { format!("{} updates failed.", i.failed) };
                t = format!("{t} {f}").trim().to_string();
            }
            if i.restart { format!("{t} Restart the PC to finish.") } else { t }
        }
    }
}

/// Look for app updates. Does nothing while a check or an update runs.
pub fn check_apps() {
    let go = with(|s| {
        let go = s.apps != Phase::Checking && !s.busy();
        if go {
            s.apps = Phase::Checking;
            s.app_list.clear();
            s.steps.clear();
        }
        go
    });
    if go {
        tell();
        worker("app-updates", || {
            let r = apps::check();
            with(|s| match r {
                Ok(v) => {
                    s.app_list = v;
                    s.apps = Phase::Known;
                }
                Err(e) => s.apps = Phase::Failed(e),
            });
        });
    }
}

/// Update these apps, one after the other. Apps already in work are left out.
pub fn update_apps(ids: Vec<String>) {
    let ids = with(|s| {
        let open = s.open_ids();
        let ids: Vec<String> = ids.into_iter().filter(|i| open.contains(i)).collect();
        let wait = Work { can_pause: true, ..Work::from("Waiting…") };
        ids.iter().for_each(|i| s.set_step(i, Step::Working(wait.clone())));
        ids
    });
    if ids.is_empty() {
        return;
    }
    tell();
    worker("app-update", move || {
        // Installers must not run side by side: a second request waits for the first.
        static ONE: Mutex<()> = Mutex::new(());
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let say = |id: &str, w: Work| {
            if with(|s| s.progress(id, w)) {
                tell();
            }
        };
        let begin = |id: &str| with(|s| s.begin(id));
        apps::upgrade(&ids, begin, || with(|s| s.stop_active), say, |id, out| {
            if let Err(e) = &out {
                crate::log::log(&format!("app update: {id}: {e}"));
            }
            with(|s| s.finish(id, &out));
            tell();
        });
    });
}

/// Pause these apps. `update_apps` lets them go on.
pub fn pause_apps(ids: &[String]) {
    with(|s| ids.iter().for_each(|i| s.pause(i)));
    tell();
}

/// Ask Windows Update.
pub fn check_windows() {
    let go = with(|s| {
        let go = s.win != Phase::Checking && s.win_step.is_none();
        if go {
            s.win = Phase::Checking;
            s.win_list.clear();
            s.win_steps.clear();
            s.win_result = None;
        }
        go
    });
    if go {
        tell();
        worker("windows-update", || {
            let r = windows_update::check();
            with(|s| match r {
                Ok(v) => {
                    s.win_list = v;
                    s.win = Phase::Known;
                }
                Err(e) => s.win = Phase::Failed(e),
            });
        });
    }
}

/// While this is set, the installing copy pauses. This copy makes it: that one has more rights, and what it makes could
/// not be changed from here.
const PAUSE_EVENT: windows::core::PCWSTR = windows::core::w!("Local\\AetherRSWindowsUpdatePause");
static PAUSE: AtomicIsize = AtomicIsize::new(0);

fn signal_pause(on: bool) -> bool {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::Threading::{CreateEventW, ResetEvent, SetEvent};
    // SAFETY: the event stays open for the life of the process.
    unsafe {
        if PAUSE.load(Ordering::SeqCst) == 0 {
            if let Ok(h) = CreateEventW(None, true, false, PAUSE_EVENT) {
                PAUSE.store(h.0 as isize, Ordering::SeqCst);
            }
        }
        let h = HANDLE(PAUSE.load(Ordering::SeqCst) as *mut _);
        !h.0.is_null() && if on { SetEvent(h) } else { ResetEvent(h) }.is_ok()
    }
}

/// Pause the Windows installation, or let it go on.
pub fn pause_windows(on: bool) {
    let ok = with(|s| s.win_step.is_some()) && signal_pause(on);
    if ok {
        with(|s| s.win_paused = on);
        tell();
    }
}

/// Install the Windows updates in a copy with administrator rights that reports to window `h`.
pub fn install_windows(h: HWND) {
    use crate::wide::{pcw, to_wide_z};
    use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_CANCELLED};
    use windows::Win32::System::Threading::{WaitForSingleObject, INFINITE};
    use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
    let go = with(|s| {
        let go = s.win_step.is_none();
        if go {
            s.win_step = Some("Waiting for permission…".into());
            s.win_result = None;
            s.win_paused = false;
            s.win_steps.clear();
        }
        go
    });
    if !go {
        return;
    }
    signal_pause(false);
    tell();
    let raw = h.0 as isize;
    worker("windows-install", move || {
        let exe = std::env::current_exe().unwrap_or_default();
        let (file, args, verb) = (to_wide_z(&exe.to_string_lossy()), to_wide_z(&format!("{ARG_INSTALL} {raw}")), to_wide_z("runas"));
        let mut si = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS,
            hwnd: HWND(raw as *mut _),
            lpVerb: pcw(&verb),
            lpFile: pcw(&file),
            lpParameters: pcw(&args),
            ..Default::default()
        };
        // SAFETY: the strings live for the call; the process handle is closed.
        let end = unsafe {
            match ShellExecuteExW(&mut si) {
                Ok(()) if !si.hProcess.is_invalid() => {
                    WaitForSingleObject(si.hProcess, INFINITE);
                    let _ = CloseHandle(si.hProcess);
                    None
                }
                Ok(()) => None,
                Err(_) if GetLastError() == ERROR_CANCELLED => Some("Not installed: permission was not given".to_string()),
                Err(e) => Some(format!("Couldn't start the installation (0x{:08X})", e.code().0 as u32)),
            }
        };
        with(|s| {
            // The last line of the installing copy is its result.
            let last = s.win_step.take().map(|w| w.text);
            s.win_result = end.or(last);
            s.win = Phase::Idle;
            s.win_paused = false;
            s.win_list.clear();
            s.win_steps.clear();
        });
    });
}

/// What the installing copy tells: the whole installation, and the update it works on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub all: Work,
    pub one: Option<(String, Step)>,
}

const SEP: char = '\u{1F}';

impl Report {
    pub fn write(&self) -> String {
        let part = |p: Option<u16>| p.map_or(String::new(), |p| p.to_string());
        let mut v = vec![self.all.text.clone(), part(self.all.part), u8::from(self.all.can_pause).to_string()];
        if let Some((title, s)) = &self.one {
            v.push(title.clone());
            v.extend(match s {
                Step::Working(w) => ["w".into(), part(w.part), w.text.clone()],
                Step::Paused(p) => ["p".into(), part(*p), String::new()],
                Step::Done { restart } => ["d".into(), String::new(), u8::from(*restart).to_string()],
                Step::Failed(e) => ["f".into(), String::new(), e.clone()],
            });
        }
        v.join(&SEP.to_string())
    }

    pub fn read(line: &str) -> Report {
        let v: Vec<&str> = line.split(SEP).collect();
        let get = |i: usize| v.get(i).copied().unwrap_or("");
        let part = |i: usize| get(i).parse::<u16>().ok().map(|p| p.min(1000));
        let step = match get(4) {
            "w" => Some(Step::Working(Work { text: get(6).into(), part: part(5), can_pause: false })),
            "p" => Some(Step::Paused(part(5))),
            "d" => Some(Step::Done { restart: get(6) == "1" }),
            "f" => Some(Step::Failed(get(6).into())),
            _ => None,
        };
        Report { all: Work { text: get(0).into(), part: part(1), can_pause: get(2) == "1" }, one: step.map(|s| (get(3).to_string(), s)) }
    }
}

/// A progress line arrived from the installing copy.
pub fn on_progress(line: &str) {
    let r = Report::read(line);
    with(|s| {
        if s.win_step.is_some() {
            s.win_step = Some(r.all);
            if let Some((title, step)) = r.one {
                put(&mut s.win_steps, &title, step);
            }
        }
    });
}

/// The installing copy itself: `aethersettings.exe --install-windows-updates <window>`.
pub fn run_install(window: isize) -> i32 {
    use windows::Win32::System::Power::{SetThreadExecutionState, ES_CONTINUOUS, ES_SYSTEM_REQUIRED};
    use windows::Win32::Foundation::WAIT_OBJECT_0;
    use windows::Win32::System::Threading::{CreateMutexW, OpenEventW, WaitForSingleObject, SYNCHRONIZATION_SYNCHRONIZE};
    // SAFETY: only asks.
    let gone = || !unsafe { IsWindow(Some(HWND(window as *mut _))) }.as_bool();
    let say = |r: Report| {
        let h = HWND(window as *mut _);
        let u: Vec<u16> = r.write().encode_utf16().collect();
        let cds = COPYDATASTRUCT { dwData: COPY_PROGRESS, cbData: (u.len() * 2) as u32, lpData: u.as_ptr() as _ };
        // SAFETY: u and cds live for the call. When Settings was closed, the installation goes on without it.
        unsafe {
            if IsWindow(Some(h)).as_bool() {
                SendMessageW(h, WM_COPYDATA, None, Some(LPARAM(&cds as *const _ as isize)));
            }
        }
    };
    // SAFETY: named mutex for the life of the process; the PC stays awake while this thread installs.
    unsafe {
        let _one = CreateMutexW(None, false, windows::core::w!("AetherRSWindowsUpdateInstall"));
        if windows::Win32::Foundation::GetLastError() == windows::Win32::Foundation::ERROR_ALREADY_EXISTS {
            say(Report { all: "Another installation is running. Try again when it is done.".into(), one: None });
            return 1;
        }
        // Another user's administrator account may not see it; then nothing can be paused.
        let pause = OpenEventW(SYNCHRONIZATION_SYNCHRONIZE, false, PAUSE_EVENT).ok();
        let held = || pause.is_some_and(|p| WaitForSingleObject(p, 0) == WAIT_OBJECT_0);
        // While it is paused, the PC may go to sleep.
        let awake = |on: bool| {
            SetThreadExecutionState(if on { ES_CONTINUOUS | ES_SYSTEM_REQUIRED } else { ES_CONTINUOUS });
        };
        awake(true);
        let r = windows_update::install(&windows_update::Hooks { say: &say, held: &held, can_hold: pause.is_some(), gone: &gone, awake: &awake });
        awake(false);
        say(Report { all: Work::from(installed_text(&r).as_str()), one: None });
        crate::log::log(&format!("windows update: {}", installed_text(&r)));
        i32::from(r.is_err())
    }
}

/// Marks the reminder among notifications; a click opens Settings > Updates.
pub const REMINDER: &str = "aetherrs-updates";

/// Text of the daily reminder, None when there is nothing to say.
pub fn reminder_text(list: &[AppUpdate]) -> Option<(String, String)> {
    let names: Vec<&str> = list.iter().map(|a| a.name.as_str()).collect();
    match names.as_slice() {
        [] => None,
        [one] => Some(("An app update is available".into(), one.to_string())),
        [a, b] => Some(("2 app updates are available".into(), format!("{a} and {b}"))),
        [a, b, rest @ ..] => {
            let n = names.len();
            Some((format!("{n} app updates are available"), format!("{a}, {b} and {} more", rest.len())))
        }
    }
}

/// Should the shell look now? Once a day. A clock that was set back counts as due.
pub fn reminder_due(now: u64, last: u64) -> bool {
    now < last || now - last >= 24 * 3600
}

/// Once a day, tell about app updates through `show(title, text)`. `on()` = the setting. Nothing is shown twice for
/// the same updates. The package manager is only loaded for the check.
pub fn start_reminder(on: impl Fn() -> bool + Send + 'static, show: impl Fn(String, String) + Send + 'static) {
    use crate::reg::{get_string, set_string, OUR_KEY};
    const LAST: &str = "LastAppUpdateCheck";
    const SHOWN: &str = "LastAppUpdateShown";
    let _ = std::thread::Builder::new().name("app-reminder".into()).stack_size(256 * 1024).spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(5 * 60));
        loop {
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
            let last = get_string(OUR_KEY, LAST).and_then(|s| s.trim().parse().ok()).unwrap_or(0);
            if on() && reminder_due(now, last) {
                set_string(OUR_KEY, LAST, &now.to_string());
                if let Ok(list) = apps::check() {
                    let key = list.iter().map(|a| format!("{}={}", a.id, a.to)).collect::<Vec<_>>().join("|");
                    if get_string(OUR_KEY, SHOWN).as_deref() != Some(key.as_str()) {
                        set_string(OUR_KEY, SHOWN, &key);
                        if let Some((title, text)) = reminder_text(&list) {
                            show(title, text);
                        }
                    }
                }
            }
            std::thread::sleep(std::time::Duration::from_secs(3600));
        }
    });
}

/// Made-up updates in every state, to look at the page (debug builds: `aethersettings.exe --page=updates --demo-updates`).
#[cfg(debug_assertions)]
pub fn demo() {
    let w = |part: u16, size: u64| Step::Working(Work { text: download_text(part, size), part: Some(part), can_pause: true });
    let app = |id: &str, from: &str, to: &str| AppUpdate { id: id.into(), name: id.into(), from: from.into(), to: to.into(), store: false };
    let win = |t: &str| WinUpdate { title: t.into(), ..Default::default() };
    with(|s| {
        (s.apps, s.win) = (Phase::Known, Phase::Known);
        s.win_list = vec![win("Security Intelligence Update (KB2267602)"), win("2026-12 Cumulative Update for Windows 11 (KB5079999)"), win("2026-12 .NET Framework Update (KB5078888)")];
        s.win_step = Some(Work { text: "Downloading (2 of 3)".into(), part: Some(windows_update::overall(1, 3, false, 430)), can_pause: true });
        s.win_steps = vec![(s.win_list[0].title.clone(), Step::Done { restart: false }), (s.win_list[1].title.clone(), w(430, 612 << 20))];
        s.app_list = vec![app("Example Browser", "131.0", "132.0"), app("Example Editor", "1.95", "1.96"), app("Example Player", "3.0.20", "3.0.21"), app("Example Tool", "7.4", "7.5")];
        s.steps = vec![
            ("Example Browser".into(), Step::Done { restart: false }),
            ("Example Editor".into(), w(640, 98 << 20)),
            ("Example Player".into(), Step::Paused(Some(250))),
        ];
    });
}

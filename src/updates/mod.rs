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

/// What happens to one app right now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    Working(String),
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
    /// Line of the running Windows installation; None = none is running.
    pub win_step: Option<String>,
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

impl State {
    pub fn step(&self, id: &str) -> Option<&Step> {
        self.steps.iter().find(|(i, _)| i == id).map(|(_, s)| s)
    }

    pub fn set_step(&mut self, id: &str, s: Step) {
        match self.steps.iter_mut().find(|(i, _)| i == id) {
            Some(e) => e.1 = s,
            None => self.steps.push((id.to_string(), s)),
        }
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
        Phase::Known => match s.open_ids().len() {
            0 if s.busy() => "Updating…".into(),
            0 => "Your apps are up to date".into(),
            1 => "1 app can be updated".into(),
            n => format!("{n} apps can be updated"),
        },
    }
}

/// Text next to one app: progress, result, or the versions.
pub fn app_text(s: &State, a: &AppUpdate) -> String {
    match s.step(&a.id) {
        Some(Step::Working(t)) => t.clone(),
        Some(Step::Done { restart: true }) => "Updated. Restart the PC to finish.".into(),
        Some(Step::Done { restart: false }) => format!("Updated to {}", a.to),
        Some(Step::Failed(e)) => e.clone(),
        None if a.to.is_empty() => format!("{} is installed, a newer version is available", a.from),
        None => format!("{} \u{2192} {}{}", a.from, a.to, if a.store { ", from the Microsoft Store" } else { "" }),
    }
}

/// Text next to "Windows Update". `restart` = an installed update waits for a restart.
pub fn win_text(s: &State, restart: bool) -> String {
    if let Some(t) = &s.win_step {
        return t.clone();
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
        ids.iter().for_each(|i| s.set_step(i, Step::Working("Waiting…".into())));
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
        let say = |id: &str, t: String| {
            let new = with(|s| {
                let st = Step::Working(t);
                let new = s.step(id) != Some(&st) && matches!(s.step(id), Some(Step::Working(_)));
                if new {
                    s.set_step(id, st);
                }
                new
            });
            if new {
                tell();
            }
        };
        apps::upgrade(&ids, say, |id, out| {
            if let Err(e) = &out {
                crate::log::log(&format!("app update: {id}: {e}"));
            }
            with(|s| {
                s.set_step(
                    id,
                    match out {
                        Ok(restart) => Step::Done { restart },
                        Err(e) => Step::Failed(e),
                    },
                )
            });
            tell();
        });
    });
}

/// Ask Windows Update.
pub fn check_windows() {
    let go = with(|s| {
        let go = s.win != Phase::Checking && s.win_step.is_none();
        if go {
            s.win = Phase::Checking;
            s.win_list.clear();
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
        }
        go
    });
    if !go {
        return;
    }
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
            let last = s.win_step.take();
            s.win_result = end.or(last);
            s.win = Phase::Idle;
            s.win_list.clear();
        });
    });
}

/// A progress line arrived from the installing copy.
pub fn on_progress(text: String) {
    with(|s| {
        if s.win_step.is_some() {
            s.win_step = Some(text);
        }
    });
}

/// The installing copy itself: `aethersettings.exe --install-windows-updates <window>`.
pub fn run_install(window: isize) -> i32 {
    use windows::Win32::System::Power::{SetThreadExecutionState, ES_CONTINUOUS, ES_SYSTEM_REQUIRED};
    use windows::Win32::System::Threading::CreateMutexW;
    let say = |t: String| {
        let h = HWND(window as *mut _);
        let u: Vec<u16> = t.encode_utf16().collect();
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
            say("Another installation is running. Try again when it is done.".into());
            return 1;
        }
        SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED);
        let r = windows_update::install(say);
        SetThreadExecutionState(ES_CONTINUOUS);
        say(installed_text(&r));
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

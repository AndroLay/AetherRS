//! Updates of Windows and of installed programs, for Settings > Updates and the daily reminder of the shell.
//! All work happens on worker threads; the window reads `with` and is told by a message when something changed.

pub mod apps;
pub mod bundle;
pub mod fetch;
pub mod installed;
pub mod pending;
pub mod windows_update;
#[rustfmt::skip]
#[allow(clippy::all)]
mod winget_api;

use apps::AppUpdate;
use fetch::Stop;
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
/// WM_COPYDATA id of an elevated app-update status line from `--install-app-updates`.
pub const COPY_APP_PROGRESS: usize = 0x4155_5045;
/// Command line of that copy; followed by the window to report to.
pub const ARG_INSTALL: &str = "--install-windows-updates";
/// Elevated helper command line for per-machine / admin-required app updates:
/// `--install-app-updates <hwnd> <id> <winget|msstore> [scope]`
pub const ARG_INSTALL_APP: &str = "--install-app-updates";

/// Outcome of launching a single elevated child process via UAC (`ShellExecuteExW` with `"runas"`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ElevatedResult {
    /// The elevated child ran and exited with this Win32 exit code.
    Exited(u32),
    /// The user declined the Windows UAC prompt (`ERROR_CANCELLED`).
    Cancelled,
    /// Launching the elevated process failed with this Win32/HRESULT error code.
    LaunchFailed(u32),
}

/// Returns true when the current process already runs with an elevated administrator token.
pub fn is_elevated() -> bool {
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    let mut tok = HANDLE::default();
    // SAFETY: queries our own process token and closes it before returning.
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut tok).is_err() {
            return false;
        }
        let mut elev = TOKEN_ELEVATION::default();
        let mut out_len = 0u32;
        let ok = GetTokenInformation(
            tok,
            TokenElevation,
            Some((&raw mut elev).cast()),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut out_len,
        )
        .is_ok();
        let _ = CloseHandle(tok);
        ok && elev.TokenIsElevated != 0
    }
}

/// Launch `exe` once with Windows UAC (`runas`), preserving working directory and arguments, waiting for
/// completion, and capturing the real child exit code. Never retries on cancellation or failure.
pub fn run_elevated(
    owner: HWND,
    exe: &std::path::Path,
    args: &str,
    work_dir: &std::path::Path,
    show: i32,
) -> ElevatedResult {
    use crate::wide::{pcw, to_wide_z};
    use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_CANCELLED};
    use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject, INFINITE};
    use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
    let file = to_wide_z(&exe.to_string_lossy());
    let params = to_wide_z(args);
    let dir = to_wide_z(&work_dir.to_string_lossy());
    let verb = to_wide_z("runas");
    let hwnd = if !owner.0.is_null() && unsafe { IsWindow(Some(owner)) }.as_bool() {
        owner
    } else {
        HWND::default()
    };
    let mut si = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        hwnd,
        lpVerb: pcw(&verb),
        lpFile: pcw(&file),
        lpParameters: pcw(&params),
        lpDirectory: if work_dir.as_os_str().is_empty() { windows::core::PCWSTR::null() } else { pcw(&dir) },
        nShow: show,
        ..Default::default()
    };
    // SAFETY: all wide buffers live across `ShellExecuteExW`; `si.hProcess` is waited on and closed once.
    unsafe {
        match ShellExecuteExW(&mut si) {
            Ok(()) if !si.hProcess.is_invalid() => {
                WaitForSingleObject(si.hProcess, INFINITE);
                let mut code = 1u32;
                let got = GetExitCodeProcess(si.hProcess, &mut code).is_ok();
                let _ = CloseHandle(si.hProcess);
                if got { ElevatedResult::Exited(code) } else { ElevatedResult::LaunchFailed(GetLastError().0) }
            }
            Ok(()) => ElevatedResult::LaunchFailed(0),
            Err(_) if GetLastError() == ERROR_CANCELLED => ElevatedResult::Cancelled,
            Err(e) => ElevatedResult::LaunchFailed(e.code().0 as u32),
        }
    }
}

/// Build the sanitized command line for `--install-app-updates`. Returns `None` if `id` is not a safe package id.
pub fn format_elevated_app_args(window: isize, id: &str, store: bool, scope: &str) -> Option<String> {
    if !fetch::plain(id) {
        return None;
    }
    let src = if store { "msstore" } else { "winget" };
    let sc = match scope {
        "machine" | "user" => scope,
        _ => "any",
    };
    Some(format!("{ARG_INSTALL_APP} {window} {id} {src} {sc}"))
}

/// Last result message reported by an elevated `--install-app-updates` child (keyed by package id).
static ELEVATED_APP_OUT: Mutex<Vec<(String, apps::Outcome)>> = Mutex::new(Vec::new());

/// Run one app upgrade inside a single UAC-elevated helper (`aethersettings.exe --install-app-updates ...`).
/// Called only when the non-elevated attempt explicitly failed due to missing administrator privileges.
pub(crate) fn run_elevated_app_upgrade(a: &AppUpdate) -> apps::Outcome {
    let raw = WINDOW.load(Ordering::SeqCst);
    let Some(args) = format_elevated_app_args(raw, &a.id, a.store, &a.scope) else {
        return Err("Invalid package identifier for elevated update.".into());
    };
    let exe = std::env::current_exe().unwrap_or_default();
    let work_dir = exe.parent().map(std::path::Path::to_path_buf).unwrap_or_else(crate::log::exe_dir);
    ELEVATED_APP_OUT.lock().unwrap_or_else(|e| e.into_inner()).retain(|(k, _)| k != &a.id);
    match run_elevated(HWND(raw as *mut _), &exe, &args, &work_dir, 0) {
        ElevatedResult::Cancelled => Err("Cancelled: administrator permission was not given".into()),
        ElevatedResult::LaunchFailed(err) => {
            Err(format!("Couldn't request administrator permission (0x{err:08X})"))
        }
        ElevatedResult::Exited(code) => {
            let reported = {
                let mut g = ELEVATED_APP_OUT.lock().unwrap_or_else(|e| e.into_inner());
                g.iter().position(|(k, _)| k == &a.id).map(|i| g.remove(i).1)
            };
            match reported {
                Some(Ok(end)) if code == 0 || code == 3010 => Ok(end),
                Some(Err(msg)) => Err(msg),
                _ => apps::winget_exit_outcome(code),
            }
        }
    }
}

/// Handle a `WM_COPYDATA` (`COPY_APP_PROGRESS`) status line from `--install-app-updates`.
pub fn on_app_progress(line: &str) {
    let mut parts = line.splitn(3, SEP);
    let id = parts.next().unwrap_or("");
    let kind = parts.next().unwrap_or("");
    let text = parts.next().unwrap_or("");
    if id.is_empty() {
        return;
    }
    match kind {
        "w" => {
            with(|s| {
                s.set_step(id, Step::Working(Work { text: text.to_string(), part: None, can_pause: false }));
            });
        }
        "d" => {
            let restart = text == "1";
            let mut g = ELEVATED_APP_OUT.lock().unwrap_or_else(|e| e.into_inner());
            g.retain(|(k, _)| k != id);
            g.push((id.to_string(), Ok(apps::End::Done { restart })));
        }
        "c" => {
            let mut g = ELEVATED_APP_OUT.lock().unwrap_or_else(|e| e.into_inner());
            g.retain(|(k, _)| k != id);
            g.push((id.to_string(), Err("Cancelled".into())));
        }
        "f" => {
            let mut g = ELEVATED_APP_OUT.lock().unwrap_or_else(|e| e.into_inner());
            g.retain(|(k, _)| k != id);
            g.push((id.to_string(), Err(text.to_string())));
        }
        _ => {}
    }
}

/// Elevated helper entry point: `aethersettings.exe --install-app-updates <hwnd> <id> <winget|msstore> [scope]`.
pub fn run_install_app(args: &[String]) -> i32 {
    let window: isize = args.first().and_then(|s| s.parse().ok()).unwrap_or(0);
    let Some(id) = args.get(1).map(String::as_str).filter(|id| fetch::plain(id)) else {
        return 87; // ERROR_INVALID_PARAMETER
    };
    let store = args.get(2).is_some_and(|s| s == "msstore");
    let scope = args.get(3).map(String::as_str).unwrap_or("any");
    let send = |kind: &str, text: &str| {
        if window == 0 {
            return;
        }
        let h = HWND(window as *mut _);
        let payload = format!("{id}{SEP}{kind}{SEP}{text}");
        let u: Vec<u16> = payload.encode_utf16().collect();
        let cds = COPYDATASTRUCT {
            dwData: COPY_APP_PROGRESS,
            cbData: (u.len() * 2) as u32,
            lpData: u.as_ptr() as _,
        };
        // SAFETY: `u` and `cds` live for `SendMessageW`; closed parent is ignored safely.
        unsafe {
            if IsWindow(Some(h)).as_bool() {
                SendMessageW(h, WM_COPYDATA, None, Some(LPARAM(&cds as *const _ as isize)));
            }
        }
    };
    send("w", "Installing with administrator rights\u{2026}");
    let outcome = apps::upgrade_elevated_direct(id, store, scope, &|msg| send("w", msg));
    match outcome {
        Ok(apps::End::Done { restart }) => {
            send("d", if restart { "1" } else { "0" });
            crate::log::log(&format!("app update (elevated): {id} succeeded (restart={restart})"));
            if restart { 3010 } else { 0 }
        }
        Ok(apps::End::Stopped(_)) => {
            send("c", "Cancelled");
            crate::log::log(&format!("app update (elevated): {id} cancelled"));
            1223
        }
        Err(e) => {
            send("f", &e);
            crate::log::log(&format!("app update (elevated): {id} failed: {e}"));
            1
        }
    }
}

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
    pub win_history: Vec<windows_update::WinUpdateHistory>,
    pub win_history_loaded: bool,
    pub win_history_loading: bool,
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
            self.leave(id);
            self.active.push(id.to_string());
        }
        go
    }

    fn leave(&mut self, id: &str) {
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

    pub fn finish(&mut self, id: &str, out: &apps::Outcome) {
        let at = self.step(id).and_then(|s| if let Step::Working(w) = s { w.part } else { None });
        self.leave(id);
        self.closable.retain(|c| c != id);
        match out {
            Ok(apps::End::Done { restart }) => self.set_step(id, Step::Done { restart: *restart }),
            Ok(apps::End::Stopped(Stop::Pause)) => self.set_step(id, Step::Paused(at)),
            // As if nothing had happened: it can be updated another time.
            Ok(apps::End::Stopped(Stop::Cancel)) => self.steps.retain(|s| s.0 != id),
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

/// "Downloading, 43% of 280 MB at 8.5 MB/s". `speed` in bytes per second, 0 = not known yet.
pub fn speed_text(part: u16, size: u64, speed: f64) -> String {
    if size == 0 || speed < 1.0 {
        return download_text(part, size);
    }
    let of = |b: f64| match b {
        b if b < 1_048_576.0 => format!("{:.0} KB", b / 1024.0),
        b if b < 10_485_760.0 => format!("{:.1} MB", b / 1_048_576.0),
        b if b < 1_048_576_000.0 => format!("{:.0} MB", b / 1_048_576.0),
        b => format!("{:.1} GB", b / 1_073_741_824.0),
    };
    format!("Downloading, {}% of {} at {}/s", percent(part), of(size as f64), of(speed))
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
                    // What was paused before, also when Settings was closed since then, can go on.
                    s.steps = v.iter().filter_map(|a| Some((a.id.clone(), Step::Paused(Some(fetch::held(&a.id, &a.to)?))))).collect();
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
    let list = with(|s| {
        let open = s.open_ids();
        let list: Vec<AppUpdate> = s.app_list.iter().filter(|a| ids.contains(&a.id) && open.contains(&a.id)).cloned().collect();
        for a in &list {
            let part = match s.step(&a.id) {
                Some(Step::Paused(p)) => *p,
                _ => None,
            };
            s.set_step(&a.id, Step::Working(Work { can_pause: true, part, ..Work::from("Waiting…") }));
        }
        list
    });
    if list.is_empty() {
        return;
    }
    tell();
    worker("app-update", move || {
        let say = |id: &str, w: Work| {
            if with(|s| s.progress(id, w)) {
                tell();
            }
        };
        let end = |id: &str, out: apps::Outcome| {
            let mut running = false;
            if let Err(e) = &out {
                crate::log::log(&format!("app update: {id}: {e}"));
                if let Some(app) = list.iter().find(|a| a.id == id) {
                    running = !apps::find_running_pids(app).is_empty();
                }
            }
            with(|s| {
                s.finish(id, &out);
                if running && !s.closable.iter().any(|c| c == id) {
                    s.closable.push(id.to_string());
                }
            });
            tell();
        };
        let waits = |id: &str| {
            let go = with(|s| s.waits(id));
            tell();
            go
        };
        apps::upgrade(&list, &apps::Hooks { begin: &|id| with(|s| s.begin(id)), wish: &|id| with(|s| s.wish(id)), waits: &waits, say, end: &end });
    });
}

/// Ask a failed app to close gracefully (WM_CLOSE, never force-killing unsaved work) and retry its update.
pub fn close_and_retry(id: String) {
    let app = with(|s| {
        let a = s.app_list.iter().find(|a| a.id == id).cloned()?;
        s.closable.retain(|c| c != &id);
        s.set_step(&id, Step::Working(Work::from("Closing the app\u{2026}")));
        Some(a)
    });
    let Some(app) = app else { return };
    tell();
    worker("app-close-retry", move || {
        if apps::close_gracefully(&app) {
            with(|s| s.steps.retain(|(i, _)| i != &app.id));
            update_apps(vec![app.id]);
        } else {
            with(|s| {
                s.set_step(
                    &app.id,
                    Step::Failed("Close the app yourself (save your work first), then try again.".into()),
                );
                if !s.closable.iter().any(|c| c == &app.id) {
                    s.closable.push(app.id.clone());
                }
            });
        }
    });
}

/// Pause these apps. `update_apps` lets them go on.
pub fn pause_apps(ids: &[String]) {
    with(|s| ids.iter().for_each(|i| s.stop(i, Stop::Pause)));
    tell();
}

/// Cancel these apps: nothing of their download stays.
pub fn cancel_apps(ids: &[String]) {
    let gone: Vec<AppUpdate> = with(|s| {
        ids.iter().for_each(|i| s.stop(i, Stop::Cancel));
        // Those in work clean up themselves when they have stopped.
        s.app_list.iter().filter(|a| ids.contains(&a.id) && s.step(&a.id).is_none()).cloned().collect()
    });
    tell();
    for a in gone {
        fetch::forget(&a.id, &a.to);
    }
}

/// Load recent Windows Update history once on a background thread (read-only, no UAC).
pub fn load_history() {
    let go = with(|s| {
        let go = !s.win_history_loaded && !s.win_history_loading;
        if go {
            s.win_history_loading = true;
        }
        go
    });
    if go {
        worker("windows-update-history", || {
            let list = windows_update::history(50).unwrap_or_default();
            with(|s| {
                s.win_history = list;
                s.win_history_loaded = true;
                s.win_history_loading = false;
            });
            tell();
        });
    }
}

/// Force-reload Windows Update history on a background thread.
pub fn refresh_history() {
    let go = with(|s| {
        if s.win_history_loading {
            false
        } else {
            s.win_history_loading = true;
            s.win_history_loaded = false;
            true
        }
    });
    if go {
        tell();
        worker("windows-update-history", || {
            let list = windows_update::history(50).unwrap_or_default();
            with(|s| {
                s.win_history = list;
                s.win_history_loaded = true;
                s.win_history_loading = false;
            });
            tell();
        });
    }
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
            let hist = windows_update::history(15).ok();
            with(|s| {
                if let Some(h) = hist {
                    s.win_history = h;
                    s.win_history_loaded = true;
                    s.win_history_loading = false;
                }
                match r {
                    Ok(v) => {
                        s.win_list = v;
                        s.win = Phase::Known;
                    }
                    Err(e) => s.win = Phase::Failed(e),
                }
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
    let go = with(|s| {
        let go = s.win_step.is_none();
        if go {
            s.win_step = Some("Waiting for administrator permission\u{2026}".into());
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
        let work_dir = exe.parent().map(std::path::Path::to_path_buf).unwrap_or_else(crate::log::exe_dir);
        let end = match run_elevated(HWND(raw as *mut _), &exe, &format!("{ARG_INSTALL} {raw}"), &work_dir, 0) {
            ElevatedResult::Exited(0) => None,
            ElevatedResult::Exited(code) => Some((false, format!("Installation exited with error {code}"))),
            ElevatedResult::Cancelled => Some((true, "Not installed: permission was not given".to_string())),
            ElevatedResult::LaunchFailed(e) => Some((true, format!("Couldn't start the installation (0x{e:08X})"))),
        };
        with(|s| {
            // The last line of the installing copy is its result; never report success if exit code was non-zero.
            let last = s.win_step.take().map(|w| w.text);
            s.win_result = match end {
                Some((true, msg)) => Some(msg),
                Some((false, fallback)) => last.filter(|t| !t.starts_with("Waiting for") && !t.starts_with("Installing")).or(Some(fallback)),
                None => last,
            };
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

/// Runs one daily app-update check and returns the notification `(title, text)` when new updates are found.
pub fn check_reminder_once() -> Option<(String, String)> {
    use crate::reg::{get_string, set_string, OUR_KEY};
    const LAST: &str = "LastAppUpdateCheck";
    const SHOWN: &str = "LastAppUpdateShown";
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let last = get_string(OUR_KEY, LAST).and_then(|s| s.trim().parse().ok()).unwrap_or(0);
    if !reminder_due(now, last) {
        return None;
    }
    set_string(OUR_KEY, LAST, &now.to_string());
    let list = apps::check().ok()?;
    let key = list.iter().map(|a| format!("{}={}", a.id, a.to)).collect::<Vec<_>>().join("|");
    if get_string(OUR_KEY, SHOWN).as_deref() == Some(key.as_str()) {
        return None;
    }
    set_string(OUR_KEY, SHOWN, &key);
    reminder_text(&list)
}

/// Once a day, tell about app updates through `show(title, text)`. `on()` = the setting. Nothing is shown twice for
/// the same updates. The package manager is only loaded for the check.
pub fn start_reminder(on: impl Fn() -> bool + Send + 'static, show: impl Fn(String, String) + Send + 'static) {
    let _ = std::thread::Builder::new().name("app-reminder".into()).stack_size(256 * 1024).spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(5 * 60));
        loop {
            if on() {
                if let Some((title, text)) = check_reminder_once() {
                    show(title, text);
                }
            }
            std::thread::sleep(std::time::Duration::from_secs(3600));
        }
    });
}

/// Made-up updates in every state, to look at the page (debug builds: `aethersettings.exe --page=updates --demo-updates`).
#[cfg(debug_assertions)]
pub fn demo() {
    let w = |part: u16, size: u64| Step::Working(Work { text: speed_text(part, size, 8.5e6), part: Some(part), can_pause: true });
    let app = |id: &str, from: &str, to: &str| AppUpdate { id: id.into(), name: id.into(), from: from.into(), to: to.into(), store: false, scope: String::new() };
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

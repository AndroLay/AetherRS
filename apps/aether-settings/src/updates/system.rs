//! Updates of Windows: looking, installing with administrator rights in a copy of this program, pausing. `windows_update` does the work.

use std::sync::atomic::{AtomicIsize, Ordering};

use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::UI::WindowsAndMessaging::{IsWindow, SendMessageW, WM_COPYDATA};

use aether_core::proc::{ElevatedResult, run_elevated};
use crate::updates::windows_update;
use crate::updates::kinds::{Phase, Work};
use crate::updates::state::{put, tell, with, worker};
use crate::updates::texts::installed_text;
use crate::updates::windows_update::Report;

/// WM_COPYDATA id of a progress line from the installing copy (administrator rights).
pub const COPY_PROGRESS: usize = 0x4155_5044;
/// Command line of that copy; followed by the window to report to.
pub const ARG_INSTALL: &str = "--install-windows-updates";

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

//! Windows apps that OTHER programs open while Explorer is not running: a browser opening the Store, an installer or
//! a Windows Update notification opening Settings, "Windows Security" from a tray icon.
//!
//! Without Explorer such a launch hangs for 45 s and then fails (0x80040900): Windows starts the app's process, which
//! waits for the immersive shell. When that shell appears in time, the very same launch succeeds. So this watch looks
//! for new app processes and starts the hidden Explorer (uwp_host.rs) for them.
//!
//! There is no event for it (the waiting app has no window yet), so the list of process ids is read about twice a
//! second. That takes 0.04 ms; a process is only opened once, when it is new.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::log::log;
use crate::wide::from_wide;
use windows::core::PWSTR;
use windows::Win32::Foundation::{CloseHandle, ERROR_SUCCESS};
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::System::ProcessStatus::EnumProcesses;
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::System::Threading::{
    GetCurrentProcessId, GetPriorityClass, GetProcessInformation, IsImmersiveProcess, OpenProcess,
    ProcessPowerThrottling, QueryFullProcessImageNameW, BELOW_NORMAL_PRIORITY_CLASS, IDLE_PRIORITY_CLASS,
    PROCESS_NAME_WIN32, PROCESS_POWER_THROTTLING_CURRENT_VERSION, PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
    PROCESS_POWER_THROTTLING_STATE, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};

const EVERY: Duration = Duration::from_millis(650);
/// Nobody at the PC: launches from elsewhere (a phone, a schedule) are rare.
const EVERY_IDLE: Duration = Duration::from_millis(4_000);
/// Relaxed polling cadence while running on laptop battery / Windows Battery Saver.
const EVERY_BATTERY: Duration = Duration::from_millis(1_800);
const EVERY_BATTERY_IDLE: Duration = Duration::from_millis(8_000);
const IDLE_AFTER_MS: u32 = 120_000;
/// An app that was helped twice in this time and never showed a window (a background task) is left alone.
const QUIET: Duration = Duration::from_secs(10 * 60);
/// A process is looked at again until it is this old. Windows marks it as an app only some 40 ms after it exists, so a
/// single look at the wrong moment missed about one launch in twelve.
const YOUNG: Duration = Duration::from_millis(2_500);

static STARTED: AtomicBool = AtomicBool::new(false);
static POWER_SAVER: AtomicBool = AtomicBool::new(false);

/// Toggle relaxed battery-aware polling interval from the shell's power status handler.
pub fn set_power_saver(on: bool) {
    POWER_SAVER.store(on, Ordering::Relaxed);
}

/// Parts of Windows' own shell and helpers without a window of their own; none of them is an app someone opens.
const NOT_APPS: &[&str] = &[
    "runtimebroker.exe", "backgroundtaskhost.exe", "applicationframehost.exe", "castsrv.exe", "dllhost.exe",
    "shellhost.exe", "shellexperiencehost.exe", "startmenuexperiencehost.exe", "searchhost.exe", "searchapp.exe",
    "textinputhost.exe", "lockapp.exe", "logonui.exe", "crossdeviceresume.exe", "appactions.exe", "widgets.exe",
    "widgetservice.exe", "smartscreen.exe", "useroobebroker.exe", "credentialenrollmentmanager.exe",
    "sihost.exe", "systemsettingsbroker.exe", "gamebarftserver.exe", "softlandingtask.exe", "aicontext.exe",
];

/// Is this process an app that needs Explorer to show itself? `exe` = file name, `aumid` = its app id.
pub fn needs_explorer(exe: &str, aumid: &str, immersive: bool) -> bool {
    immersive && !aumid.is_empty() && !NOT_APPS.iter().any(|n| exe.eq_ignore_ascii_case(n))
}

/// True when Windows started this UWP process throttled or at below-normal priority (PLM background task /
/// PushNotification-Platform wake-up / prelaunch) rather than as an interactive foreground app launch.
fn is_background_activation(h: windows::Win32::Foundation::HANDLE) -> bool {
    // SAFETY: `h` has PROCESS_QUERY_LIMITED_INFORMATION.
    let prio = unsafe { GetPriorityClass(h) };
    if prio == IDLE_PRIORITY_CLASS.0 || prio == BELOW_NORMAL_PRIORITY_CLASS.0 {
        return true;
    }
    let mut throttle = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: 0,
        StateMask: 0,
    };
    // SAFETY: `throttle` is properly sized and initialized with `Version`.
    let ok = unsafe {
        GetProcessInformation(
            h,
            ProcessPowerThrottling,
            std::ptr::from_mut(&mut throttle).cast(),
            std::mem::size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
        )
    };
    ok.is_ok()
        && (throttle.ControlMask & PROCESS_POWER_THROTTLING_EXECUTION_SPEED) != 0
        && (throttle.StateMask & PROCESS_POWER_THROTTLING_EXECUTION_SPEED) != 0
}

/// File name and app id of a process, when it is an immersive app of this session.
fn look(pid: u32, session: u32) -> Option<(String, String, bool)> {
    let mut s = 0u32;
    // SAFETY: output buffers are ours; the handle is closed.
    unsafe {
        if ProcessIdToSessionId(pid, &mut s).is_err() || s != session {
            return None;
        }
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let immersive = IsImmersiveProcess(h).is_ok();
        let mut found = None;
        if immersive {
            let mut id = [0u16; 512];
            let mut n = id.len() as u32;
            let aumid = if GetApplicationUserModelId(h, &mut n, Some(PWSTR(id.as_mut_ptr()))) == ERROR_SUCCESS {
                from_wide(&id)
            } else {
                String::new()
            };
            let mut path = [0u16; 520];
            let mut m = path.len() as u32;
            if QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(path.as_mut_ptr()), &mut m).is_ok() {
                let full = from_wide(&path);
                let exe = full.rsplit('\\').next().unwrap_or("").to_string();
                if needs_explorer(&exe, &aumid, immersive) {
                    let bg = is_background_activation(h);
                    found = Some((exe, aumid, bg));
                }
            }
        }
        let _ = CloseHandle(h);
        found
    }
}

/// Processes seen lately: which ones deserve a look now?
#[derive(Default)]
pub struct Young {
    /// Process id -> when it was first seen; None = settled, no more looks.
    seen: HashMap<u32, Option<Instant>>,
}

impl Young {
    /// Everything that runs already is none of our business.
    pub fn settled(pids: &[u32]) -> Young {
        Young { seen: pids.iter().map(|&p| (p, None)).collect() }
    }

    /// Take over the current list; returns the processes to look at.
    pub fn update(&mut self, pids: &[u32], now: Instant) -> Vec<u32> {
        let old = std::mem::take(&mut self.seen);
        let mut look = Vec::new();
        for &p in pids {
            let first = match old.get(&p) {
                None => Some(now),
                Some(Some(t)) if now.saturating_duration_since(*t) < YOUNG => Some(*t),
                Some(_) => None,
            };
            if first.is_some() {
                look.push(p);
            }
            self.seen.insert(p, first);
        }
        look
    }

    /// This one has been dealt with.
    pub fn done(&mut self, pid: u32) {
        self.seen.insert(pid, None);
    }
}

/// Leave an app alone? `helped` = times it was helped within `QUIET`, `had_window` = the last time showed a window.
pub fn give_up(helped: usize, had_window: bool) -> bool {
    helped >= 2 && !had_window
}

/// Did somebody ask for this app? Windows starts some of them by itself (Settings about every 75 minutes) and never shows
/// a window; a hidden Explorer for a minute would be for nothing. `pressed` = how long ago a mouse button or Enter was
/// pressed, `unseen` = sessions in a row in which this app showed no window, `game` = a window fills the screen.
pub fn asked_for(pressed: Option<Duration>, unseen: usize, game: bool) -> bool {
    // A slow installer can take some seconds to open its page. An app that came to nothing before has to be quicker.
    let within = Duration::from_millis(if unseen == 0 { 8_000 } else { 2_500 });
    !game && pressed.is_some_and(|p| p <= within)
}

/// Was a mouse button or Enter pressed since the last look? (Space is tracked separately so normal typing does
/// not trick background `SystemSettings.exe` wake-ups into starting the hidden Explorer.)
fn input_now() -> (bool, bool) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON, VK_RETURN, VK_SPACE};
    // Both bits: down right now, or pressed in between.
    // SAFETY: plain question.
    let click = [VK_LBUTTON, VK_RBUTTON, VK_RETURN]
        .iter()
        .fold(false, |any, k| (unsafe { GetAsyncKeyState(k.0 as i32) } != 0) || any);
    let space = unsafe { GetAsyncKeyState(VK_SPACE.0 as i32) } != 0;
    (click, click || space)
}

/// The app behind a process that needs Explorer to show itself: (file name, app id).
pub fn app_of(pid: u32) -> Option<(String, String)> {
    let mut session = 0u32;
    // SAFETY: only reads our own session.
    unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &mut session) }.ok()?;
    look(pid, session).map(|(exe, aumid, _)| (exe, aumid))
}

fn pids(buf: &mut Vec<u32>) -> usize {
    loop {
        let mut used = 0u32;
        // SAFETY: buf has the stated size.
        if unsafe { EnumProcesses(buf.as_mut_ptr(), (buf.len() * 4) as u32, &mut used) }.is_err() {
            return 0;
        }
        let n = used as usize / 4;
        if n < buf.len() {
            return n;
        }
        let more = buf.len() * 2;
        buf.resize(more, 0);
    }
}

fn idle_ms() -> u32 {
    let mut li = LASTINPUTINFO { cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    // SAFETY: li is ours.
    unsafe {
        if GetLastInputInfo(&mut li).as_bool() { GetTickCount().wrapping_sub(li.dwTime) } else { 0 }
    }
}

/// Start watching (full shell mode only; called once the shell is up).
pub fn start() {
    if STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    let _ = std::thread::Builder::new().name("w12-appwatch".into()).stack_size(256 * 1024).spawn(run);
}

fn run() {
    let mut session = 0u32;
    // SAFETY: only reads our own session.
    unsafe {
        let _ = ProcessIdToSessionId(GetCurrentProcessId(), &mut session);
    }
    let mut buf = vec![0u32; 1024];
    let mut helped: Vec<(String, Instant)> = Vec::new();
    let n = pids(&mut buf);
    let mut young = Young::settled(&buf[..n]);
    let mut clicked: Option<Instant> = None;
    let mut pressed: Option<Instant> = None;
    // App -> sessions in a row without a window, and the app the last session was for.
    let mut unseen: HashMap<String, usize> = HashMap::new();
    let mut last: Option<String> = None;
    loop {
        let is_idle = idle_ms() > IDLE_AFTER_MS;
        let delay = if POWER_SAVER.load(Ordering::Relaxed) {
            if is_idle { EVERY_BATTERY_IDLE } else { EVERY_BATTERY }
        } else if is_idle {
            EVERY_IDLE
        } else {
            EVERY
        };
        std::thread::sleep(delay);
        let (click, any) = input_now();
        if click {
            clicked = Some(Instant::now());
        }
        if any {
            pressed = Some(Instant::now());
        }
        let n = pids(&mut buf);
        if n == 0 {
            continue;
        }
        // Kept up to date while Explorer runs too: an app started just before it leaves still gets help.
        let look_at = young.update(&buf[..n], Instant::now());
        if super::uwp_host::uwp_host_explorer_up() {
            continue;
        }
        for pid in look_at {
            let Some((exe, aumid, is_bg)) = look(pid, session) else { continue };
            young.done(pid);
            if let Some(app) = last.take() {
                let n = unseen.entry(app).or_default();
                *n = if super::uwp_host::uwp_host_last_had_window() { 0 } else { *n + 1 };
            }
            let is_settings = exe.eq_ignore_ascii_case("systemsettings.exe");
            // Windows starts Settings in the background every 1-2 hours (PushNotification-Platform / PLM EcoQoS)
            // without any visible window: skip background-throttled launches directly so Explorer never flashes up.
            if is_settings && is_bg {
                log(&format!("app watch: {exe} started as a Windows background task (throttled); left alone"));
                continue;
            }
            let before = unseen.get(&exe).copied().unwrap_or(0).max(usize::from(is_settings));
            let trigger = if is_settings { clicked } else { pressed };
            if !asked_for(trigger.map(|t| t.elapsed()), before, super::state::GAME_FS.load(Ordering::Relaxed)) {
                log(&format!("app watch: {exe} was started by Windows, not by somebody; left alone"));
                continue;
            }
            helped.retain(|(_, t)| t.elapsed() < QUIET);
            let times = helped.iter().filter(|(e, _)| *e == exe).count();
            if give_up(times, super::uwp_host::uwp_host_last_had_window()) {
                continue;
            }
            helped.push((exe.clone(), Instant::now()));
            last = Some(exe.clone());
            log(&format!("app watch: {exe} was opened by another program and waits for Explorer ({aumid})"));
            super::uwp_host::uwp_host_rescue();
        }
    }
}

//! Windows apps that OTHER programs open while Explorer is not running: a browser opening the Store, an installer or
//! a Windows Update notification opening Settings, "Windows Security" from a tray icon.
//!
//! Without Explorer such a launch hangs for 45 s and then fails (0x80040900): Windows starts the app's process, which
//! waits for the immersive shell. When that shell appears in time, the very same launch succeeds. So this watch looks
//! for new app processes and starts the hidden Explorer (uwp_host.rs) for them.
//!
//! There is no event for it (the waiting app has no window yet), so the list of process ids is read about twice a
//! second. That takes 0.04 ms; a process is only opened once, when it is new.

use std::collections::HashSet;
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
    GetCurrentProcessId, IsImmersiveProcess, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};

const EVERY: Duration = Duration::from_millis(450);
/// Nobody at the PC: launches from elsewhere (a phone, a schedule) are rare.
const EVERY_IDLE: Duration = Duration::from_millis(2_000);
const IDLE_AFTER_MS: u32 = 120_000;
/// An app that was helped but showed no window (a background task) is left alone this long.
const QUIET: Duration = Duration::from_secs(10 * 60);

static STARTED: AtomicBool = AtomicBool::new(false);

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

/// File name and app id of a process, when it is an immersive app of this session.
fn look(pid: u32, session: u32) -> Option<(String, String)> {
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
                    found = Some((exe, aumid));
                }
            }
        }
        let _ = CloseHandle(h);
        found
    }
}

/// The app behind a process that needs Explorer to show itself: (file name, app id).
pub fn app_of(pid: u32) -> Option<(String, String)> {
    let mut session = 0u32;
    // SAFETY: only reads our own session.
    unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &mut session) }.ok()?;
    look(pid, session)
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
    let mut known: HashSet<u32> = HashSet::new();
    let mut helped: Vec<(String, Instant)> = Vec::new();
    let n = pids(&mut buf);
    known.extend(&buf[..n]);
    loop {
        std::thread::sleep(if idle_ms() > IDLE_AFTER_MS { EVERY_IDLE } else { EVERY });
        let n = pids(&mut buf);
        if n == 0 {
            continue;
        }
        let up = super::uwp_host::uwp_host_explorer_up();
        for &pid in &buf[..n] {
            if known.contains(&pid) || up {
                continue;
            }
            let Some((exe, aumid)) = look(pid, session) else { continue };
            helped.retain(|(_, t)| t.elapsed() < QUIET);
            if helped.iter().any(|(e, _)| *e == exe) && !super::uwp_host::uwp_host_last_had_window() {
                continue;
            }
            helped.push((exe.clone(), Instant::now()));
            log(&format!("app watch: {exe} was opened by another program and waits for Explorer ({aumid})"));
            super::uwp_host::uwp_host_rescue();
        }
        known.clear();
        known.extend(&buf[..n]);
    }
}

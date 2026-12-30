//! Wallpaper programs beside Explorer, where AetherRS only draws the taskbar: which run, and where their picture is.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::GetShellWindow;
use aether_shell_rt::prelude::*;
use aether_shell_rt::session::{DESK_Z_DIRTY, FULLSCREEN, SHELL_MODE};
use aether_shell_rt::window_identity::window_class;
use super::choice::{choice, picture_first, ticks, windows_picture};
use super::host::{allowed, cover, log_desktop, nudge_wallpaper_apps, uncover};
use super::windows::{first_child, next_sibling, visible, wallapps_active, window_pid};

pub(super) const WALLPAPER_EXES: [&str; 7] =
    ["aetherwall.exe", "wallpaper32.exe", "wallpaper64.exe", "webwallpaper32.exe", "webwallpaper64.exe", "lively.exe", "livelywpf.exe"];

pub(super) fn wallpaper_pids() -> Vec<u32> {
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
    };
    let mut out = Vec::new();
    // SAFETY: the snapshot handle is closed below; the entry has its size set.
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return out };
        let mut pe = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(snap, &mut pe).is_ok();
        while more {
            let name = from_wide(&pe.szExeFile).to_ascii_lowercase();
            if WALLPAPER_EXES.contains(&name.as_str()) {
                out.push(pe.th32ProcessID);
            }
            more = Process32NextW(snap, &mut pe).is_ok();
        }
        let _ = CloseHandle(snap);
    }
    out
}

/// Does this window cover (nearly) a whole screen? Gives its place.
pub(super) fn covers_screen(h: HWND) -> Option<RECT> {
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, IntersectRect, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
    let mut rc = RECT::default();
    let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    let mut cut = RECT::default();
    // SAFETY: plain window and monitor queries into our own variables.
    unsafe {
        GetWindowRect(h, &mut rc).ok()?;
        if !GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut mi).as_bool() || !IntersectRect(&mut cut, &rc, &mi.rcMonitor).as_bool() {
            return None;
        }
    }
    let area = |r: &RECT| (r.right - r.left) as i64 * (r.bottom - r.top) as i64;
    (area(&cut) * 10 >= area(&mi.rcMonitor) * 7).then_some(rc)
}

/// The live wallpapers on Explorer's desktop. They are known by where they are, not by their name: any window of
/// another program that fills a screen inside Progman, a WorkerW in it (Windows 11 24H2 and later), or a top-level
/// WorkerW (before 24H2). Players such as mpv or a web view belong to programs with all kinds of names.
fn side_wallpapers(progman: HWND, explorer: u32) -> Vec<(HWND, RECT)> {
    fn inside(parent: HWND, explorer: u32, depth: u32, out: &mut Vec<(HWND, RECT)>) {
        let mut c = first_child(parent);
        while let Some(ch) = c {
            c = next_sibling(ch);
            let pid = window_pid(ch);
            if pid == 0 || pid == std::process::id() || !visible(ch.0 as isize) {
                continue;
            }
            if pid == explorer {
                if depth < 3 && window_class(ch) == "WorkerW" {
                    inside(ch, explorer, depth + 1, out);
                }
            } else if let Some(rc) = covers_screen(ch) {
                out.push((ch, rc));
            }
        }
    }
    let mut out = Vec::new();
    inside(progman, explorer, 0, &mut out);
    let mut after: Option<HWND> = None;
    for _ in 0..64 {
        // SAFETY: plain window query.
        let w = unsafe { FindWindowExW(None, after, w!("WorkerW"), PCWSTR::null()) }.unwrap_or_default();
        if w.0.is_null() {
            break;
        }
        after = Some(w);
        if window_pid(w) == explorer && visible(w.0 as isize) {
            inside(w, explorer, 1, &mut out);
        }
    }
    out
}

pub(super) fn program_path(pid: u32) -> Option<std::path::PathBuf> {
    use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};
    let (mut b, mut n) = ([0u16; 520], 520u32);
    // SAFETY: the handle is closed again; the buffer has the stated size.
    unsafe {
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let ok = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n).is_ok();
        let _ = CloseHandle(p);
        ok.then(|| std::path::PathBuf::from(from_wide(&b)))
    }
}

pub(super) fn program_name(pid: u32) -> String {
    program_path(pid).and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned())).unwrap_or_else(|| format!("pid {pid}"))
}

/// A live wallpaper is showing on Explorer's desktop.
static SIDE_LIVE: AtomicBool = AtomicBool::new(false);
static SIDE: Mutex<SideRescue> = Mutex::new(SideRescue::new());
/// Where live wallpapers are on the screen.
static LIVE_AT: Mutex<Vec<RECT>> = Mutex::new(Vec::new());
/// One log line per Explorer about a wallpaper that was not found.
static TOLD: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
static SIDE_NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub(super) fn side_live() -> bool {
    SIDE_LIVE.load(Ordering::Relaxed)
}

/// The next [`side_tick`] looks at once.
pub(super) fn side_soon() {
    SIDE_NEXT.store(0, Ordering::Relaxed);
}

pub(super) fn set_live_at(r: Vec<RECT>) -> bool {
    let mut at = LIVE_AT.lock().unwrap_or_else(|e| e.into_inner());
    let new = *at != r;
    *at = r;
    new
}

/// When to ask a wallpaper app to attach again. Pure state, one per Explorer instance.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SideRescue {
    explorer: u32,
    since_ms: u64,
    tries: u32,
    /// The wallpaper was seen on this Explorer's desktop: any later absence is the user's or the app's choice.
    seen: bool,
}

impl SideRescue {
    /// Only the first minute of an Explorer instance counts as a hand-over.
    pub const WINDOW_MS: u64 = 60_000;
    pub const MAX_TRIES: u32 = 4;

    pub const fn new() -> Self {
        SideRescue { explorer: 0, since_ms: 0, tries: 0, seen: false }
    }

    /// Still watching a fresh Explorer closely?
    pub fn pending(&self, now_ms: u64) -> bool {
        !self.seen && self.tries < Self::MAX_TRIES && now_ms.saturating_sub(self.since_ms) <= Self::WINDOW_MS
    }

    /// One look at the desktop. `app_running` is only asked while it matters. True = nudge the app now.
    pub fn step(&mut self, now_ms: u64, explorer: u32, live: bool, app_running: impl FnOnce() -> bool) -> bool {
        if explorer != self.explorer {
            *self = SideRescue { explorer, since_ms: now_ms, tries: 0, seen: false };
        }
        if live {
            self.seen = true;
            return false;
        }
        // 4 s, then every 8 s: the app needs time to load its scene after a nudge.
        let due = self.since_ms + 4_000 + self.tries as u64 * 8_000;
        if !self.pending(now_ms) || now_ms < due || !app_running() {
            return false;
        }
        self.tries += 1;
        true
    }
}

impl Default for SideRescue {
    fn default() -> Self {
        Self::new()
    }
}

/// Does a live wallpaper show where the window is that is being drawn? The one answer for taskbar, notch, panels and
/// widgets.
pub fn wallapps_live_here() -> bool {
    if !wallapps_active() {
        return false;
    }
    let at = LIVE_AT.lock().unwrap_or_else(|e| e.into_inner());
    let p = aether_shell_rt::mica::MICA_ORG.get();
    // A little inside the window: shadows reach over the edge of the screen.
    let (x, y) = (p.x + 48, p.y + 24);
    at.is_empty() || at.iter().any(|r| x >= r.left && x < r.right && y >= r.top && y < r.bottom)
}

/// Called every two seconds; looks each time while a hand-over is recent, otherwise every five seconds or so.
pub fn side_tick() {
    if choice().picture.is_none() {
        let p = windows_picture();
        choice().picture = Some(p);
    }
    if SHELL_MODE.get() || !allowed() {
        SIDE_LIVE.store(false, Ordering::Relaxed);
        return;
    }
    let now = ticks();
    if now < SIDE_NEXT.load(Ordering::Relaxed) {
        return;
    }
    // The shell window is Explorer's desktop; a window of the same class can belong to somebody else.
    // SAFETY: plain queries.
    let shell = unsafe { GetShellWindow() };
    let progman = if shell.0.is_null() { unsafe { FindWindowW(w!("Progman"), PCWSTR::null()) }.unwrap_or_default() } else { shell };
    let explorer = if progman.0.is_null() { 0 } else { window_pid(progman) };
    let found = if explorer != 0 { side_wallpapers(progman, explorer) } else { Vec::new() };
    let ids: Vec<isize> = found.iter().map(|f| f.0 .0 as isize).collect();
    let picture = picture_first(&ids);
    let mut shown: Vec<RECT> = Vec::new();
    for (app, rc) in &found {
        if !picture {
            uncover(progman, *app, explorer);
        } else if cover(progman, *app, explorer) {
            continue;
        }
        shown.push(*rc);
    }
    let live = !shown.is_empty();
    let there = !found.is_empty();
    let (nudge, pending) = {
        let mut s = SIDE.lock().unwrap_or_else(|e| e.into_inner());
        let ready = explorer != 0;
        let n = ready && s.step(now, explorer, there, || !FULLSCREEN.get() && !wallpaper_pids().is_empty());
        (n, !ready || s.pending(now))
    };
    SIDE_NEXT.store(now + if pending { 1_000 } else { 5_000 }, Ordering::Relaxed);
    if nudge {
        log("side by side: the live wallpaper did not come back after Explorer started; asked it to attach again");
        nudge_wallpaper_apps();
    }
    if !there && !pending && explorer != 0 && TOLD.swap(explorer, Ordering::Relaxed) != explorer && !wallpaper_pids().is_empty() {
        log_desktop(progman);
    }
    let moved = set_live_at(shown);
    let was = SIDE_LIVE.swap(live, Ordering::Relaxed);
    if was != live || (live && moved) {
        if live {
            for (app, rc) in &found {
                log(&format!(
                    "side by side: live wallpaper on Explorer's desktop: {} of {} at {},{} {}x{}",
                    window_class(*app), program_name(window_pid(*app)), rc.left, rc.top, rc.right - rc.left, rc.bottom - rc.top
                ));
            }
        } else {
            log("side by side: live wallpaper gone");
            let _ = crate::features::wallpaper::glass_picture::mica_reload_wallpaper_if_changed(true, true);
        }
        DESK_Z_DIRTY.set(true);
        crate::shell::hooks::invalidate_pills(true, true);
        crate::shell::notch::notch_invalidate();
    }
}

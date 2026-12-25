//! Live wallpaper (`aetherwall.exe`): a video or a calm scene behind the desktop icons. A program of its own, so the
//! taskbar never waits for it. It asks for a place on the desktop the way other wallpaper programs do (shell/wallapps.rs),
//! which works on Windows' own desktop as well. When it may move is in rest.rs.
//!
//! It runs as two processes. The guard (guard.rs) is small and always there: it knows when something may move, and holds
//! the last picture as a plain one while nothing does. The player (`--play`, here) has the graphics card and the video
//! decoder, which take a hundred megabytes and more; it ends as soon as nobody can see it.

pub mod fit;
pub mod gpu;
mod guard;
pub mod rest;

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use windows::core::{w, BOOL, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, HWND, LPARAM, LRESULT, POINT, RECT, WAIT_OBJECT_0, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, MapWindowPoints, MonitorFromWindow, HDC, HMONITOR, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Power::{
    GetSystemPowerStatus, RegisterPowerSettingNotification, UnregisterPowerSettingNotification,
    HPOWERNOTIFY, POWERBROADCAST_SETTING, SYSTEM_POWER_STATUS,
};
use windows::Win32::System::RemoteDesktop::{
    WTSRegisterSessionNotification, WTSUnRegisterSessionNotification, NOTIFY_FOR_THIS_SESSION,
};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::SystemServices::GUID_CONSOLE_DISPLAY_STATE;
use windows::Win32::System::Threading::{
    CreateMutexW, CreateWaitableTimerExW, GetCurrentProcess, SetPriorityClass, SetProcessInformation, SetWaitableTimer, ProcessPowerThrottling, BELOW_NORMAL_PRIORITY_CLASS,
    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, PROCESS_POWER_THROTTLING_CURRENT_VERSION, PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_STATE, TIMER_ALL_ACCESS,
};
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::log::log;
use crate::media::engine::{self, Engine, WM_MF_EVENT};
use gpu::{Gpu, Now, Surface};
use rest::{Area, Seen, Why};

const CLASS: PCWSTR = w!("AetherRSWall");
/// Everything is looked at again this often; most changes are also told by Windows.
const LOOK: Duration = Duration::from_millis(1000);
/// The player ends after standing still this long; for a game or a film at once.
const REST_AFTER: Duration = Duration::from_secs(25);
/// Titles of the hidden windows of the two processes.
const GUARD: PCWSTR = w!("AetherRS live wallpaper");
const PLAYER: PCWSTR = w!("AetherRS live wallpaper player");
/// The player says that the last picture is written, before its windows go.
const WM_STILL: u32 = WM_APP + 21;
/// How the player ended: nobody can see it for now.
const RESTS: i32 = 10;
/// Periodic DXGI/D3D11 cache trim during continuous playback so driver scratch buffers never creep upward.
const PERIODIC_TRIM: Duration = Duration::from_secs(5 * 60);

/// Something may have changed: look now.
static NUDGE: AtomicBool = AtomicBool::new(true);
/// The settings or the screens are different, or the desktop is a new one: begin again.
static AGAIN: AtomicBool = AtomicBool::new(false);
static LOCKED: AtomicBool = AtomicBool::new(false);
static SCREEN_OFF: AtomicBool = AtomicBool::new(false);
static M_SETTINGS: AtomicU32 = AtomicU32::new(0);
static M_DESKTOP: AtomicU32 = AtomicU32::new(0);
static EVENTS: Mutex<Vec<u32>> = Mutex::new(Vec::new());

#[derive(Clone, Debug, PartialEq)]
struct Wish {
    on: bool,
    /// Number of the scene; `None` = the video.
    scene: Option<u8>,
    /// The video as the user chose it, and what is played: that, or the smaller copy of it.
    chosen: String,
    file: String,
    fps: u32,
    battery: bool,
    /// The user stopped it for now.
    paused: bool,
    /// 0 to 100; 0 = the sound device is not even opened.
    volume: i32,
    /// Percent of its normal speed.
    speed: i32,
    /// Make a copy in the size of the screen.
    fit: bool,
}

pub const SCENES: [&str; 3] = ["aurora", "sky", "waves"];

impl Wish {
    fn read() -> Self {
        let st = crate::ini::IniStore::new();
        let get = |k: &str| st.get("livewall", k).unwrap_or_default().trim().to_string();
        let what = get("what");
        let chosen = get("file");
        let video = what == "video" && std::path::Path::new(&chosen).is_file();
        let fit = get("fit") != "0";
        let copy = fit.then(|| fit::copy_of(std::path::Path::new(&chosen), main_screen())).filter(|p| video && std::fs::metadata(p).is_ok_and(|m| m.len() > 0));
        let file = copy.map_or_else(|| chosen.clone(), |p| p.to_string_lossy().into_owned());
        Self {
            on: get("on") == "1",
            scene: if video { None } else { Some(SCENES.iter().position(|s| *s == what).unwrap_or(0) as u8) },
            chosen,
            file,
            paused: get("pause") == "1",
            volume: get("volume").parse().unwrap_or(0).clamp(0, 100),
            speed: get("speed").parse().unwrap_or(100).clamp(25, 200),
            fit,
            fps: get("fps").parse().unwrap_or(30).clamp(10, 60),
            battery: get("battery") == "1",
        }
    }
}

/// The wallpaper on one screen.
struct Screen {
    surface: Surface,
    window: Window,
}

struct Window(HWND);
impl Drop for Window {
    fn drop(&mut self) {
        // SAFETY: our own window; it may be gone with the desktop it was in.
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

pub fn run() -> i32 {
    let args: Vec<String> = std::env::args().skip(1).collect();
    #[cfg(debug_assertions)]
    if let Some(i) = args.iter().position(|a| a == "--preview") {
        return pictures(args.get(i + 1).map_or(".", String::as_str));
    }
    if args.iter().any(|a| a == "--exit") {
        // SAFETY: a message to the running copy.
        unsafe {
            if let Ok(h) = FindWindowW(CLASS, GUARD) {
                let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
        return 0;
    }
    if let [what, video, w, h] = args.as_slice() {
        if what == "--prepare" {
            stay_small();
            // SAFETY: start-up call of this thread.
            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            let r = fit::prepare(std::path::Path::new(video), (w.parse().unwrap_or(0), h.parse().unwrap_or(0)));
            tell_guard(M_SETTINGS_NAME);
            return r;
        }
    }
    let plays = args.iter().any(|a| a == "--play");
    // SAFETY: held until the program ends.
    let one = unsafe { CreateMutexW(None, false, if plays { w!("AetherRSWallPlayer") } else { w!("AetherRSWallSingleInstance") }) };
    if one.is_err() || unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        return 0;
    }
    if !Wish::read().on {
        return 0;
    }
    if let Some(n) = (!plays).then(|| another().or_else(|| guest().map(|p| format!("another program ({p})")))).flatten() {
        log(&format!("live wallpaper: {n} is running; it keeps the desktop"));
        return 0;
    }
    stay_small();
    // SAFETY: start-up calls of this thread; the hooks end with the program.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        M_SETTINGS.store(RegisterWindowMessageW(M_SETTINGS_NAME), Relaxed);
        M_DESKTOP.store(RegisterWindowMessageW(w!("TaskbarCreated")), Relaxed);
    }
    let done = match Control::new(if plays { PLAYER } else { GUARD }) {
        Some(ctl) if plays => live(ctl.hwnd),
        Some(_ctl) => guard::run(),
        None => Ok(1),
    };
    if let Ok(m) = one {
        // SAFETY: made above, closed once.
        let _ = unsafe { CloseHandle(m) };
    }
    done.unwrap_or_else(|e| {
        log(&format!("live wallpaper: stopped, {e}"));
        1
    })
}

const M_SETTINGS_NAME: PCWSTR = w!("AetherRS.SettingsChanged");

/// A message without data to the guard, by its registered name.
fn tell_guard(name: PCWSTR) {
    // SAFETY: a question for a window's name and a message to it.
    unsafe {
        if let Ok(h) = FindWindowW(CLASS, GUARD) {
            let _ = PostMessageW(Some(h), RegisterWindowMessageW(name), WPARAM(0), LPARAM(0));
        }
    }
}

/// Size of the largest screen.
fn main_screen() -> (u32, u32) {
    screens().into_iter().map(|(l, t, r, b)| ((r - l).max(0) as u32, (b - t).max(0) as u32)).max_by_key(|(w, h)| u64::from(*w) * u64::from(*h)).unwrap_or((1920, 1080))
}

/// The processor's slow, efficient cores are enough, and everything else goes first.
fn stay_small() {
    let s = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
        StateMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
    };
    // SAFETY: about our own process; the structure lives for the call.
    unsafe {
        let _ = SetPriorityClass(GetCurrentProcess(), BELOW_NORMAL_PRIORITY_CLASS);
        let _ = SetProcessInformation(GetCurrentProcess(), ProcessPowerThrottling, (&raw const s).cast(), std::mem::size_of_val(&s) as u32);
    }
}

/// Another live wallpaper program that is running.
fn another() -> Option<String> {
    use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS};
    // SAFETY: the snapshot is closed below; the entry has its size set.
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
        let mut p = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(snap, &mut p).is_ok();
        let mut found = None;
        while more && found.is_none() {
            let n = crate::wide::from_wide(&p.szExeFile).to_ascii_lowercase();
            if matches!(n.as_str(), "wallpaper32.exe" | "wallpaper64.exe" | "lively.exe" | "livelywpf.exe") {
                found = Some(n);
            }
            more = Process32NextW(snap, &mut p).is_ok();
        }
        let _ = CloseHandle(snap);
        found
    }
}

unsafe extern "system" fn proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match m {
        WM_CLOSE | WM_ENDSESSION if m == WM_CLOSE || wp.0 != 0 => PostQuitMessage(0),
        WM_MF_EVENT => {
            if let Ok(mut e) = EVENTS.lock() {
                if e.len() < 64 {
                    e.push(wp.0 as u32);
                }
            }
        }
        WM_DISPLAYCHANGE => AGAIN.store(true, Relaxed),
        WM_STILL => guard::still_changed(),
        WM_PAINT if guard::is_still(h) => guard::paint(h),
        WM_ERASEBKGND if guard::is_still(h) => return LRESULT(1),
        WM_WTSSESSION_CHANGE => {
            if matches!(wp.0 as u32, WTS_SESSION_LOCK | WTS_SESSION_UNLOCK) {
                LOCKED.store(wp.0 as u32 == WTS_SESSION_LOCK, Relaxed);
            }
            NUDGE.store(true, Relaxed);
        }
        WM_POWERBROADCAST => {
            if wp.0 as u32 == PBT_POWERSETTINGCHANGE && lp.0 != 0 {
                // SAFETY: Windows passes this structure with the message.
                let s = &*(lp.0 as *const POWERBROADCAST_SETTING);
                if s.PowerSetting == GUID_CONSOLE_DISPLAY_STATE {
                    SCREEN_OFF.store(s.Data[0] == 0, Relaxed);
                }
            }
            NUDGE.store(true, Relaxed);
            return LRESULT(1);
        }
        m if m != 0 && m == M_SETTINGS.load(Relaxed) => {
            if lp.0 != crate::app_frame::ACCENT_ONLY {
                AGAIN.store(true, Relaxed);
            }
        }
        m if m != 0 && m == M_DESKTOP.load(Relaxed) => AGAIN.store(true, Relaxed),
        _ => return DefWindowProcW(h, m, wp, lp),
    }
    LRESULT(0)
}

unsafe extern "system" fn event(_: HWINEVENTHOOK, _: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) {
    NUDGE.store(true, Relaxed);
}

/// Hidden control window + OS event registrations, all released cleanly on exit.
struct Control {
    hwnd: HWND,
    hooks: Vec<HWINEVENTHOOK>,
    power: Option<HPOWERNOTIFY>,
    wts: bool,
}

impl Control {
    fn new(title: PCWSTR) -> Option<Self> {
        // SAFETY: our own class and window on this thread; every registration is paired in `Drop`.
        unsafe {
            let hi = GetModuleHandleW(None).ok()?;
            let c = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(proc),
                hInstance: hi.into(),
                lpszClassName: CLASS,
                ..Default::default()
            };
            RegisterClassExW(&c);
            let h = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                CLASS,
                title,
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(hi.into()),
                None,
            )
            .ok()?;
            let wts = WTSRegisterSessionNotification(h, NOTIFY_FOR_THIS_SESSION).is_ok();
            let power = RegisterPowerSettingNotification(HANDLE(h.0), &GUID_CONSOLE_DISPLAY_STATE, DEVICE_NOTIFY_WINDOW_HANDLE).ok();
            let mut hooks = Vec::with_capacity(3);
            for (a, b) in [
                (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
                (EVENT_SYSTEM_MOVESIZEEND, EVENT_SYSTEM_MOVESIZEEND),
                (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
            ] {
                let hk = SetWinEventHook(a, b, None, Some(event), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS);
                if !hk.0.is_null() {
                    hooks.push(hk);
                }
            }
            Some(Self { hwnd: h, hooks, power, wts })
        }
    }
}

impl Drop for Control {
    fn drop(&mut self) {
        // SAFETY: balances every registration created in `Control::new`.
        unsafe {
            for hk in self.hooks.drain(..) {
                let _ = UnhookWinEvent(hk);
            }
            if let Some(p) = self.power.take() {
                let _ = UnregisterPowerSettingNotification(p);
            }
            if self.wts {
                let _ = WTSUnRegisterSessionNotification(self.hwnd);
            }
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

// ---------------------------------------------------------------- the place behind the icons

fn class_of(h: HWND) -> String {
    let mut b = [0u16; 64];
    // SAFETY: the buffer is given as a slice.
    let n = unsafe { GetClassNameW(h, &mut b) }.max(0) as usize;
    String::from_utf16_lossy(&b[..n])
}

/// Asks the desktop for the window that wallpaper programs draw in.
fn place() -> Option<HWND> {
    unsafe extern "system" fn behind_icons(h: HWND, lp: LPARAM) -> BOOL {
        if FindWindowExW(Some(h), None, w!("SHELLDLL_DefView"), None).is_ok() && class_of(h) != "Progman" {
            // SAFETY: `lp` is the local below.
            let out = &*(lp.0 as *const Cell<HWND>);
            out.set(FindWindowExW(None, Some(h), w!("WorkerW"), None).unwrap_or_default());
        }
        BOOL(1)
    }
    let found = Cell::new(HWND::default());
    // SAFETY: questions to the desktop; the callback only uses `found`, which lives long enough.
    unsafe {
        let desk = FindWindowW(w!("Progman"), None).ok()?;
        let _ = SendMessageTimeoutW(desk, 0x052C, WPARAM(0xD), LPARAM(1), SMTO_ABORTIFHUNG, 1000, None);
        // Windows 11 24H2 and later keep it inside the desktop, older ones beside it.
        let inside = FindWindowExW(Some(desk), None, w!("WorkerW"), None).ok().filter(|h| !h.0.is_null());
        if inside.is_none() {
            let _ = EnumWindows(Some(behind_icons), LPARAM((&raw const found) as isize));
        }
        inside.or(Some(found.get())).filter(|h| !h.0.is_null())
    }
}

fn screens() -> Vec<Area> {
    unsafe extern "system" fn each(_: HMONITOR, _: HDC, r: *mut RECT, lp: LPARAM) -> BOOL {
        // SAFETY: `lp` is the vector below, `r` comes from Windows.
        let (v, r) = (&mut *(lp.0 as *mut Vec<Area>), &*r);
        v.push((r.left, r.top, r.right, r.bottom));
        BOOL(1)
    }
    let mut v: Vec<Area> = Vec::new();
    // SAFETY: the callback runs during the call.
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(each), LPARAM((&raw mut v) as isize)) };
    v
}

/// One hidden window per screen inside the desktop; each is shown once it has a picture.
fn hang(gpu: &Gpu, wish: &Wish) -> Option<Vec<Screen>> {
    let parent = place()?;
    let mut out = Vec::new();
    for (l, t, r, b) in screens() {
        let mut at = [POINT { x: l, y: t }];
        // SAFETY: the parent belongs to the desktop; when it goes, Windows takes these windows along and `live` notices.
        let h = unsafe {
            MapWindowPoints(None, Some(parent), &mut at);
            let hi = GetModuleHandleW(None).ok()?;
            CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_TRANSPARENT, CLASS, PCWSTR::null(), WS_CHILD, at[0].x, at[0].y, r - l, b - t, Some(parent), None, Some(hi.into()), None).ok()?
        };
        let window = Window(h);
        // The scenes are soft: half the size is enough and costs a quarter.
        let n = if wish.scene.is_some() { 2 } else { 1 };
        match Surface::new(gpu, h, ((r - l) / n) as u32, ((b - t) / n) as u32) {
            Ok(surface) => out.push(Screen { surface, window }),
            Err(e) => log(&format!("live wallpaper: no picture for a screen, {e}")),
        }
    }
    (!out.is_empty()).then_some(out)
}

/// Somebody else's picture behind the icons: a large window of another program where the desktop keeps wallpapers. This
/// needs no list of names, so it also finds programs nobody has thought of here.
fn guest() -> Option<u32> {
    fn owner(h: HWND) -> u32 {
        let mut pid = 0;
        // SAFETY: a question about a window.
        unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
        pid
    }
    fn next(after: Option<HWND>, parent: Option<HWND>, class: PCWSTR) -> Option<HWND> {
        // SAFETY: a question for the next window.
        unsafe { FindWindowExW(parent, after, class, None) }.ok().filter(|h| !h.0.is_null())
    }
    let me = std::process::id();
    let within = |place: HWND, desk: u32| {
        let mut c = next(None, Some(place), PCWSTR::null());
        for _ in 0..64 {
            let h = c?;
            let pid = owner(h);
            let mut r = RECT::default();
            // SAFETY: questions about a window; the result is a local.
            let large = unsafe { IsWindowVisible(h).as_bool() && GetWindowRect(h, &mut r).is_ok() } && r.right - r.left >= 320 && r.bottom - r.top >= 240;
            if large && pid != me && pid != desk && pid != 0 && !class_of(h).starts_with("AetherRS") {
                return Some(pid);
            }
            c = next(Some(h), Some(place), PCWSTR::null());
        }
        None
    };
    let desk = next(None, None, w!("Progman"))?;
    let ours = owner(desk);
    let mut places = vec![desk];
    places.extend(next(None, Some(desk), w!("WorkerW")));
    let mut w = next(None, None, w!("WorkerW"));
    while let Some(h) = w.filter(|_| places.len() < 32) {
        if owner(h) == ours {
            places.push(h);
        }
        w = next(Some(h), None, w!("WorkerW"));
    }
    places.into_iter().find_map(|p| within(p, ours))
}

// ---------------------------------------------------------------- what is going on

/// The windows a person can see that could cover the desktop.
fn windows_over() -> Vec<Area> {
    unsafe extern "system" fn each(h: HWND, lp: LPARAM) -> BOOL {
        if let Some(a) = counts(h) {
            // SAFETY: `lp` is the vector below.
            (*(lp.0 as *mut Vec<Area>)).push(a);
        }
        BOOL(1)
    }
    let mut v: Vec<Area> = Vec::new();
    // SAFETY: the callback runs during the call.
    let _ = unsafe { EnumWindows(Some(each), LPARAM((&raw mut v) as isize)) };
    v
}

/// The area of a real window; overlays, the desktop, and what is minimized or on another desktop don't count.
fn counts(h: HWND) -> Option<Area> {
    // SAFETY: plain questions about a window; the results are locals.
    unsafe {
        if !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() {
            return None;
        }
        let ex = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
        if ex & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0 | WS_EX_TRANSPARENT.0) != 0 {
            return None;
        }
        let mut hidden = 0u32;
        let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, (&raw mut hidden).cast(), 4);
        if hidden != 0 || matches!(class_of(h).as_str(), "Progman" | "WorkerW" | "AetherRSDesktop") {
            return None;
        }
        let mut r = RECT::default();
        if DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, (&raw mut r).cast(), std::mem::size_of::<RECT>() as u32).is_err() {
            GetWindowRect(h, &mut r).ok()?;
        }
        Some((r.left, r.top, r.right, r.bottom))
    }
}

fn full_screen() -> bool {
    // SAFETY: plain questions about the window in front.
    unsafe {
        let h = GetForegroundWindow();
        let Some(a) = (!h.0.is_null()).then(|| counts(h)).flatten() else { return false };
        let mut m = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let s = |r: RECT| (r.left, r.top, r.right, r.bottom);
        // A maximized window reaches a little over the edges as well, but leaves the taskbar free.
        GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut m).as_bool() && rest::hides(a, s(m.rcMonitor), 0)
    }
}

fn look() -> Seen {
    let mut p = SYSTEM_POWER_STATUS::default();
    // SAFETY: fills the local structure.
    let known = unsafe { GetSystemPowerStatus(&mut p) }.is_ok();
    Seen {
        locked: LOCKED.load(Relaxed),
        screen_off: SCREEN_OFF.load(Relaxed),
        full_screen: full_screen(),
        covered: rest::all_hidden(&windows_over(), &screens()),
        on_battery: known && p.ACLineStatus == 0,
        saver: known && p.SystemStatusFlag & 1 != 0,
    }
}

fn hour() -> f32 {
    // SAFETY: no parameters.
    let t = unsafe { GetLocalTime() };
    t.wHour as f32 + t.wMinute as f32 / 60.0 + t.wSecond as f32 / 3600.0
}

/// Handles waiting messages. False = the program shall end.
fn messages() -> bool {
    let mut m = MSG::default();
    // SAFETY: messages of this thread's windows.
    unsafe {
        while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
            if m.message == WM_QUIT {
                return false;
            }
            DispatchMessageW(&m);
        }
    }
    true
}

/// Waits for the time of the next picture, or for a message.
struct Pace(HANDLE);
impl Pace {
    fn new() -> windows::core::Result<Self> {
        // SAFETY: closed in `drop`.
        unsafe { CreateWaitableTimerExW(None, None, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS.0) }.map(Self)
    }
    /// True = the time is up.
    fn wait(&self, d: Duration) -> bool {
        let due = -(d.as_nanos() as i64 / 100).max(1);
        // SAFETY: our own timer; the time lives for the call.
        unsafe { SetWaitableTimer(self.0, &due, 0, None, None, false).is_ok() && MsgWaitForMultipleObjects(Some(&[self.0]), false, 2000, QS_ALLINPUT) == WAIT_OBJECT_0 }
    }
}
impl Drop for Pace {
    fn drop(&mut self) {
        // SAFETY: made in `new`.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// Explicitly shut down Media Foundation, release surfaces, flush D3D11 deferred refs, and trim working set.
fn teardown(gpu: &Gpu, hung: &mut Vec<Screen>, video: &mut Option<Engine>, shown: &mut bool) {
    if let Some(e) = video.take() {
        e.shutdown();
    }
    hung.clear();
    *shown = false;
    gpu.slim();
    Gpu::trim_working_set();
}

/// Where a video stopped, for the next player. Scenes go on by their clock.
const PLACE: &str = "LiveWallpaperPlace";

fn place_read(wish: &Wish) -> f64 {
    let kept = crate::reg::get_string(crate::reg::OUR_KEY, PLACE).unwrap_or_default();
    let key = wish.scene.map_or_else(|| wish.chosen.clone(), |s| SCENES[s as usize].to_string());
    kept.split_once('|').filter(|(_, k)| *k == key).and_then(|(t, _)| t.parse().ok()).unwrap_or(0.0)
}

/// The last picture and the place are written, and the guard shows them before the windows of the player go.
fn lie_down(gpu: &Gpu, wish: &Wish, video: Option<&Engine>, clock: f32) {
    let (w, h) = main_screen();
    // Larger than this nobody sees a difference behind the icons, and the guard reads it with every repaint.
    let k = (2560.0 / f64::from(w.max(1))).min(1.0);
    let (w, h) = ((f64::from(w) * k) as u32, (f64::from(h) * k) as u32);
    let (px, at) = match video {
        Some(e) => (gpu.video_picture(e, w, h), e.time()),
        None => (gpu.picture(w, h, Now { size: [0.0; 2], time: clock, hour: hour(), scene: f32::from(wish.scene.unwrap_or(0)), pad: [0.0; 3] }), f64::from(clock)),
    };
    if let Ok(px) = px {
        guard::write_still(w, h, &px);
    }
    let key = wish.scene.map_or_else(|| wish.chosen.clone(), |s| SCENES[s as usize].to_string());
    crate::reg::set_string(crate::reg::OUR_KEY, PLACE, &format!("{at:.2}|{key}"));
    // SAFETY: a message without data; it is waited for, but not without end.
    unsafe {
        if let Ok(g) = FindWindowW(CLASS, GUARD) {
            let _ = SendMessageTimeoutW(g, WM_STILL, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG, 2000, None);
        }
    }
}

fn engine_for(ctl: HWND, gpu: &Gpu, wish: &Wish) -> windows::core::Result<Engine> {
    let e = if wish.volume > 0 { Engine::new(ctl, &gpu.dev)? } else { Engine::silent(ctl, &gpu.dev)? };
    e.set_loop(true);
    if wish.volume > 0 {
        e.set_volume(f64::from(wish.volume) / 100.0, false);
    }
    e.open(&wish.file, true)?;
    Ok(e)
}

/// The player. The number says how it ended: 0 = for good, `RESTS` = until somebody can see it again.
fn live(ctl: HWND) -> windows::core::Result<i32> {
    let mut gpu = Gpu::new()?;
    let pace = Pace::new()?;
    let mut wish = Wish::read();
    let mut hung: Vec<Screen> = Vec::new();
    let mut video: Option<Engine> = None;
    let mut shown = false;
    let mut still: Option<Why> = None;
    let mut still_since: Option<Instant> = None;
    let mut saved_pos: Option<f64> = Some(place_read(&wish)).filter(|p| *p > 0.0);
    let mut fitted = false;
    let mut looked: Option<Instant> = None;
    let mut last_trim = Instant::now();
    let begun = Instant::now();
    // The clock of the scenes stands still with them, so they go on where they were.
    let (mut clock, mut last) = (wish.scene.map_or(0.0, |_| saved_pos.take().unwrap_or(0.0) as f32), Instant::now());
    log(&format!("live wallpaper: started, {}", wish.scene.map_or("a video", |s| SCENES[s as usize])));
    loop {
        if !messages() {
            teardown(&gpu, &mut hung, &mut video, &mut shown);
            return Ok(0);
        }
        if AGAIN.swap(false, Relaxed) {
            let new = Wish::read();
            if !new.on {
                log("live wallpaper: switched off");
                teardown(&gpu, &mut hung, &mut video, &mut shown);
                return Ok(0);
            }
            let same = new.scene == wish.scene && new.file == wish.file && (new.volume > 0) == (wish.volume > 0);
            if !same {
                // The smaller copy goes on where the large one was.
                saved_pos = video.as_ref().filter(|_| new.chosen == wish.chosen).map(Engine::time);
                fitted = false;
            }
            if let Some(e) = &video {
                e.set_volume(f64::from(new.volume) / 100.0, new.volume == 0);
                e.set_rate(f64::from(new.speed) / 100.0);
            }
            wish = new;
            // Another desktop or other screens: everything is hung up again. Another pace is not worth that.
            if !same || hung.is_empty() || !in_place(&hung) || hung.len() != screens().len() || !fits(&hung) {
                teardown(&gpu, &mut hung, &mut video, &mut shown);
            }
            NUDGE.store(true, Relaxed);
        }
        if NUDGE.swap(false, Relaxed) || looked.is_none_or(|t| t.elapsed() >= LOOK) {
            looked = Some(Instant::now());
            // SAFETY: a question for a window's name.
            if unsafe { FindWindowW(CLASS, GUARD) }.is_err() {
                // Without its guard nobody would end this one.
                teardown(&gpu, &mut hung, &mut video, &mut shown);
                return Ok(0);
            }
            if !hung.is_empty() && !in_place(&hung) {
                teardown(&gpu, &mut hung, &mut video, &mut shown);
            }
            if hung.is_empty() {
                hung = hang(&gpu, &wish).unwrap_or_default();
                if !hung.is_empty() && wish.scene.is_none() {
                    video = Some(engine_for(ctl, &gpu, &wish)?);
                }
            }
            let now = if wish.paused { Some(Why::Paused) } else { rest::rest(&look(), wish.battery) };
            if now != still {
                log(&match now {
                    Some(w) => format!("live wallpaper: stands still ({w:?})"),
                    None => "live wallpaper: moves".to_string(),
                });
                still_since = now.map(|_| Instant::now());
                match (&video, now.is_some()) {
                    (Some(e), true) => e.pause(),
                    (Some(e), false) => e.play(),
                    _ => {}
                }
                if now.is_some() && shown {
                    gpu.slim();
                }
                (still, last) = (now, Instant::now());
            }
            if let Some(why) = still {
                if shown && (why == Why::FullScreen || still_since.is_some_and(|t| t.elapsed() >= REST_AFTER)) {
                    lie_down(&gpu, &wish, video.as_ref(), clock);
                    teardown(&gpu, &mut hung, &mut video, &mut shown);
                    return Ok(RESTS);
                }
            } else if last_trim.elapsed() >= PERIODIC_TRIM {
                last_trim = Instant::now();
                gpu.slim();
            }
        }
        let events = EVENTS.lock().map(|mut e| std::mem::take(&mut *e)).unwrap_or_default();
        if events.contains(&engine::EV_ERROR) && video.is_some() {
            log("live wallpaper: the video can't be played; a scene is shown instead");
            wish.scene = Some(0);
            saved_pos = None;
            teardown(&gpu, &mut hung, &mut video, &mut shown);
            NUDGE.store(true, Relaxed);
            continue;
        }
        if events.contains(&engine::EV_LOADED) {
            if let Some(e) = &video {
                e.set_rate(f64::from(wish.speed) / 100.0);
                // Much larger than the screen: the next time a smaller copy is there. It is made once, by the wall.
                let size = e.video_size().and_then(|v| fit::size_for(v, main_screen()));
                if !fitted && wish.fit && wish.file == wish.chosen && size.is_some() && !fit::copy_of(std::path::Path::new(&wish.chosen), main_screen()).exists() && !look().on_battery {
                    let (w, h) = main_screen();
                    if let Ok(me) = std::env::current_exe() {
                        let _ = std::process::Command::new(me).args(["--prepare", &wish.chosen, &w.to_string(), &h.to_string()]).spawn();
                    }
                }
                fitted = true;
            }
        }
        if (events.contains(&engine::EV_LOADED) || events.contains(&engine::EV_CANPLAY)) && saved_pos.is_some() {
            if let Some(e) = &video {
                if let Some(pos) = saved_pos.take() {
                    let dur = e.duration();
                    if dur > 0.0 && pos < dur {
                        e.seek(pos);
                    }
                }
            }
        }
        // The first picture is always made, or there would be a hole in the desktop.
        if hung.is_empty() || (still.is_some() && shown) {
            // SAFETY: only waits, at most until the next look.
            unsafe { MsgWaitForMultipleObjects(None, false, LOOK.as_millis() as u32, QS_ALLINPUT) };
            continue;
        }
        let ok = match &video {
            Some(e) => {
                if e.new_frame().is_some() {
                    let ok = hung.iter().all(|s| s.surface.video(e));
                    shown |= ok && uncover(&hung, shown);
                    ok
                } else {
                    // Paused before its first frame: let it get that far.
                    if still.is_some() && !shown && e.paused() {
                        e.play();
                    }
                    true
                }
            }
            None if wish.scene.is_none() => true,
            None => {
                clock += last.elapsed().as_secs_f32().min(0.2);
                last = Instant::now();
                let now = Now { size: [0.0; 2], time: clock, hour: hour(), scene: wish.scene.unwrap_or(0) as f32, pad: [0.0; 3] };
                let ok = hung.iter().all(|s| s.surface.scene(&gpu, now));
                shown |= ok && uncover(&hung, shown);
                ok
            }
        };
        if shown && still.is_some() {
            if let Some(e) = &video {
                e.pause();
            }
        }
        if !ok && (gpu.lost() || begun.elapsed() > Duration::from_secs(5)) {
            // The driver was updated or began again.
            teardown(&gpu, &mut hung, &mut video, &mut shown);
            std::thread::sleep(Duration::from_secs(2));
            gpu = Gpu::new()?;
            NUDGE.store(true, Relaxed);
            continue;
        }
        pace.wait(Duration::from_secs_f64(1.0 / wish.fps as f64));
    }
}

fn in_place(hung: &[Screen]) -> bool {
    // SAFETY: a question about our own windows.
    hung.iter().all(|s| unsafe { IsWindow(Some(s.window.0)) }.as_bool())
}

/// Do the windows still lie on the screens as they are now?
fn fits(hung: &[Screen]) -> bool {
    let now = screens();
    hung.iter().all(|s| {
        let mut r = RECT::default();
        // SAFETY: fills the local.
        unsafe { GetWindowRect(s.window.0, &mut r) }.is_ok() && now.contains(&(r.left, r.top, r.right, r.bottom))
    })
}

fn uncover(hung: &[Screen], already: bool) -> bool {
    if !already {
        for s in hung {
            // SAFETY: our own windows, shown without taking the keyboard.
            let _ = unsafe { ShowWindow(s.window.0, SW_SHOWNA) };
        }
    }
    true
}

/// The scenes as pictures, the sky at several hours.
#[cfg(debug_assertions)]
fn pictures(dir: &str) -> i32 {
    let _ = std::fs::create_dir_all(dir);
    let Ok(gpu) = Gpu::new() else { return 1 };
    let (w, h) = (960u32, 600u32);
    let shots = [(0, 12.0, 40.0, "aurora-1"), (0, 12.0, 95.0, "aurora-2"), (2, 12.0, 30.0, "waves"), (1, 1.0, 30.0, "sky-01"), (1, 6.5, 30.0, "sky-06"), (1, 12.0, 30.0, "sky-12"), (1, 17.8, 30.0, "sky-18"), (1, 20.0, 30.0, "sky-20")];
    for (scene, hour, time, name) in shots {
        let Ok(px) = gpu.picture(w, h, Now { size: [0.0; 2], time, hour, scene: scene as f32, pad: [0.0; 3] }) else { return 2 };
        let mut b = Vec::with_capacity(54 + px.len());
        b.extend_from_slice(b"BM");
        for v in [54 + px.len() as u32, 0, 54, 40, w, (-(h as i32)) as u32, 1 | 32 << 16, 0, px.len() as u32, 0, 0, 0, 0] {
            b.extend_from_slice(&v.to_le_bytes());
        }
        b.extend_from_slice(&px);
        if std::fs::write(std::path::Path::new(dir).join(format!("{name}.bmp")), b).is_err() {
            return 3;
        }
    }
    0
}

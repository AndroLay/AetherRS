//! `aether watch`: one line for everything that happens, for scripts.
//!
//! All of it is heard in this process, from Windows itself and from the history of settings. The desktop is not asked
//! and does not know that somebody listens, so it costs nothing when nobody does. Between two events this program
//! sleeps too.

use std::cell::RefCell;
use std::io::Write;
use std::sync::mpsc::{channel, Sender};

use windows::core::{w, PCWSTR};
use windows::Foundation::TypedEventHandler;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session, GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Playback,
};
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, WAIT_OBJECT_0, WPARAM};
use windows::Win32::Storage::FileSystem::{
    FindFirstChangeNotificationW, FindNextChangeNotification, FILE_NOTIFY_CHANGE, FILE_NOTIFY_CHANGE_FILE_NAME,
    FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE,
};
use windows::Win32::System::Power::{GetSystemPowerStatus, RegisterPowerSettingNotification, SYSTEM_POWER_STATUS};
use windows::Win32::System::SystemServices::{GUID_ACDC_POWER_SOURCE, GUID_BATTERY_PERCENTAGE_REMAINING};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetForegroundWindow, GetWindowTextW, GetWindowThreadProcessId,
    MsgWaitForMultipleObjects, PeekMessageW, RegisterClassExW, RegisterShellHookWindow, RegisterWindowMessageW,
    DEVICE_NOTIFY_WINDOW_HANDLE, HSHELL_WINDOWACTIVATED, HSHELL_WINDOWCREATED, HSHELL_WINDOWDESTROYED, MSG, PM_REMOVE, QS_ALLINPUT, WM_POWERBROADCAST, WM_QUIT, WNDCLASSEXW, WS_EX_TOOLWINDOW,
    WS_POPUP,
};

use crate::agent::json::Json;
use aether_core::ini_history::{self, Change};

/// A window in front while another one blinks for attention.
const HSHELL_RUDEAPPACTIVATED: u32 = 0x8004;

const KINDS: [&str; 4] = ["window", "setting", "media", "battery"];

pub fn run(args: &[String]) -> i32 {
    let json = args.iter().any(|a| a == "--json");
    let asked: Vec<&str> = args.iter().map(String::as_str).filter(|a| *a != "--json").collect();
    if let Some(odd) = asked.iter().find(|a| !KINDS.contains(a)) {
        eprintln!("aether watch: '{odd}' is not one of {}", KINDS.join(", "));
        return 2;
    }
    let wants = |k: &str| asked.is_empty() || asked.contains(&k);
    if wants("media") {
        aether_core::background::aside("media", move || {
            if let Err(e) = songs(json) {
                eprintln!("aether watch: no media ({})", e.message());
            }
        });
    }
    let settings = wants("setting").then(Settings::start).flatten();
    if wants("window") || wants("battery") {
        listen(json, wants("window"), wants("battery"));
    }
    wait(json, settings)
}

/// One event. When nobody reads any more (`| head`), this program is done.
fn tell(json: bool, kind: &str, what: &str, more: &[(&str, &str)]) {
    let line = line(json, kind, what, more);
    let mut out = std::io::stdout().lock();
    if writeln!(out, "{line}").and_then(|()| out.flush()).is_err() {
        std::process::exit(0);
    }
}

fn line(json: bool, kind: &str, what: &str, more: &[(&str, &str)]) -> String {
    if json {
        let first = [("event", kind), ("what", what)];
        let all = first.iter().chain(more).map(|(k, v)| (k.to_string(), Json::from(*v)));
        return Json::Obj(all.collect()).to_string();
    }
    let mut s = format!("{kind} {what}");
    for (_, v) in more.iter().filter(|m| !m.1.is_empty()) {
        s.push_str("  ");
        s.extend(v.chars().map(|c| if c.is_control() { ' ' } else { c }));
    }
    s
}

// ---- Windows and battery: a window nobody sees ----

struct Listener {
    json: bool,
    windows: bool,
    battery: Option<(u8, u8)>,
    hook: u32,
    /// What a window belonged to, because a closed one can't be asked.
    open: Vec<(isize, String)>,
    front: isize,
}

thread_local! {
    static LISTENER: RefCell<Option<Listener>> = const { RefCell::new(None) };
}

fn listen(json: bool, windows: bool, battery: bool) {
    // SAFETY: a window of this thread with a class of its own; the texts end in NUL and live as long as the program.
    unsafe {
        let class = w!("AetherRSWatch");
        let c = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(proc),
            lpszClassName: class,
            ..Default::default()
        };
        RegisterClassExW(&c);
        let Ok(h) = CreateWindowExW(WS_EX_TOOLWINDOW, class, PCWSTR::null(), WS_POPUP, 0, 0, 0, 0, None, None, None, None) else { return };
        let l = Listener {
            json,
            windows,
            battery: battery.then(power).flatten(),
            hook: RegisterWindowMessageW(w!("SHELLHOOK")),
            open: Vec::new(),
            front: GetForegroundWindow().0 as isize,
        };
        LISTENER.set(Some(l));
        if windows {
            let _ = RegisterShellHookWindow(h);
        }
        if battery {
            for id in [&GUID_BATTERY_PERCENTAGE_REMAINING, &GUID_ACDC_POWER_SOURCE] {
                let _ = RegisterPowerSettingNotification(HANDLE(h.0), id, DEVICE_NOTIFY_WINDOW_HANDLE);
            }
        }
    }
}

extern "system" fn proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let heard = LISTENER.with(|l| l.try_borrow_mut().ok().and_then(|mut l| l.as_mut()?.hear(m, wp, lp)));
    // SAFETY: passes on what Windows sent.
    heard.unwrap_or_else(|| unsafe { DefWindowProcW(h, m, wp, lp) })
}

impl Listener {
    fn hear(&mut self, m: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        if m == WM_POWERBROADCAST {
            let (before, now) = (self.battery?, power()?);
            if before != now {
                self.battery = Some(now);
                let on = if now.0 == 1 { "plugged in" } else { "on battery" };
                tell(self.json, "battery", on, &[("percent", &now.1.to_string())]);
            }
            return Some(LRESULT(1));
        }
        if m != self.hook || !self.windows {
            return None;
        }
        let at = lp.0;
        match wp.0 as u32 {
            HSHELL_WINDOWCREATED => {
                let app = app_of(at);
                self.open.push((at, app.clone()));
                tell(self.json, "window", "opened", &[("app", &app), ("title", &title_of(at))]);
            }
            HSHELL_WINDOWDESTROYED => {
                let known = self.open.iter().position(|o| o.0 == at).map(|n| self.open.swap_remove(n).1);
                tell(self.json, "window", "closed", &[("app", &known.unwrap_or_default())]);
            }
            HSHELL_WINDOWACTIVATED | HSHELL_RUDEAPPACTIVATED if at != 0 && at != self.front => {
                self.front = at;
                let app = app_of(at);
                if !self.open.iter().any(|o| o.0 == at) {
                    self.open.push((at, app.clone()));
                }
                tell(self.json, "window", "front", &[("app", &app), ("title", &title_of(at))]);
            }
            _ => {}
        }
        Some(LRESULT(0))
    }
}

/// (plugged in, percent); None on a PC without a battery.
fn power() -> Option<(u8, u8)> {
    let mut s = SYSTEM_POWER_STATUS::default();
    // SAFETY: s is an output parameter.
    unsafe { GetSystemPowerStatus(&mut s) }.ok()?;
    (s.BatteryLifePercent <= 100).then_some((s.ACLineStatus, s.BatteryLifePercent))
}

fn title_of(h: isize) -> String {
    let mut b = [0u16; 256];
    // SAFETY: a buffer of our own; a window that is gone gives nothing.
    let n = unsafe { GetWindowTextW(HWND(h as _), &mut b) }.max(0) as usize;
    String::from_utf16_lossy(&b[..n])
}

/// `notepad.exe`
fn app_of(h: isize) -> String {
    let mut pid = 0;
    // SAFETY: pid is an output parameter; a window that is gone gives 0.
    unsafe { GetWindowThreadProcessId(HWND(h as _), Some(&mut pid)) };
    let path = aether_shell_core::addons::program(pid).map(|p| p.path).unwrap_or_default();
    path.rsplit('\\').next().unwrap_or_default().to_lowercase()
}

// ---- Settings: the history beside settings.ini ----

struct Settings {
    ini: aether_core::ini::IniStore,
    changed: HANDLE,
    seen: Vec<Change>,
}

impl Settings {
    fn start() -> Option<Self> {
        let ini = aether_core::ini::IniStore::new();
        let folder = crate::wide::to_wide_z(&ini.path.parent()?.to_string_lossy());
        let what = FILE_NOTIFY_CHANGE(FILE_NOTIFY_CHANGE_FILE_NAME.0 | FILE_NOTIFY_CHANGE_SIZE.0 | FILE_NOTIFY_CHANGE_LAST_WRITE.0);
        // SAFETY: the name ends in NUL and lives for the call. The handle stays until the program ends.
        let changed = unsafe { FindFirstChangeNotificationW(PCWSTR(folder.as_ptr()), false, what) }.ok()?;
        let seen = ini_history::read(&ini);
        Some(Self { ini, changed, seen })
    }

    fn look(&mut self, json: bool) {
        // SAFETY: the handle from `start`.
        let _ = unsafe { FindNextChangeNotification(self.changed) };
        let now = ini_history::read(&self.ini);
        for c in now.iter().filter(|c| !self.seen.contains(c)) {
            let name = format!("{}.{}", c.section, c.key);
            tell(json, "setting", &name, &[("value", c.new.as_deref().unwrap_or("")), ("program", &c.program)]);
        }
        self.seen = now;
    }
}

fn wait(json: bool, mut settings: Option<Settings>) -> i32 {
    let handles: Vec<HANDLE> = settings.iter().map(|s| s.changed).collect();
    loop {
        // SAFETY: handles of our own that stay open; msg is an output parameter.
        unsafe {
            let woke = MsgWaitForMultipleObjects(Some(&handles), false, u32::MAX, QS_ALLINPUT);
            if woke == WAIT_OBJECT_0 {
                if let Some(s) = settings.as_mut() {
                    s.look(json);
                }
            }
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    return 0;
                }
                DispatchMessageW(&msg);
            }
        }
    }
}

// ---- Media ----

fn songs(json: bool) -> windows::core::Result<()> {
    // SAFETY: this thread's own apartment, for the life of the thread.
    let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
    let players = Manager::RequestAsync()?.get()?;
    let (again, heard) = channel::<()>();
    let to = again.clone();
    players.CurrentSessionChanged(&TypedEventHandler::new(move |_, _| {
        let _ = to.send(());
        Ok(())
    }))?;
    let mut follows: Option<Following> = None;
    let mut last = None;
    loop {
        let now = players.GetCurrentSession().ok();
        let same = match (&follows, &now) {
            (Some(f), Some(n)) => f.player == *n,
            (None, None) => true,
            _ => false,
        };
        if !same {
            follows = now.and_then(|p| Following::start(p, &again).ok());
        }
        let song = follows.as_ref().and_then(|f| song(&f.player).ok());
        // The first look is not news.
        if last.as_ref().is_some_and(|l| *l != song) {
            match &song {
                Some([state, title, artist, app]) => tell(json, "media", state, &[("title", title), ("artist", artist), ("app", app)]),
                None => tell(json, "media", "stopped", &[]),
            }
        }
        last = Some(song);
        if heard.recv().is_err() {
            return Ok(());
        }
        // A new song is told in several pieces.
        std::thread::sleep(std::time::Duration::from_millis(150));
        while heard.try_recv().is_ok() {}
    }
}

struct Following {
    player: Session,
    song: i64,
    state: i64,
}

impl Following {
    fn start(player: Session, again: &Sender<()>) -> windows::core::Result<Self> {
        let (a, b) = (again.clone(), again.clone());
        let song = player.MediaPropertiesChanged(&TypedEventHandler::new(move |_, _| {
            let _ = a.send(());
            Ok(())
        }))?;
        let state = player.PlaybackInfoChanged(&TypedEventHandler::new(move |_, _| {
            let _ = b.send(());
            Ok(())
        }))?;
        Ok(Self { player, song, state })
    }
}

impl Drop for Following {
    fn drop(&mut self) {
        let _ = self.player.RemoveMediaPropertiesChanged(self.song);
        let _ = self.player.RemovePlaybackInfoChanged(self.state);
    }
}

fn song(player: &Session) -> windows::core::Result<[String; 4]> {
    let state = match player.GetPlaybackInfo()?.PlaybackStatus()? {
        Playback::Playing => "playing",
        Playback::Paused => "paused",
        _ => "stopped",
    };
    let p = player.TryGetMediaPropertiesAsync()?.get()?;
    Ok([state.into(), p.Title()?.to_string(), p.Artist()?.to_string(), player.SourceAppUserModelId()?.to_string()])
}

#[cfg(test)]
mod tests {
    use super::line;

    #[test]
    fn an_event_is_always_one_line() {
        let more = [("app", "notepad.exe"), ("title", "a\r\nb")];
        assert_eq!(line(false, "window", "front", &more), "window front  notepad.exe  a  b");
        let j = line(true, "window", "front", &more);
        assert!(j.starts_with(r#"{"event":"window","what":"front","app":"notepad.exe""#) && !j.contains('\n'), "{j}");
        assert_eq!(line(false, "media", "stopped", &[("title", "")]), "media stopped");
    }
}

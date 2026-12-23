//! Downloads in the notch: name, speed and percentage while they run, and "Open" when they are done.
//!
//! Steam's downloads come from its own game files, and any other program that shows progress on its taskbar button
//! appears with its name and percentage.
//!
//! One thread waits for a change in the Downloads folder and costs nothing until then. Only while something is being
//! downloaded does it look once a second. The percentage is the one browsers report for their taskbar button.

use std::os::windows::fs::MetadataExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use aether_island_sdk::{Activity, ActivityCategory, ActivityPriority, ActivityState};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HANDLE, HWND, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::Storage::FileSystem::{FindFirstChangeNotificationW, FindNextChangeNotification, FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::System::Threading::{WaitForMultipleObjects, WaitForSingleObject, INFINITE};
use windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;
use windows::Win32::UI::Shell::{FOLDERID_Downloads, SHGetKnownFolderPath, KNOWN_FOLDER_FLAG};

use super::island_host;
use crate::downloads::{game, libraries, line, Entry, Game, Games, News, Now, Tracker};

pub const ID: &str = "aether.downloads";
pub const ID_STEAM: &str = "aether.steam";
const ID_OTHER: &str = "aether.progress";
/// Programs whose taskbar progress means a download.
const LOADERS: [&str; 14] = [
    "zen", "firefox", "chrome", "msedge", "brave", "opera", "vivaldi", "librewolf", "waterfox", "chromium", "arc", "fdm", "idman", "thorium",
];
/// The finished download stays in the notch this long.
const DONE_MS: u32 = 3 * 60_000;

/// [shell] notchdownloads
pub static ON: AtomicBool = AtomicBool::new(true);
static NOW: Mutex<Option<Now>> = Mutex::new(None);
/// What the buttons open: the finished file, or the folder while it still runs.
static TARGET: Mutex<Option<PathBuf>> = Mutex::new(None);
static GAME: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
thread_local! {
    /// Window whose progress is shown, and its program: (window, file name, name to show).
    static OWNER: std::cell::RefCell<std::collections::HashMap<isize, (String, String)>> = std::cell::RefCell::default();
}

fn put<T>(m: &Mutex<T>, v: T) {
    *m.lock().unwrap_or_else(|e| e.into_inner()) = v;
}

fn folder() -> Option<PathBuf> {
    // SAFETY: the string is freed after it was copied.
    unsafe {
        let p = SHGetKnownFolderPath(&FOLDERID_Downloads, KNOWN_FOLDER_FLAG(0), None).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as _));
        s.map(PathBuf::from)
    }
}

fn list(dir: &std::path::Path) -> Vec<Entry> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    rd.flatten()
        .filter_map(|e| {
            let m = e.metadata().ok()?;
            if m.is_dir() {
                return None;
            }
            let name = e.file_name().to_string_lossy().into_owned();
            // The folder's list shows the size of a growing file late; the file itself knows it.
            let size = if crate::downloads::unfinished(&name) { std::fs::metadata(e.path()).map_or(m.file_size(), |m| m.file_size()) } else { m.file_size() };
            Some(Entry { name, size })
        })
        .collect()
}

pub fn start() {
    let _ = std::thread::Builder::new().name("aether-downloads".into()).stack_size(256 * 1024).spawn(watch);
    if crate::reg::get_string(r"Software\Valve\Steam", "SteamPath").is_some() {
        let _ = std::thread::Builder::new().name("aether-steam".into()).stack_size(256 * 1024).spawn(watch_steam);
    }
}

fn games(dirs: &[PathBuf]) -> Vec<Game> {
    let files = dirs.iter().filter_map(|d| std::fs::read_dir(d).ok()).flat_map(|r| r.flatten());
    files
        .filter(|e| e.file_name().to_string_lossy().starts_with("appmanifest_"))
        .filter_map(|e| game(&String::from_utf8_lossy(&std::fs::read(e.path()).ok()?)))
        .collect()
}

fn watch_steam() {
    let Some(root) = crate::reg::get_string(r"Software\Valve\Steam", "SteamPath").map(|p| PathBuf::from(p.replace('/', "\\"))) else { return };
    let main = root.join("steamapps");
    let mut dirs: Vec<PathBuf> = std::fs::read_to_string(main.join("libraryfolders.vdf")).map(|t| libraries(&t)).unwrap_or_default().iter().map(|p| PathBuf::from(p).join("steamapps")).collect();
    if dirs.is_empty() {
        dirs.push(main);
    }
    dirs.retain(|d| d.is_dir());
    dirs.truncate(16);
    let mut hs = Vec::new();
    for d in &dirs {
        let w = crate::wide::to_wide_z(&d.to_string_lossy());
        // SAFETY: the path lives for the call; the handles are used on this thread until the program ends.
        if let Ok(h) = unsafe { FindFirstChangeNotificationW(PCWSTR(w.as_ptr()), false, FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE) } {
            hs.push(h);
        }
    }
    if hs.is_empty() {
        return;
    }
    let all: Vec<HANDLE> = hs.iter().map(|h| HANDLE(h.0)).collect();
    let mut t = Games::default();
    t.look(&games(&dirs), 0);
    let mut running = false;
    loop {
        // SAFETY: valid change handles, at most 16.
        let r = unsafe { WaitForMultipleObjects(&all, false, if running { 2000 } else { INFINITE }) };
        if r != WAIT_TIMEOUT {
            let i = r.0.wrapping_sub(WAIT_OBJECT_0.0) as usize;
            // SAFETY: as above.
            if hs.get(i).is_none_or(|h| unsafe { FindNextChangeNotification(*h) }.is_err()) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(300));
        }
        // SAFETY: no arguments.
        let now = unsafe { GetTickCount64() };
        let news = t.look(&games(&dirs), now);
        let state = t.now(now);
        running = state.is_some();
        if !ON.load(Ordering::Relaxed) {
            island_host::retract(ID_STEAM);
            continue;
        }
        let mut alert = None;
        let mut act = None;
        for n in news {
            match n {
                News::Started(name) => alert = Some(format!("Downloading: {name}")),
                News::Finished(name) => {
                    alert = Some(format!("Downloaded: {name}"));
                    act = Some(
                        Activity::new(ID_STEAM, "Steam", name)
                            .category(ActivityCategory::Transfer)
                            .priority(ActivityPriority::Low)
                            .state(ActivityState::Completed)
                            .subtitle("Download finished")
                            .transient_ms(DONE_MS)
                            .action("open", "Open"),
                    );
                }
                News::Stopped => island_host::retract(ID_STEAM),
            }
        }
        if let Some((g, n, part)) = state {
            GAME.store(g.id, Ordering::Relaxed);
            act = Some(
                Activity::new(ID_STEAM, "Steam", g.name)
                    .category(ActivityCategory::Transfer)
                    .state(if n.paused { ActivityState::Paused } else { ActivityState::Running })
                    .subtitle(if n.paused { "Paused".to_string() } else { line(&n, Some(part)) })
                    .progress(part),
            );
        } else if act.is_none() {
            island_host::retract(ID_STEAM);
        }
        if act.is_some() || alert.is_some() {
            island_host::publish(act, alert.map(|a| (a, 0xE896, false, 3500)));
        }
    }
}

fn watch() {
    let Some(dir) = folder() else { return };
    let w = crate::wide::to_wide_z(&dir.to_string_lossy());
    // SAFETY: the path lives for the call; the handle is used on this thread until the program ends.
    let Ok(h) = (unsafe { FindFirstChangeNotificationW(PCWSTR(w.as_ptr()), false, FILE_NOTIFY_CHANGE_FILE_NAME) }) else {
        crate::log::log("downloads: the Downloads folder can't be watched");
        return;
    };
    let mut t = Tracker::default();
    t.look(&list(&dir), 0);
    let mut running = false;
    loop {
        // SAFETY: valid change handle.
        let r = unsafe { WaitForSingleObject(HANDLE(h.0), if running { 1000 } else { INFINITE }) };
        if r == WAIT_OBJECT_0 {
            // SAFETY: as above.
            if unsafe { FindNextChangeNotification(h) }.is_err() {
                return;
            }
            // Browsers create and rename several files at once.
            std::thread::sleep(std::time::Duration::from_millis(200));
        } else if r != WAIT_TIMEOUT {
            return;
        }
        // SAFETY: no arguments.
        let now = unsafe { GetTickCount64() };
        let news = t.look(&list(&dir), now);
        let state = t.now(now);
        running = state.is_some();
        if !ON.load(Ordering::Relaxed) {
            island_host::retract(ID);
            continue;
        }
        put(&NOW, state.clone());
        let mut alert = None;
        let mut done = None;
        for n in news {
            match n {
                News::Started(name) => {
                    alert = Some(if name.is_empty() { "Download started".to_string() } else { format!("Downloading: {name}") });
                }
                News::Finished(name) => {
                    alert = Some(format!("Downloaded: {name}"));
                    done = Some(name);
                }
                News::Stopped => {
                    if state.is_none() {
                        island_host::retract(ID);
                    }
                }
            }
        }
        let act = if let Some(s) = &state {
            put(&TARGET, Some(dir.join(&s.file)));
            let title = match (s.count, s.name.is_empty()) {
                (1, true) => "Download".to_string(),
                (1, false) => s.name.clone(),
                (n, _) => format!("{n} downloads"),
            };
            Some(
                Activity::new(ID, "Downloads", title)
                    .category(ActivityCategory::Transfer)
                    .state(if s.paused { ActivityState::Paused } else { ActivityState::Running })
                    .subtitle(if s.paused { "Paused".to_string() } else { line(s, None) })
                    .action("show", "Show in folder"),
            )
        } else {
            done.map(|name| {
                put(&TARGET, Some(dir.join(&name)));
                Activity::new(ID, "Downloads", name)
                    .category(ActivityCategory::Transfer)
                    .priority(ActivityPriority::Low)
                    .state(ActivityState::Completed)
                    .subtitle("Download finished")
                    .transient_ms(DONE_MS)
                    .action("open", "Open")
                    .action("show", "Show in folder")
            })
        };
        if act.is_some() || alert.is_some() {
            island_host::publish(act, alert.map(|a| (a, 0xE896, false, 3500)));
        }
    }
}

/// Program behind a window: (file name without `.exe`, name to show). Asked once per window. UI thread.
fn owner(h: HWND) -> (String, String) {
    OWNER.with_borrow_mut(|m| {
        if m.len() > 64 {
            m.clear();
        }
        m.entry(h.0 as isize)
            .or_insert_with(|| {
                let mut pid = 0;
                // SAFETY: only asks for the owner of a window.
                unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
                let exe = PathBuf::from(super::compat::program_path(pid));
                let stem = exe.file_stem().map(|s| s.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
                (stem, super::compat::app_name_of(pid))
            })
            .clone()
    })
}

/// UI thread, before the notch is drawn: add what the browser says about its progress.
pub fn add_percent() {
    let Some(n) = NOW.lock().ok().and_then(|g| g.clone()) else { return };
    let all = super::compat::all_progress();
    let Some(v) = all.into_iter().find(|(h, ..)| LOADERS.contains(&owner(*h).0.as_str())).map(|(_, _, v)| v) else { return };
    island_host::change(ID, |a| {
        a.progress = Some(v);
        if !n.paused {
            a.subtitle = line(&n, Some(v));
        }
    });
}

/// UI thread: some program changed the progress on its taskbar button. Browsers, Steam and AetherRS have their own way.
pub fn progress_changed() {
    let other = super::compat::all_progress().into_iter().filter(|(_, _, v)| *v < 1.0).find_map(|(h, st, v)| {
        let (exe, name) = owner(h);
        let own = exe.is_empty() || exe.starts_with("aether") || exe.starts_with("steam") || LOADERS.contains(&exe.as_str());
        (!own).then_some((name, st, v))
    });
    match other.filter(|_| ON.load(Ordering::Relaxed)) {
        Some((name, st, v)) => island_host::publish(
            Some(
                Activity::new(ID_OTHER, name.clone(), name)
                    .category(ActivityCategory::Transfer)
                    .priority(ActivityPriority::Low)
                    .state(if st == super::compat::TBPF_PAUSED { ActivityState::Paused } else { ActivityState::Running })
                    .subtitle(if st == super::compat::TBPF_PAUSED { "Paused" } else { "In progress" })
                    .progress(v),
            ),
            None,
        ),
        None => island_host::retract(ID_OTHER),
    }
}

/// Is this one of ours, with buttons that `act` understands?
pub fn ours(id: &str) -> bool {
    id == ID || id == ID_STEAM
}

/// A button of the card. Starting programs never happens on the drawing thread.
pub fn act(id: &str, what: &str) {
    if id == ID_STEAM {
        super::hotkeys::start_aside(&format!("steam://rungameid/{}", GAME.load(Ordering::Relaxed)), None, None);
        return;
    }
    let Some(p) = TARGET.lock().ok().and_then(|g| g.clone()) else { return };
    let dir = p.parent().map(|d| d.to_string_lossy().into_owned());
    if what == "open" {
        super::hotkeys::start_aside(&p.to_string_lossy(), None, dir);
    } else {
        let files = crate::ini::install_dir().join("aetherfiles.exe");
        super::hotkeys::start_aside(&files.to_string_lossy(), Some(format!("/select,\"{}\"", p.display())), dir);
    }
}

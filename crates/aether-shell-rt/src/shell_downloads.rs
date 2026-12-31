//! Downloads in the notch: name, speed and percentage while they run, and "Open" when they are done.
//!
//! Steam's downloads come from its own game files, and any other program that shows progress on its taskbar button
//! appears with its name and percentage.
//!
//! One thread waits for a change in the Downloads folder and costs nothing until then. Only while something is being
//! downloaded does it look once a second. The percentage is the one browsers report for their taskbar button.

use aether_core::few::SortFew;
use std::os::windows::fs::MetadataExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use aether_island_sdk::{Activity, ActivityCategory, ActivityPriority, ActivityState};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HANDLE, HWND, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::Storage::FileSystem::{
    FindCloseChangeNotification, FindFirstChangeNotificationW, FindNextChangeNotification, FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE,
};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::System::Threading::{WaitForMultipleObjects, INFINITE};
use windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;
use windows::Win32::UI::Shell::{FOLDERID_Downloads, SHGetKnownFolderPath, KNOWN_FOLDER_FLAG};

use aether_core::background::{Background, Stop};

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

/// Tells when something in a folder changes.
struct Changes(HANDLE);

impl Drop for Changes {
    fn drop(&mut self) {
        // SAFETY: opened by `watch` or `watch_steam`, which end here.
        let _ = unsafe { FindCloseChangeNotification(self.0) };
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

/// The threads that watch the Downloads folder and Steam.
static RUNS: Mutex<Vec<Background>> = Mutex::new(Vec::new());

/// Watches while the notch is there and `[shell] notchdownloads` is on. Called whenever one of the two changed.
pub fn follow(notch: bool) {
    let mut runs = RUNS.lock().unwrap_or_else(|e| e.into_inner());
    if !(notch && ON.load(Ordering::Relaxed)) {
        runs.clear();
    } else if runs.is_empty() {
        runs.extend(Background::start("aether-downloads", 256 * 1024, |stop| {
            watch(&stop);
            put(&NOW, None);
            island_host::retract(ID);
        }));
        if crate::reg::get_string(r"Software\Valve\Steam", "SteamPath").is_some() {
            runs.extend(Background::start("aether-steam", 256 * 1024, |stop| {
                watch_steam(&stop);
                put(&STEAM, None);
                island_host::retract(ID_STEAM);
            }));
        }
    }
}

fn games(dirs: &[PathBuf]) -> Vec<Game> {
    let files = dirs.iter().filter_map(|d| std::fs::read_dir(d).ok()).flat_map(|r| r.flatten());
    files
        .filter(|e| e.file_name().to_string_lossy().starts_with("appmanifest_"))
        .filter_map(|e| game(&String::from_utf8_lossy(&std::fs::read(e.path()).ok()?)))
        .collect()
}

fn watch_steam(stop: &Stop) {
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
        // SAFETY: the path lives for the call; `Changes` closes the handles.
        if let Ok(h) = unsafe { FindFirstChangeNotificationW(PCWSTR(w.as_ptr()), false, FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE) } {
            hs.push(Changes(h));
        }
    }
    if hs.is_empty() {
        return;
    }
    let all: Vec<HANDLE> = hs.iter().map(|h| h.0).chain([stop.handle()]).collect();
    let mut t = Games::default();
    t.look(&games(&dirs), 0);
    let mut running = false;
    loop {
        // SAFETY: valid handles: at most 16 for changes, and the one of the owner.
        let r = unsafe { WaitForMultipleObjects(&all, false, if running { 2000 } else { INFINITE }) };
        if r != WAIT_TIMEOUT {
            let i = r.0.wrapping_sub(WAIT_OBJECT_0.0) as usize;
            // SAFETY: as above.
            if hs.get(i).is_none_or(|h| unsafe { FindNextChangeNotification(h.0) }.is_err()) {
                return;
            }
            if stop.wait(300) {
                return;
            }
        }
        // SAFETY: no arguments.
        let now = unsafe { GetTickCount64() };
        let news = t.look(&games(&dirs), now);
        let state = t.now(now);
        running = state.is_some();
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
        put(&STEAM, state.clone().map(|(g, n, part)| (g.name, n, part)));
        if let (Some((_, n, _)), Ok(None)) = (&state, NOW.lock().map(|g| g.clone())) {
            note_speed(n.speed);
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

fn watch(stop: &Stop) {
    let Some(dir) = folder() else { return };
    let w = crate::wide::to_wide_z(&dir.to_string_lossy());
    // SAFETY: the path lives for the call; `Changes` closes the handle.
    let Ok(h) = (unsafe { FindFirstChangeNotificationW(PCWSTR(w.as_ptr()), false, FILE_NOTIFY_CHANGE_FILE_NAME) }) else {
        crate::log::log("downloads: the Downloads folder can't be watched");
        return;
    };
    let h = Changes(h);
    let mut t = Tracker::default();
    t.look(&list(&dir), 0);
    let mut running = false;
    loop {
        // SAFETY: valid handles.
        let r = unsafe { WaitForMultipleObjects(&[h.0, stop.handle()], false, if running { 1000 } else { INFINITE }) };
        if r == WAIT_OBJECT_0 {
            // SAFETY: as above.
            if unsafe { FindNextChangeNotification(h.0) }.is_err() {
                return;
            }
            // Browsers create and rename several files at once.
            if stop.wait(200) {
                return;
            }
        } else if r != WAIT_TIMEOUT {
            return;
        }
        // SAFETY: no arguments.
        let now = unsafe { GetTickCount64() };
        let news = t.look(&list(&dir), now);
        let state = t.now(now);
        running = state.is_some();
        put(&NOW, state.clone());
        if let Some(s) = &state {
            note_speed(s.speed + STEAM.lock().map_or(0.0, |g| g.as_ref().map_or(0.0, |s| s.1.speed)));
        }
        let mut alert = None;
        let mut done = None;
        for n in news {
            match n {
                News::Started(name) => {
                    alert = Some(if name.is_empty() { "Download started".to_string() } else { format!("Downloading: {name}") });
                }
                News::Finished(name) => {
                    if let Ok(mut d) = DISMISSED.lock() {
                        let name = name.to_ascii_lowercase();
                        d.retain(|n| *n != name);
                    }
                    alert = Some(format!("Downloaded: {name}"));
                    done = Some(name);
                    look_finished();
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
                let exe = PathBuf::from(super::hooks::program_path(pid));
                let stem = exe.file_stem().map(|s| s.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
                (stem, super::hooks::app_name_of(pid))
            })
            .clone()
    })
}

/// UI thread, before the notch is drawn: add what the browser says about its progress.
pub fn add_percent() {
    let Some(n) = NOW.lock().ok().and_then(|g| g.clone()) else { return };
    let all = super::hooks::all_progress();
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
    let other = super::hooks::all_progress().into_iter().filter(|(_, _, v)| *v < 1.0).find_map(|(h, st, v)| {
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
                    .state(if st == super::hooks::TBPF_PAUSED { ActivityState::Paused } else { ActivityState::Running })
                    .subtitle(if st == super::hooks::TBPF_PAUSED { "Paused" } else { "In progress" })
                    .progress(v),
            ),
            None,
        ),
        None => island_host::retract(ID_OTHER),
    }
}

// ---------------------------------------------------------------- the page in the notch

/// Something that is being downloaded.
pub struct Run {
    pub name: String,
    /// Size, speed, and time left.
    pub line: String,
    /// 0..1 when the program says it.
    pub part: Option<f32>,
    pub speed: f64,
    pub paused: bool,
    /// The program that downloads it.
    pub source: String,
    /// Where it lands; empty for a program that doesn't say.
    file: String,
}

/// A finished file of the Downloads folder.
#[derive(Clone)]
pub struct Done {
    pub name: String,
    pub size: u64,
    pub when: String,
    /// The website it came from, as the browser has written it to the file.
    pub source: String,
}

type SteamNow = Option<(String, Now, f32)>;
static STEAM: Mutex<SteamNow> = Mutex::new(None);
static DONE: Mutex<Vec<Done>> = Mutex::new(Vec::new());
/// Lowercase file names dismissed from the Notch Downloads list (never deletes files on disk).
static DISMISSED: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn dismiss(done: &[Done]) {
    let mut hidden = DISMISSED.lock().unwrap_or_else(|e| e.into_inner());
    for name in done.iter().map(|d| d.name.to_ascii_lowercase()) {
        if !hidden.contains(&name) {
            hidden.push(name);
        }
    }
}
/// Bytes per second, the newest last; at most a minute.
static SPEEDS: Mutex<std::collections::VecDeque<f32>> = Mutex::new(std::collections::VecDeque::new());
const MOST_DONE: usize = 8;

fn note_speed(v: f64) {
    let mut s = SPEEDS.lock().unwrap_or_else(|e| e.into_inner());
    s.push_back(v as f32);
    while s.len() > 60 {
        s.pop_front();
    }
}

/// What runs now, and the speed of the last minute. UI thread.
pub fn running() -> (Vec<Run>, Vec<f32>) {
    let mut out = Vec::new();
    let all = super::hooks::all_progress();
    if let Some(n) = NOW.lock().ok().and_then(|g| g.clone()) {
        let by = all.iter().find(|(h, ..)| LOADERS.contains(&owner(*h).0.as_str())).map(|(h, _, v)| (owner(*h).1, *v));
        let part = by.as_ref().map(|b| b.1);
        let name = match (n.count, n.name.is_empty()) {
            (1, true) => crate::lang::tr("Download").into_owned(),
            (1, false) => n.name.clone(),
            (c, _) => crate::lang::tr(&format!("{c} downloads")).into_owned(),
        };
        let line = if n.paused { crate::lang::tr("Paused").into_owned() } else { line(&n, part) };
        out.push(Run { name, line, part, speed: n.speed, paused: n.paused, source: by.map(|b| b.0).unwrap_or_default(), file: n.file });
    }
    if let Some((name, n, part)) = STEAM.lock().ok().and_then(|g| g.clone()) {
        let line = if n.paused { crate::lang::tr("Paused").into_owned() } else { line(&n, Some(part)) };
        out.push(Run { name, line, part: Some(part), speed: n.speed, paused: n.paused, source: "Steam".into(), file: String::new() });
    }
    for (h, st, v) in all.into_iter().filter(|(_, _, v)| *v < 1.0) {
        let (exe, name) = owner(h);
        if exe.is_empty() || exe.starts_with("aether") || exe.starts_with("steam") || LOADERS.contains(&exe.as_str()) {
            continue;
        }
        let paused = st == super::hooks::TBPF_PAUSED;
        let line = crate::lang::tr(if paused { "Paused" } else { "In progress" }).into_owned();
        out.push(Run { name, line, part: Some(v), speed: 0.0, paused, source: String::new(), file: String::new() });
    }
    let speeds = if out.is_empty() { Vec::new() } else { SPEEDS.lock().map(|s| s.iter().copied().collect()).unwrap_or_default() };
    (out, speeds)
}

pub fn finished() -> Vec<Done> {
    DONE.lock().map(|d| d.clone()).unwrap_or_default()
}

/// Remove one finished item from the Notch Downloads list without deleting the file on disk.
pub fn dismiss_finished(i: usize) {
    let removed = DONE.lock().ok().and_then(|mut v| (i < v.len()).then(|| v.remove(i)));
    if let Some(d) = removed {
        dismiss(&[d]);
        super::island_host::redraw();
    }
}

/// Clear all currently shown finished items from the Notch Downloads list without deleting files on disk.
pub fn clear_finished() {
    let drained: Vec<Done> = DONE.lock().map(|mut v| std::mem::take(&mut *v)).unwrap_or_default();
    if !drained.is_empty() {
        dismiss(&drained);
        super::island_host::redraw();
    }
}

/// The website in the mark that browsers put on a file (`[ZoneTransfer]`): only its name, never the whole address.
pub fn source_of(mark: &str) -> String {
    let of = |key: &str| mark.lines().find_map(|l| l.trim().strip_prefix(key));
    let Some(url) = of("ReferrerUrl=").or_else(|| of("HostUrl=")) else { return String::new() };
    let host = url.split_once("://").map_or("", |(_, r)| r).split(['/', '?', '#']).next().unwrap_or("");
    let host = host.rsplit('@').next().unwrap_or(host).split(':').next().unwrap_or("");
    host.strip_prefix("www.").unwrap_or(host).to_string()
}

fn age(t: std::time::SystemTime) -> String {
    let min = t.elapsed().map_or(0, |d| d.as_secs() / 60);
    let s = match min {
        0 => "just now".to_string(),
        1..=59 => format!("{min}m ago"),
        60..=1439 => format!("{}h ago", min / 60),
        1440..=2879 => "Yesterday".to_string(),
        _ => format!("{} days ago", min / 1440),
    };
    crate::lang::tr(&s).into_owned()
}

/// Read the newest finished files in the background; the notch is drawn again when they are known.
pub fn look_finished() {
    aether_core::background::aside("downloads-done", || {
        let Some(dir) = folder() else { return };
        let Ok(rd) = std::fs::read_dir(&dir) else { return };
        let dismissed: Vec<String> = DISMISSED.lock().map(|g| g.clone()).unwrap_or_default();
        let mut all: Vec<(std::time::SystemTime, String, u64)> = rd
            .flatten()
            .filter_map(|e| {
                let m = e.metadata().ok().filter(|m| m.is_file())?;
                let name = e.file_name().to_string_lossy().into_owned();
                let hidden = m.file_attributes() & 2 != 0
                    || crate::downloads::unfinished(&name)
                    || dismissed.contains(&name.to_ascii_lowercase());
                (!hidden).then_some((m.modified().ok()?, name, m.len()))
            })
            .collect();
        all.sort_few_by(|a, b| b.0.cmp(&a.0));
        let out = all
            .into_iter()
            .take(MOST_DONE)
            .map(|(t, name, size)| {
                let mark = std::fs::read(format!("{}:Zone.Identifier", dir.join(&name).display())).unwrap_or_default();
                Done { source: source_of(&String::from_utf8_lossy(&mark)), when: age(t), name, size }
            })
            .collect();
        put(&DONE, out);
        super::island_host::redraw();
    });
}

fn show_file(p: &std::path::Path) {
    let files = crate::ini::install_dir().join("aetherfiles.exe");
    let dir = p.parent().map(|d| d.to_string_lossy().into_owned());
    super::hooks::start_aside(&files.to_string_lossy(), Some(format!("/select,\"{}\"", p.display())), dir);
}

pub fn open_finished(i: usize, show: bool) {
    let (Some(dir), Some(d)) = (folder(), finished().into_iter().nth(i)) else { return };
    let p = dir.join(&d.name);
    if show {
        show_file(&p);
    } else {
        super::hooks::shell_open(&p.to_string_lossy());
    }
}

pub fn show_running(i: usize) {
    let Some(r) = running().0.into_iter().nth(i) else { return };
    match folder().filter(|_| !r.file.is_empty()) {
        Some(d) => show_file(&d.join(&r.file)),
        None if r.source == "Steam" => super::hooks::start_aside("steam://open/downloads", None, None),
        None => {}
    }
}

/// Made-up downloads for the preview pictures.
#[cfg(debug_assertions)]
pub fn sample() {
    put(&NOW, Some(Now { count: 1, name: "Annual report with all pictures 2026.pdf".into(), file: "x.part".into(), size: 412 << 20, speed: 11.4e6, paused: false }));
    put(&STEAM, Some(("Stardew Valley".into(), Now { count: 1, size: 310 << 20, speed: 6.2e6, ..Default::default() }, 0.62)));
    for i in 0..60 {
        note_speed(9.0e6 + 6.0e6 * (i as f64 / 7.0).sin() + 2.0e6 * (i as f64 / 2.3).cos());
    }
    let d = |name: &str, size: u64, when: &str, source: &str| Done { name: name.into(), size, when: when.into(), source: source.into() };
    put(&DONE, vec![d("holiday-photos.zip", 96 << 20, "12m ago", "drive.example.com"), d("Invoice 2026-12.pdf", 214 << 10, "3h ago", "mail.example.org"), d("setup-tool-x64.exe", 41 << 20, "Yesterday", "example.net"), d("notes.docx", 88 << 10, "4 days ago", "")]);
}

pub fn open_folder() {
    if let Some(d) = folder() {
        super::hooks::open_folder_window(&d.to_string_lossy());
    }
}

/// Is this one of ours, with buttons that `act` understands?
pub fn ours(id: &str) -> bool {
    id == ID || id == ID_STEAM
}

/// A button of the card. Starting programs never happens on the drawing thread.
pub fn act(id: &str, what: &str) {
    if id == ID_STEAM {
        super::hooks::start_aside(&format!("steam://rungameid/{}", GAME.load(Ordering::Relaxed)), None, None);
        return;
    }
    let Some(p) = TARGET.lock().ok().and_then(|g| g.clone()) else { return };
    let dir = p.parent().map(|d| d.to_string_lossy().into_owned());
    if what == "open" {
        super::hooks::shell_open(&p.to_string_lossy());
    } else {
        let files = crate::ini::install_dir().join("aetherfiles.exe");
        super::hooks::start_aside(&files.to_string_lossy(), Some(format!("/select,\"{}\"", p.display())), dir);
    }
}

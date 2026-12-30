//! Desktop background slideshow and Windows Spotlight in full shell mode.
//!
//! Windows' slideshow and Spotlight backgrounds (Settings > Personalization > Background) are advanced by
//! Explorer, so they stop on one picture while AetherRS is the shell. This module reads the settings Windows
//! writes and steps through the pictures for the AetherRS desktop and the glass surfaces. With `[shell] wallsync`
//! (default on) each picture also becomes the Windows wallpaper (SPI_SETDESKWALLPAPER), as with Windows' own
//! slideshow, so the Settings preview and Mica in apps match.
//!
//! Settings, written by Windows Settings or a .theme file:
//! - `HKCU\...\Explorer\Wallpapers`: `BackgroundType` (2 = slideshow, 3 = Spotlight) and
//!   `SlideshowDirectoryPath1..N`. Each folder is stored as Base64 text written backwards over a byte-reversed
//!   `[u16 length][ID list]` blob.
//! - `HKCU\Control Panel\Personalization\Desktop Slideshow`: `Interval` (ms) and `Shuffle` (0/1).
//! Spotlight uses the pictures Windows already downloaded (IrisService cache), one per day.
//!
//! The shown picture and when it appeared are kept in `HKCU\Software\AetherRS` (`SlideshowImage`,
//! `SlideshowAt`), so a restart carries on where the slideshow was. Folder scans and the wallpaper change run
//! on a worker thread; the UI thread only repaints (WM_W12_SLIDESHOW).

use crate::shell::prelude::*;

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use std::os::windows::fs::MetadataExt;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{ERROR_SUCCESS, HANDLE, HWND, LPARAM, WAIT_OBJECT_0, WPARAM};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
use windows::Win32::System::Registry::{
    RegGetValueW, RegNotifyChangeKeyValue, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER, KEY_NOTIFY,
    REG_NOTIFY_CHANGE_LAST_SET, REG_NOTIFY_CHANGE_NAME, REG_NOTIFY_FILTER, RRF_RT_REG_SZ,
};
use windows::Win32::System::Threading::{CreateEventW, WaitForMultipleObjects, INFINITE};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::SHGetPathFromIDListW;
use windows::Win32::UI::WindowsAndMessaging::{
    KillTimer, PostMessageW, SetTimer, SystemParametersInfoW, SPIF_SENDCHANGE, SPIF_UPDATEINIFILE,
    SPI_SETDESKWALLPAPER,
};

use crate::reg;
use crate::wide::{from_wide, pcw, to_wide_z};

const WALLPAPERS_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Wallpapers";
const SLIDESHOW_KEY: &str = r"Control Panel\Personalization\Desktop Slideshow";
const BACKGROUND_SLIDESHOW: u32 = 2;
const BACKGROUND_SPOTLIGHT: u32 = 3;
/// Spotlight steps once a day (also on "Next desktop background").
const SPOTLIGHT_INTERVAL_MS: u32 = 24 * 60 * 60 * 1000;
const TIMER_ID: usize = 0x5353;
/// Windows' default step (30 minutes) and a floor that keeps a bad value from repainting nonstop.
const DEFAULT_INTERVAL_MS: u32 = 30 * 60 * 1000;
const MIN_INTERVAL_MS: u32 = 10 * 1000;
const MAX_IMAGES: usize = 5000;
const MAX_DEPTH: u32 = 6;
const IMAGE_EXTS: [&str; 9] = ["jpg", "jpeg", "jfif", "png", "bmp", "gif", "tif", "tiff", "webp"];
const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
const FILE_ATTRIBUTE_SYSTEM: u32 = 0x4;
const WATCH_FILTER: REG_NOTIFY_FILTER = REG_NOTIFY_FILTER(REG_NOTIFY_CHANGE_LAST_SET.0 | REG_NOTIFY_CHANGE_NAME.0);

/// `[shell] wallsync`: the shown picture also becomes the Windows wallpaper (core_c1 load_settings).
static WALL_SYNC: AtomicBool = AtomicBool::new(true);
/// Picture shown while the slideshow runs; `None` = slideshow off (the Windows wallpaper is used).
static CURRENT: Mutex<Option<String>> = Mutex::new(None);
/// Newest request; an older worker result is dropped.
static GEN: AtomicU32 = AtomicU32::new(0);
/// Workers run one at a time.
static WORK: Mutex<()> = Mutex::new(());
/// Windows wallpaper value seen by the last worker (`None` before the first one).
static LAST_WALL: Mutex<Option<String>> = Mutex::new(None);
/// Last logged state, so the log only shows changes.
static NOTE: Mutex<String> = Mutex::new(String::new());

pub fn wall_sync() -> bool {
    WALL_SYNC.load(Ordering::Relaxed)
}

pub fn set_wall_sync(on: bool) {
    WALL_SYNC.store(on, Ordering::Relaxed);
}

/// Picture the slideshow shows now (any thread). `None` when the slideshow is off.
pub fn slideshow_current() -> Option<String> {
    CURRENT.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Re-read the slideshow settings and folders (settings changed, Explorer left). Any thread.
pub fn slideshow_refresh() {
    start(false);
}

/// The hidden Explorer left: it may have rewritten the wallpaper value itself (its own slideshow, Settings),
/// so that change is recorded, not treated as a picture set by an app.
pub fn slideshow_after_explorer() {
    *LAST_WALL.lock().unwrap_or_else(|e| e.into_inner()) = None;
    start(false);
}

/// Once at shell start: first refresh, then follow setting changes that come without WM_SETTINGCHANGE
/// (interval, shuffle, folders).
pub fn slideshow_start() {
    slideshow_refresh();
    let _ = std::thread::Builder::new().name("slideshow-watch".into()).spawn(watch_settings);
}

fn watch_settings() {
    let mut keys: Vec<(HKEY, bool)> = Vec::new();
    for (path, subtree) in [(WALLPAPERS_KEY, false), (r"Control Panel\Personalization", true)] {
        let p = to_wide_z(path);
        let mut k = HKEY::default();
        // SAFETY: p ends in NUL; the key stays open for the life of the shell.
        if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, pcw(&p), None, KEY_NOTIFY, &mut k) } == ERROR_SUCCESS {
            keys.push((k, subtree));
        }
    }
    let mut events: Vec<HANDLE> = Vec::new();
    for &(k, subtree) in &keys {
        // SAFETY: auto-reset event, kept for the life of the shell.
        let Ok(ev) = (unsafe { CreateEventW(None, false, false, PCWSTR::null()) }) else { return };
        // SAFETY: k is an open key; the event is valid; this thread stays alive so the request stays armed.
        if unsafe { RegNotifyChangeKeyValue(k, subtree, WATCH_FILTER, Some(ev), true) } != ERROR_SUCCESS {
            return;
        }
        events.push(ev);
    }
    if events.is_empty() {
        return;
    }
    loop {
        // SAFETY: events are valid handles owned by this thread.
        let r = unsafe { WaitForMultipleObjects(&events, false, INFINITE) }.0;
        let i = r.wrapping_sub(WAIT_OBJECT_0.0) as usize;
        if i >= events.len() {
            return;
        }
        // Settings writes several values in a row: let them land, then read once.
        std::thread::sleep(std::time::Duration::from_millis(400));
        // SAFETY: re-arm the one-shot request that fired.
        let _ = unsafe { RegNotifyChangeKeyValue(keys[i].0, keys[i].1, WATCH_FILTER, Some(events[i]), true) };
        start(false);
    }
}

/// "Next desktop background" on the desktop menu.
pub fn slideshow_next() {
    start(true);
}

/// One picture was chosen on the AetherRS desktop menu. Windows then switches the background type to
/// "Picture" (from slideshow, solid color, or Spotlight); the slideshow stops before the desktop repaints. UI thread.
pub fn slideshow_choose_picture() {
    if reg::get_dword(WALLPAPERS_KEY, "BackgroundType").is_some_and(|t| t != 0) {
        reg::set_dword(WALLPAPERS_KEY, "BackgroundType", 0);
    }
    GEN.fetch_add(1, Ordering::SeqCst); // drop a worker result that is still on its way
    *CURRENT.lock().unwrap_or_else(|e| e.into_inner()) = None;
    // SAFETY: KillTimer on our own message window.
    let _ = unsafe { KillTimer(Some(MSG.get()), TIMER_ID) };
    note("off (a picture was chosen)");
}

/// Worker result on the UI thread: schedule the next step and repaint when the picture changed.
pub fn slideshow_on_message(wp: WPARAM, lp: LPARAM) {
    let m = MSG.get();
    let delay = lp.0.clamp(0, i32::MAX as isize) as u32;
    // SAFETY: timer on our own message window with a callback; SetTimer replaces a running one.
    unsafe {
        if delay == 0 {
            let _ = KillTimer(Some(m), TIMER_ID);
        } else {
            SetTimer(Some(m), TIMER_ID, delay, Some(slideshow_tick));
        }
    }
    if wp.0 != 0 {
        let shown = slideshow_current();
        let name = shown.as_deref().map_or("the Windows wallpaper", |p| p.rsplit('\\').next().unwrap_or(p));
        log(&format!("slideshow: desktop shows {name}"));
        desk_wall_load();
        mica_reload_wallpaper_if_changed(true, true);
    }
}

unsafe extern "system" fn slideshow_tick(h: HWND, _m: u32, id: usize, _t: u32) {
    // SAFETY: one-shot: the worker result sets the next timer.
    let _ = unsafe { KillTimer(Some(h), id) };
    start(true);
}

fn start(advance: bool) {
    if !SHELL_MODE.get() {
        return; // Explorer is the shell and runs Windows' own slideshow
    }
    let gen = GEN.fetch_add(1, Ordering::SeqCst).wrapping_add(1);
    let _ = std::thread::Builder::new().name("slideshow".into()).spawn(move || work(gen, advance));
}

fn work(gen: u32, advance: bool) {
    let _busy = WORK.lock().unwrap_or_else(|e| e.into_inner());
    if GEN.load(Ordering::SeqCst) != gen {
        return; // a newer request runs next
    }
    // SAFETY: COM for the shell ID-list lookup on this worker thread; balanced below.
    let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
    let plan = plan(advance);
    if com {
        // SAFETY: pairs with the successful CoInitializeEx above.
        unsafe { CoUninitialize() };
    }
    if GEN.load(Ordering::SeqCst) != gen {
        return;
    }
    let (image, delay) = match plan {
        Some(p) => {
            if let Some(at) = p.shown_at {
                reg::set_string(reg::OUR_KEY, "SlideshowImage", &p.image);
                reg::set_our_dword("SlideshowAt", at);
            }
            (Some(p.image), p.delay_ms)
        }
        None => (None, 0),
    };
    let changed = {
        let mut cur = CURRENT.lock().unwrap_or_else(|e| e.into_inner());
        let changed = *cur != image;
        *cur = image;
        changed
    };
    let m = MSG.get();
    if !m.0.is_null() {
        // SAFETY: posting to our own message window; WPARAM/LPARAM carry plain numbers.
        let _ = unsafe { PostMessageW(Some(m), WM_W12_SLIDESHOW, WPARAM(changed as usize), LPARAM(delay as isize)) };
    }
    if let Some(img) = slideshow_current() {
        if WALL_SYNC.load(Ordering::Relaxed) {
            sync_windows_wallpaper(&img);
        }
    }
}

/// Make the shown picture the Windows wallpaper too (Settings preview, Mica in apps, Explorer later), as
/// Windows' own slideshow does. Skipped while the hidden Explorer is up: it runs its own slideshow then.
fn sync_windows_wallpaper(image: &str) {
    if explorer_up() || !is_image(Path::new(image)) {
        return;
    }
    let cur = reg::get_string(r"Control Panel\Desktop", "WallPaper").unwrap_or_default();
    if same_path(&cur, image) {
        return;
    }
    // Our own change: the next check must not read it as a picture set by an app.
    *LAST_WALL.lock().unwrap_or_else(|e| e.into_inner()) = Some(image.to_string());
    let mut w = to_wide_z(image);
    // SAFETY: w ends in NUL and outlives the call. Runs on the worker: the change broadcast can take a while.
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_SETDESKWALLPAPER,
            0,
            Some(w.as_mut_ptr() as *mut std::ffi::c_void),
            SPIF_UPDATEINIFILE | SPIF_SENDCHANGE,
        )
    }
    .is_ok();
    if !ok {
        log("slideshow: could not set the Windows wallpaper");
    }
}

struct Plan {
    image: String,
    delay_ms: u32,
    /// Set when the picture changed: save it with this time (Unix seconds).
    shown_at: Option<u32>,
}

fn plan(advance: bool) -> Option<Plan> {
    let new_wall = wallpaper_changed(); // always, so the baseline stays current
    let (images, interval_ms, shuffle) = match reg::get_dword(WALLPAPERS_KEY, "BackgroundType") {
        Some(BACKGROUND_SLIDESHOW) => {
            let (folders, unreadable) = slideshow_folders();
            if folders.is_empty() {
                note("off (no slideshow folder could be read)");
                return None;
            }
            let images = scan(&folders);
            if images.is_empty() {
                note("off (the slideshow folders have no pictures)");
                return None;
            }
            let interval_ms = match reg::get_dword(SLIDESHOW_KEY, "Interval") {
                Some(v) if v > 0 => v,
                _ => DEFAULT_INTERVAL_MS,
            }
            .clamp(MIN_INTERVAL_MS, i32::MAX as u32);
            let shuffle = reg::get_dword(SLIDESHOW_KEY, "Shuffle").unwrap_or(0) != 0;
            let skipped = if unreadable > 0 { format!(", {unreadable} folder(s) skipped") } else { String::new() };
            note(&format!(
                "on: {} picture(s) in {} folder(s){skipped}, every {} s, {}",
                images.len(),
                folders.len(),
                interval_ms / 1000,
                if shuffle { "shuffled" } else { "in order" }
            ));
            (images, interval_ms, shuffle)
        }
        Some(BACKGROUND_SPOTLIGHT) => {
            let images = spotlight_images();
            if images.is_empty() {
                note("off (Windows Spotlight has no downloaded pictures yet)");
                return None;
            }
            note(&format!("Spotlight on: {} picture(s), every {} h", images.len(), SPOTLIGHT_INTERVAL_MS / 3_600_000));
            (images, SPOTLIGHT_INTERVAL_MS, false)
        }
        _ => {
            note("off (the background is a picture or a solid color)");
            return None;
        }
    };
    if let Some(w) = new_wall {
        if !images.iter().any(|p| same_path(p, &w)) {
            // An app (photo viewer, browser) set one picture: Windows then shows it and switches to "Picture".
            reg::set_dword(WALLPAPERS_KEY, "BackgroundType", 0);
            note("off (an app set a picture as the background)");
            return None;
        }
    }

    let saved = reg::get_string(reg::OUR_KEY, "SlideshowImage").unwrap_or_default();
    let at = reg::our_dword("SlideshowAt");
    let now = now_secs();
    let cur = images.iter().position(|p| same_path(p, &saved));
    if let Some(i) = cur {
        let elapsed_ms = (u64::from(now.saturating_sub(at)) * 1000).min(u64::from(u32::MAX)) as u32;
        if !advance && at <= now && elapsed_ms < interval_ms {
            return Some(Plan { image: images[i].clone(), delay_ms: interval_ms - elapsed_ms, shown_at: None });
        }
    }
    let next = pick_next(images.len(), cur, shuffle);
    Some(Plan { image: images[next].clone(), delay_ms: interval_ms, shown_at: Some(now) })
}

/// The Windows wallpaper changed to a real picture since the last check (not Windows' own copy and not set by
/// this module): the new path. The first check only records the value. While the hidden Explorer is up, it
/// handles this itself.
fn wallpaper_changed() -> Option<String> {
    let wall = reg::get_string(r"Control Panel\Desktop", "WallPaper").unwrap_or_default();
    let prev = LAST_WALL.lock().unwrap_or_else(|e| e.into_inner()).replace(wall.clone())?;
    let changed = !wall.is_empty()
        && !same_path(&prev, &wall)
        && !wall.to_lowercase().ends_with(r"\themes\transcodedwallpaper")
        && Path::new(&wall).is_file()
        && !explorer_up();
    changed.then_some(wall)
}

/// Windows Spotlight desktop pictures already downloaded by Windows (landscape only), oldest first. The
/// desktop set lives in IrisService; the lock screen set (ContentDeliveryManager) is the fallback.
fn spotlight_images() -> Vec<String> {
    let Ok(local) = std::env::var("LOCALAPPDATA") else { return Vec::new() };
    let iris = format!(r"{local}\Packages\MicrosoftWindows.Client.CBS_cw5n1h2txyewy\LocalCache\Microsoft\IrisService");
    let mut out = Vec::new();
    scan_dir(Path::new(&iris), 1, &mut out);
    out.retain(|p| jpeg_size(Path::new(p)).is_some_and(|(w, h)| w > h && w >= 1280));
    if out.is_empty() {
        let assets =
            format!(r"{local}\Packages\Microsoft.Windows.ContentDeliveryManager_cw5n1h2txyewy\LocalState\Assets");
        if let Ok(rd) = std::fs::read_dir(&assets) {
            for e in rd.flatten() {
                let p = e.path();
                let big = e.metadata().is_ok_and(|m| m.is_file() && m.len() > 100 * 1024);
                if big && jpeg_size(&p).is_some_and(|(w, h)| w > h && w >= 1280) {
                    if let Some(s) = p.to_str() {
                        out.push(s.to_string());
                    }
                }
            }
        }
    }
    out.sort_by_cached_key(|p| p.to_lowercase()); // IrisService names are timestamps
    out
}

/// Width and height from a JPEG's frame header (first 512 KB). `None` when the file is not a JPEG.
fn jpeg_size(p: &Path) -> Option<(u32, u32)> {
    use std::io::Read;
    let mut d = Vec::new();
    std::fs::File::open(p).ok()?.take(512 * 1024).read_to_end(&mut d).ok()?;
    if d.len() < 4 || d[0] != 0xFF || d[1] != 0xD8 {
        return None;
    }
    let mut i = 2usize;
    while i + 9 < d.len() {
        if d[i] != 0xFF {
            i += 1;
            continue;
        }
        let m = d[i + 1];
        if m == 0xFF || m == 0x01 || (0xD0..=0xD8).contains(&m) {
            i += if m == 0xFF { 1 } else { 2 };
            continue;
        }
        let len = usize::from(u16::from_be_bytes([d[i + 2], d[i + 3]]));
        if matches!(m, 0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF) {
            let h = u32::from(u16::from_be_bytes([d[i + 5], d[i + 6]]));
            let w = u32::from(u16::from_be_bytes([d[i + 7], d[i + 8]]));
            return (w > 0 && h > 0).then_some((w, h));
        }
        i += 2 + len;
    }
    None
}

fn note(s: &str) {
    let mut last = NOTE.lock().unwrap_or_else(|e| e.into_inner());
    if *last != s {
        *last = s.to_string();
        log(&format!("slideshow: {s}"));
    }
}

fn now_secs() -> u32 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs().min(u64::from(u32::MAX)) as u32)
}

fn same_path(a: &str, b: &str) -> bool {
    !a.is_empty() && a.to_lowercase() == b.to_lowercase()
}

/// In order: the picture after the current one. Shuffled: any picture except the current one.
fn pick_next(n: usize, cur: Option<usize>, shuffle: bool) -> usize {
    if n <= 1 {
        return 0;
    }
    if !shuffle {
        return cur.map_or(0, |i| (i + 1) % n);
    }
    let Some(c) = cur else { return rand_below(n) };
    let r = rand_below(n - 1);
    if r >= c {
        r + 1
    } else {
        r
    }
}

fn rand_below(n: usize) -> usize {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
    let mut x = nanos ^ (u64::from(std::process::id()) << 32) | 1;
    for _ in 0..4 {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
    }
    (x % n as u64) as usize
}

// ---------------------------------------------------------------- folders

/// Slideshow folders that resolve to a file system path, plus how many could not be read.
fn slideshow_folders() -> (Vec<String>, usize) {
    let mut out: Vec<String> = Vec::new();
    let mut unreadable = 0;
    for i in 1..=32 {
        let Some(enc) = read_sz(WALLPAPERS_KEY, &format!("SlideshowDirectoryPath{i}")) else { break };
        match decode_folder(&enc) {
            Some(p) if Path::new(&p).is_dir() => {
                if !out.iter().any(|q| same_path(q, &p)) {
                    out.push(p);
                }
            }
            _ => unreadable += 1,
        }
    }
    (out, unreadable)
}

/// REG_SZ of any length from HKCU (reg::get_string stops at 1024 characters).
fn read_sz(subkey: &str, name: &str) -> Option<String> {
    let sub = to_wide_z(subkey);
    let nm = to_wide_z(name);
    let mut cb = 0u32;
    // SAFETY: size query only; both names end in NUL.
    let rc = unsafe { RegGetValueW(HKEY_CURRENT_USER, pcw(&sub), pcw(&nm), RRF_RT_REG_SZ, None, None, Some(&mut cb)) };
    if rc != ERROR_SUCCESS || cb < 2 || cb > 64 * 1024 {
        return None;
    }
    let mut buf = vec![0u16; cb as usize / 2 + 1];
    let mut cb2 = (buf.len() * 2) as u32;
    // SAFETY: buf holds cb2 bytes.
    let rc = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            pcw(&sub),
            pcw(&nm),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr() as *mut std::ffi::c_void),
            Some(&mut cb2),
        )
    };
    if rc != ERROR_SUCCESS {
        return None;
    }
    let n = (cb2 as usize / 2).min(buf.len());
    Some(from_wide(&buf[..n]))
}

/// Encoded slideshow folder -> file system path. Text reversed, the first `len % 4` characters dropped,
/// Base64-decoded, bytes reversed: `[u16 length][ID list]`.
fn decode_folder(enc: &str) -> Option<String> {
    let rev: Vec<u8> = enc.trim().bytes().rev().collect();
    let mut bytes = base64_decode(&rev[rev.len() % 4..])?;
    bytes.reverse();
    if bytes.len() < 4 {
        return None;
    }
    // The stored length can run a byte past the data (seen: 461 for 460 bytes): keep what is there; the
    // ID-list walk below checks the items themselves.
    let len = usize::from(u16::from_le_bytes([bytes[0], bytes[1]]));
    let end = (2 + len).min(bytes.len());
    if end < 4 {
        return None;
    }
    let mut pidl = bytes[2..end].to_vec();
    pidl.extend_from_slice(&[0, 0]); // terminator, in case the stored list lacks one
    if !id_list_ok(&pidl) {
        return None;
    }
    let mut buf = [0u16; 260];
    // SAFETY: pidl is a checked ID list that ends in a zero-length item; buf holds MAX_PATH characters.
    let ok = unsafe { SHGetPathFromIDListW(pidl.as_ptr() as *const ITEMIDLIST, &mut buf) }.as_bool();
    let path = from_wide(&buf);
    (ok && !path.is_empty()).then_some(path)
}

/// Every item size stays inside the buffer and the list ends in a zero-length item.
fn id_list_ok(p: &[u8]) -> bool {
    let mut pos = 0usize;
    while pos + 2 <= p.len() {
        let cb = usize::from(u16::from_le_bytes([p[pos], p[pos + 1]]));
        if cb == 0 {
            return true;
        }
        if cb < 2 {
            return false;
        }
        pos += cb;
    }
    false
}

pub fn base64_decode(s: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for &c in s {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' | b'\r' | b'\n' => continue,
            _ => return None,
        };
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

// ---------------------------------------------------------------- pictures

/// Pictures in the folders and their subfolders, sorted by path (hidden and system files skipped).
fn scan(folders: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for f in folders {
        scan_dir(Path::new(f), 0, &mut out);
    }
    out.sort_by_cached_key(|p| p.to_lowercase());
    out.dedup_by(|a, b| same_path(a, b));
    out
}

fn scan_dir(dir: &Path, depth: u32, out: &mut Vec<String>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        if out.len() >= MAX_IMAGES {
            return;
        }
        let Ok(md) = e.metadata() else { continue };
        if md.file_attributes() & (FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM) != 0 {
            continue;
        }
        let p = e.path();
        if md.is_dir() {
            if depth < MAX_DEPTH {
                scan_dir(&p, depth + 1, out);
            }
        } else if md.is_file() && is_image(&p) {
            if let Some(s) = p.to_str() {
                out.push(s.to_string());
            }
        }
    }
}

fn is_image(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| IMAGE_EXTS.iter().any(|x| e.eq_ignore_ascii_case(x)))
}

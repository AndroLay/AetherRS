//! The last choice wins: a picture chosen in Windows ends a live wallpaper, and a live one chosen later comes back.

use std::sync::Mutex;
use aether_shell_rt::prefs::ini_write;
use aether_shell_rt::prelude::*;
use aether_shell_rt::session::SHELL_MODE;
use super::host::poll;
use super::programs::{program_path, side_soon, side_tick, wallpaper_pids};
use super::windows::wallapps_active;

pub(super) struct Choice {
    /// Windows' picture as it was last seen: path, size, time.
    pub(super) picture: Option<(String, u64, u64)>,
    /// A picture was chosen while these windows showed a live wallpaper.
    pub(super) over: Option<(Vec<isize>, std::time::SystemTime)>,
    /// The windows of the live wallpaper, and since when.
    pub(super) live: Vec<isize>,
    pub(super) live_since: u64,
    pub(super) next_look: u64,
}

static CHOICE: Mutex<Choice> = Mutex::new(Choice { picture: None, over: None, live: Vec::new(), live_since: 0, next_look: 0 });

pub(super) fn choice() -> std::sync::MutexGuard<'static, Choice> {
    CHOICE.lock().unwrap_or_else(|e| e.into_inner())
}

pub(super) fn ticks() -> u64 {
    // SAFETY: a plain query.
    unsafe { windows::Win32::System::SystemInformation::GetTickCount64() }
}

pub(super) fn windows_picture() -> (String, u64, u64) {
    let path = crate::reg::get_string("Control Panel\\Desktop", "WallPaper").unwrap_or_default();
    let (size, write) = aether_shell_rt::mica::mica_wallpaper_stamp(&path);
    (path, size, write)
}

/// Windows says that the wallpaper changed. Called before the slideshow looks at it.
pub fn picture_changed() {
    let new = windows_picture();
    let old = choice().picture.replace(new.clone());
    if old.is_none_or(|o| o == new) || !(wallapps_active() || super::live::running().is_some()) {
        return;
    }
    // Slideshows and Spotlight change by themselves; nobody chose this picture. 1 = color, 0 = picture.
    let kind = crate::reg::get_dword(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Wallpapers", "BackgroundType").unwrap_or(0);
    if kind > 1 || super::slideshow::slideshow_current().is_some_and(|p| p.eq_ignore_ascii_case(&new.0)) {
        return;
    }
    // AetherRS's own live wallpaper is switched off: it would go on playing behind the picture where nobody sees it.
    if super::live::running().is_some() {
        log("wallpaper: a picture was chosen; AetherRS's live wallpaper is switched off");
        ini_write("livewall", "on", "0");
        super::live::sync();
        return;
    }
    // Wallpaper apps can set a still of their own as Windows' picture, for its colors.
    let low = new.0.to_ascii_lowercase();
    let mut c = choice();
    if low.contains("wallpaper_engine") || low.contains("lively") || ticks().saturating_sub(c.live_since) < 10_000 {
        return;
    }
    c.over = Some((c.live.clone(), std::time::SystemTime::now()));
    drop(c);
    log("wallpaper: a picture was chosen after the live wallpaper; the picture shows now");
    look_now();
}

/// Something was chosen in Settings > Live wallpaper.
pub fn live_chosen() {
    if choice().over.take().is_some() {
        log("wallpaper: a live wallpaper was chosen again");
        look_now();
    }
}

fn look_now() {
    side_soon();
    if SHELL_MODE.get() {
        poll();
    } else {
        side_tick();
    }
}

/// Keeps the windows of the live wallpaper and says whether a picture chosen later goes before them.
pub(super) fn picture_first(now: &[isize]) -> bool {
    let t = ticks();
    let (since, look) = {
        let mut c = choice();
        if !now.is_empty() && now != c.live.as_slice() {
            c.live = now.to_vec();
            c.live_since = t;
        }
        let Some((seen, since)) = &c.over else { return false };
        if now.iter().any(|w| !seen.contains(w)) {
            c.over = None;
            log("wallpaper: the wallpaper app shows something new; the live wallpaper is back");
            return false;
        }
        let since = *since;
        let look = t >= c.next_look;
        if look {
            c.next_look = t + 5_000;
        }
        (since, look)
    };
    if look && app_settings_written().is_some_and(|w| w > since + std::time::Duration::from_secs(2)) {
        choice().over = None;
        log("wallpaper: something was chosen in the wallpaper app; the live wallpaper is back");
        return false;
    }
    true
}

/// When a running wallpaper app last wrote its settings: Wallpaper Engine next to its program, Lively in the user's
/// folder.
fn app_settings_written() -> Option<std::time::SystemTime> {
    let mut files: Vec<std::path::PathBuf> = Vec::new();
    for pid in wallpaper_pids() {
        let Some(p) = program_path(pid) else { continue };
        let name = p.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        if matches!(name.as_str(), "wallpaper32.exe" | "wallpaper64.exe") {
            files.push(p.with_file_name("config.json"));
        } else if name.starts_with("lively") {
            if let Some(d) = std::env::var_os("LOCALAPPDATA") {
                files.push(std::path::Path::new(&d).join("Lively Wallpaper").join("WallpaperLayout.json"));
            }
        }
    }
    files.iter().filter_map(|f| std::fs::metadata(f).and_then(|m| m.modified()).ok()).max()
}

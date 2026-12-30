//! Starts the live wallpaper (`aetherwall.exe`, src/livewall) when it is switched on, and tells it about new settings. It
//! ends by itself when it is switched off. When it fails it is not started again until the next sign-in or change of the
//! settings: a desktop without it is complete.

use windows::Win32::UI::WindowsAndMessaging::FindWindowW;
use aether_shell_rt::prefs::ini_int;
use aether_shell_rt::prelude::*;
use aether_shell_rt::session::WM_AETHER_SETTINGS;

/// The wallpaper in Settings is another one, or was switched on: it goes before a picture chosen earlier.
fn chosen_again() {
    static LAST: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
    let ini = aether_core::ini::IniStore::new();
    let get = |k: &str| ini.get("livewall", k).unwrap_or_default();
    let now = [get("on"), get("what"), get("file")].join("|");
    let old = LAST.lock().unwrap_or_else(|e| e.into_inner()).replace(now.clone());
    if old.is_some_and(|o| o != now) && ini_int("livewall", "on", 0) != 0 {
        super::choice::live_chosen();
    }
}

/// Its window while it runs.
pub fn running() -> Option<HWND> {
    // SAFETY: a question for a window's name.
    unsafe { FindWindowW(w!("AetherRSWall"), w!("AetherRS live wallpaper")) }.ok().filter(|h| !h.0.is_null())
}

/// Say once that the chosen video is gone: without it nothing moves, and the reason can't be seen on the desktop.
fn tell_missing() {
    static TOLD: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());
    let ini = aether_core::ini::IniStore::new();
    let get = |k: &str| ini.get("livewall", k).unwrap_or_default().trim().to_string();
    let file = get("file");
    let gone = get("on") == "1" && get("what") == "video" && !file.is_empty() && !std::path::Path::new(&file).is_file();
    let now = if gone { file } else { String::new() };
    let mut told = TOLD.lock().unwrap_or_else(|e| e.into_inner());
    if *told != now && gone {
        let name: String = now.rsplit('\\').next().unwrap_or(&now).chars().take(40).collect();
        crate::shell::toast::hk_toast(&format!("Live wallpaper: the video was not found: {name}"), 0xE7BA);
    }
    *told = now;
}

/// At the start of the shell and after every change of the settings.
pub fn sync() {
    chosen_again();
    tell_missing();
    if let Some(h) = running() {
        // SAFETY: a message without data.
        let _ = unsafe { PostMessageW(Some(h), WM_AETHER_SETTINGS.get(), WPARAM(0), LPARAM(0)) };
        return;
    }
    if ini_int("livewall", "on", 0) == 0 || !super::host::allowed() {
        return;
    }
    let exe = crate::log::exe_dir().join("aetherwall.exe");
    if exe.is_file() {
        crate::shell::open::start_aside(&exe.to_string_lossy(), None, None);
    }
}

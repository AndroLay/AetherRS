//! Starts the live wallpaper (`aetherwall.exe`, src/livewall) when it is switched on, and tells it about new settings. It
//! ends by itself when it is switched off. When it fails it is not started again until the next sign-in or change of the
//! settings: a desktop without it is complete.

use super::prelude::*;
use std::sync::atomic::Ordering::Relaxed;
use windows::Win32::UI::WindowsAndMessaging::FindWindowW;

/// The wallpaper in Settings is another one, or was switched on: it goes before a picture chosen earlier.
fn chosen_again() {
    static LAST: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
    let ini = aether_core::ini::IniStore::new();
    let get = |k: &str| ini.get("livewall", k).unwrap_or_default();
    let now = [get("on"), get("what"), get("file")].join("|");
    let old = LAST.lock().unwrap_or_else(|e| e.into_inner()).replace(now.clone());
    if old.is_some_and(|o| o != now) && ini_int("livewall", "on", 0) != 0 {
        super::wallapps::live_chosen();
    }
}

/// At the start of the shell and after every change of the settings.
pub fn sync() {
    chosen_again();
    // SAFETY: a question for a window's name.
    let running = unsafe { FindWindowW(w!("AetherRSWall"), w!("AetherRS live wallpaper")) }.ok().filter(|h| !h.0.is_null());
    if let Some(h) = running {
        // SAFETY: a message without data.
        let _ = unsafe { PostMessageW(Some(h), WM_AETHER_SETTINGS.get(), WPARAM(0), LPARAM(0)) };
        return;
    }
    if ini_int("livewall", "on", 0) == 0 || !super::wallapps::WALLPAPER_APPS.load(Relaxed) {
        return;
    }
    let exe = crate::log::exe_dir().join("aetherwall.exe");
    if exe.is_file() {
        super::hotkeys::start_aside(&exe.to_string_lossy(), None, None);
    }
}

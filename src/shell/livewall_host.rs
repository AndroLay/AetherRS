//! Starts the live wallpaper (`aetherwall.exe`, src/livewall) when it is switched on, and tells it about new settings. It
//! ends by itself when it is switched off. When it fails it is not started again until the next sign-in or change of the
//! settings: a desktop without it is complete.

use super::prelude::*;
use std::sync::atomic::Ordering::Relaxed;
use windows::Win32::UI::WindowsAndMessaging::FindWindowW;

/// At the start of the shell and after every change of the settings.
pub fn sync() {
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

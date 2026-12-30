//! What a shortcut can do.

use windows::Win32::Media::Audio::{IMMDeviceEnumerator, MMDeviceEnumerator, eCapture, eCommunications};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::SystemInformation::GetTickCount64;
use aether_shell_rt::bar::IT_CHEV;
use aether_shell_rt::ids::WM_W12_TASK;
use aether_shell_rt::prelude::*;
use aether_shell_rt::session::WIN_KEY_TICK;
use aether_shell_rt::volume::DEV_ENUM;
use aether_shell_rt::win::s;
use aether_shell_rt::window_identity::is_task_window;
use crate::features::task_requests::TK_MSG;
use super::bar_keys::{hk_calendar, hk_cycle_dock, hk_dock, hk_item};
use super::peek::hk_peek;

/// Win+Alt+K: mute/unmute the default communications microphone (source HkMicMute, 432–448).
fn hk_mic_mute() {
    let cached = DEV_ENUM.borrow().as_ref().cloned();
    let enumerator = match cached {
        Some(e) => e,
        None => {
            // SAFETY: CLSID MMDeviceEnumerator with INPROC_SERVER and no outer unknown.
            let created: windows::core::Result<IMMDeviceEnumerator> =
                unsafe { CoCreateInstance(&MMDeviceEnumerator, None::<&IUnknown>, CLSCTX_INPROC_SERVER) };
            match created {
                Ok(e) => {
                    *DEV_ENUM.borrow_mut() = Some(e.clone());
                    e
                }
                Err(_) => return,
            }
        }
    };
    // SAFETY: the enumerator lives for the call; the interface drops its borrow before hk_toast.
    let dev = match unsafe { enumerator.GetDefaultAudioEndpoint(eCapture, eCommunications) } {
        Ok(d) => d,
        Err(_) => {
            crate::shell::toast::hk_toast("Microphone not found", 0xE720);
            return;
        }
    };
    // SAFETY: dev lives for the call; Activate returns an interface managed by windows-rs.
    let vol: Option<IAudioEndpointVolume> =
        unsafe { dev.Activate::<IAudioEndpointVolume>(CLSCTX_INPROC_SERVER, None) }.ok();
    if let Some(v) = vol {
        // SAFETY: v is a valid IAudioEndpointVolume from Activate above.
        if let Ok(muted) = unsafe { v.GetMute() } {
            let m = muted.as_bool();
            // SAFETY: pguideventcontext NULL, same as the source.
            if unsafe { v.SetMute(!m, std::ptr::null()) }.is_ok() {
                if m {
                    crate::shell::toast::hk_toast("Microphone on", 0xE720);
                } else {
                    crate::shell::toast::hk_toast("Microphone muted", 0xEC54);
                }
            }
        }
    }
}

/// Win+Ctrl+C: color filter, only when its shortcut is allowed in Settings.
fn hk_color_filter() {
    // An unreadable value counts as 0, same as `DWORD on = 0` in the source.
    let on = crate::reg::get_dword("Software\\Microsoft\\ColorFiltering", "HotkeyEnabled").unwrap_or(0);
    if on == 0 {
        crate::shell::toast::hk_toast("The color filter shortcut is off in Accessibility settings", 0xE790);
        return;
    }
    let _ = crate::shell::open::shell_exec(None, "atbroker.exe", Some("/colorfiltershortcut"), None);
}

pub(super) const HK_SHELLKEY: i32 = 1;
pub(super) const HK_START: i32 = 2;
pub(super) const HK_TASK: i32 = 3;
pub(super) const HK_MINALL: i32 = 4;
pub(super) const HK_RESTOREALL: i32 = 5;
pub(super) const HK_MINOTHERS: i32 = 6;
pub(super) const HK_PEEK: i32 = 7;
pub(super) const HK_CYCLE: i32 = 8;
pub(super) const HK_TRAY: i32 = 9;
pub(super) const HK_CAL: i32 = 10;
pub(super) const HK_SNAPMENU: i32 = 11;
pub(super) const HK_SNAPLAYOUT: i32 = 12;
pub(super) const HK_OPEN: i32 = 13;
pub(super) const HK_SHOT: i32 = 14;
pub(super) const HK_MIC: i32 = 15;
pub(super) const HK_DOCK: i32 = 16;
pub(super) const HK_COLOR: i32 = 17;
pub(super) const HK_INFO: i32 = 18;
pub(super) const HK_SHOT_WIN: i32 = 19; // Alt+PrtScn: capture the active window
pub(super) const HK_CLIP: i32 = 20; // Win+V: clipboard history (features/clipboard)
pub(super) const HK_PASTE_PLAIN: i32 = 28; // Win+Shift+V: paste current clipboard as plain text (C2)
pub(super) const HK_EMOJI: i32 = 21; // Win+. and Win+;: emoji panel
pub(super) const HK_TILEALL: i32 = 22; // Win+Alt+T: tile all windows in a grid (snap.rs)
pub(super) const HK_SHOT_AREA: i32 = 23; // PrtScn: capture overlay (Rectangle / Window / Full screen / Freeform / Record)
pub(super) const HK_GAMEBAR: i32 = 24; // Win+G: Xbox Game Bar
pub(super) const HK_GAME_REC: i32 = 25; // Win+Alt+R: Game Bar record or AetherRS Recorder fallback (U4)
pub(super) const HK_GAME_SHOT: i32 = 26; // Win+Alt+PrtScn: Game Bar screenshot or AetherRS Screenshot fallback (U4)

/// One shortcut (source struct HkDef). `text` is used by HK_OPEN and HK_INFO; empty when unused.
#[derive(Clone, Copy)]
pub(super) struct HkDef {
    pub(super) mods: u32,
    pub(super) vk: u32,
    pub(super) act: i32,
    pub(super) arg: i32,
    pub(super) arg2: i32,
    pub(super) text: &'static str,
}

pub(super) fn run_def(def: HkDef) {
    match def.act {
        HK_SHELLKEY => {
            crate::shell::shell_key::shell_key(def.arg);
        }
        HK_START => {
            // SAFETY: GetTickCount has no preconditions.
            WIN_KEY_TICK.set(unsafe { GetTickCount64() });
            crate::shell::start_key::start_from_key(def.arg as i32);
        }
        HK_TASK => {
            let tk = TK_MSG.get();
            if !tk.0.is_null() {
                // SAFETY: tk is the shell's TaskView window; WPARAM/LPARAM only hold numbers.
                let _ = unsafe {
                    PostMessageW(Some(tk), WM_W12_TASK, WPARAM(def.arg as usize), LPARAM(def.arg2 as isize))
                };
            }
        }
        HK_MINALL => {
            crate::shell::shell_key::desk_minimize_all(None);
        }
        HK_RESTOREALL => {
            crate::shell::shell_key::desk_restore_all();
        }
        HK_MINOTHERS => {
            // Second Win+Home: restore all windows.
            if !crate::shell::shell_key::desk_restore_all() {
                // SAFETY: GetForegroundWindow has no preconditions.
                let fg = unsafe { GetForegroundWindow() };
                if !fg.0.is_null() && is_task_window(fg) {
                    crate::shell::shell_key::desk_minimize_all(Some(fg));
                }
            }
        }
        HK_PEEK => {
            hk_peek();
        }
        HK_CYCLE => {
            hk_cycle_dock(def.arg);
        }
        HK_TRAY => {
            if !crate::features::bar_place::bar_on(crate::bar_plan::Part::Hidden) {
                // The button is not on the taskbar; the icons still are within reach.
                let work = crate::shell::monitors::target_monitor().work;
                crate::features::tray::toggle(work.right - s(200.0), work.bottom);
            } else if !hk_item(IT_CHEV) {
                crate::shell::toast::hk_toast("No hidden tray icons", 0xE946);
            }
        }
        HK_CAL => {
            hk_calendar();
        }
        HK_SNAPMENU => {
            crate::features::desktop::menu::desk_menu_close();
            crate::features::snap::place::snap_layout_menu();
        }
        HK_TILEALL => {
            crate::features::snap::place::tile_all_windows();
        }
        HK_SNAPLAYOUT => {
            // SAFETY: GetForegroundWindow has no preconditions.
            let fg = unsafe { GetForegroundWindow() };
            crate::features::snap::place::snap_layout(fg, def.arg);
        }
        HK_OPEN => {
            crate::shell::open::shell_open(def.text);
        }
        HK_SHOT => {
            crate::features::capture::screen::hk_screenshot();
        }
        HK_SHOT_WIN => {
            crate::features::capture::screen::hk_screenshot_window();
        }
        HK_SHOT_AREA => {
            crate::features::capture::area::shot_area_start();
        }
        HK_MIC => {
            hk_mic_mute();
        }
        HK_DOCK => {
            hk_dock(def.arg, def.arg2);
        }
        HK_COLOR => {
            hk_color_filter();
        }
        HK_CLIP => {
            crate::features::clipboard::toggle();
        }
        HK_PASTE_PLAIN => {
            crate::features::clipboard::paste_plain();
        }
        HK_EMOJI => {
            crate::features::emoji::emo_toggle();
        }
        HK_INFO => {
            crate::shell::toast::hk_toast(def.text, 0xE946);
        }
        HK_GAMEBAR => crate::shell::open::packaged::game_bar(),
        HK_GAME_REC => {
            if matches!(aether_shell_core::programs::gamebar::detect(), aether_shell_core::programs::gamebar::Status::Installed(_)) && aether_shell_core::programs::gamebar::is_enabled() {
                crate::shell::open::packaged::game_bar();
            } else {
                crate::shell::open::shell_open("aetherrecorder.exe");
                crate::shell::toast::hk_toast("Game Bar unavailable \u{2014} opened AetherRS Sound Recorder", 0xE720);
            }
        }
        HK_GAME_SHOT => {
            if matches!(aether_shell_core::programs::gamebar::detect(), aether_shell_core::programs::gamebar::Status::Installed(_)) && aether_shell_core::programs::gamebar::is_enabled() {
                crate::shell::open::packaged::game_bar();
            } else {
                crate::features::capture::screen::hk_screenshot_window();
            }
        }
        _ => {}
    }
}

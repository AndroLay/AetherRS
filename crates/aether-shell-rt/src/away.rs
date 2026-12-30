//! Is anybody looking? While the PC is locked, belongs to another person's session or has its screen off, nothing that is
//! only for the eye runs: no seconds, no music bars, no readings for widgets. Work that has to go on (reminders, the
//! battery, the calendar) keeps its own timers.

use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering};

use windows::core::BOOL;
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::System::Memory::{
    CreateMemoryResourceNotification, LowMemoryResourceNotification, QueryMemoryResourceNotification,
};
use windows::Win32::System::Power::{RegisterPowerSettingNotification, POWERBROADCAST_SETTING};
use windows::Win32::System::RemoteDesktop::{WTSRegisterSessionNotification, NOTIFY_FOR_THIS_SESSION};
use windows::Win32::System::SystemServices::GUID_CONSOLE_DISPLAY_STATE;
use windows::Win32::UI::WindowsAndMessaging::*;

const LOCKED: u8 = 1;
const OTHER_PERSON: u8 = 2;
const DARK: u8 = 4;

static WHY: AtomicU8 = AtomicU8::new(0);

/// Nobody can see the desktop.
#[inline]
pub fn now() -> bool {
    WHY.load(Ordering::Relaxed) != 0
}

/// Makes Windows tell the program's message window. It lives as long as the program, so nothing has to be undone.
pub fn watch(h: HWND) {
    // SAFETY: our own window; the GUID is static.
    unsafe {
        if WTSRegisterSessionNotification(h, NOTIFY_FOR_THIS_SESSION).is_err() {
            crate::log::log("away: Windows does not tell when the PC is locked");
        }
        let _ = RegisterPowerSettingNotification(HANDLE(h.0), &GUID_CONSOLE_DISPLAY_STATE, DEVICE_NOTIFY_WINDOW_HANDLE);
    }
}

/// What a message to the window says about it (use `hooks::on_away`, which also stops and starts things). Gives the new answer of `now` when it changed.
pub fn on_message(m: u32, wp: WPARAM, lp: LPARAM) -> Option<bool> {
    let (set, clear) = match (m, wp.0 as u32) {
        (WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK) => (LOCKED, 0),
        (WM_WTSSESSION_CHANGE, WTS_SESSION_UNLOCK) => (0, LOCKED),
        (WM_WTSSESSION_CHANGE, WTS_CONSOLE_DISCONNECT | WTS_REMOTE_DISCONNECT) => (OTHER_PERSON, 0),
        (WM_WTSSESSION_CHANGE, WTS_CONSOLE_CONNECT | WTS_REMOTE_CONNECT) => (0, OTHER_PERSON),
        // Somebody woke the PC.
        (WM_POWERBROADCAST, PBT_APMRESUMESUSPEND) => (0, DARK),
        (WM_POWERBROADCAST, PBT_POWERSETTINGCHANGE) if lp.0 != 0 => {
            // SAFETY: Windows gives a POWERBROADCAST_SETTING that lives during this message.
            let s = unsafe { &*(lp.0 as *const POWERBROADCAST_SETTING) };
            if s.PowerSetting != GUID_CONSOLE_DISPLAY_STATE || s.DataLength == 0 {
                return None;
            }
            // 0 = off, 1 = on, 2 = dimmed
            if s.Data[0] == 0 { (DARK, 0) } else { (0, DARK) }
        }
        _ => return None,
    };
    let before = WHY.load(Ordering::Relaxed);
    let after = (before | set) & !clear;
    WHY.store(after, Ordering::Relaxed);
    if (before != 0) == (after != 0) {
        return None;
    }
    Some(after != 0)
}

/// True once each time Windows begins to run out of memory. Cheap: asked together with the battery.
pub fn memory_got_low() -> bool {
    static NOTICE: AtomicUsize = AtomicUsize::new(0);
    static WAS_LOW: AtomicU8 = AtomicU8::new(0);
    // SAFETY: the handle is made once and lives as long as the program.
    let low = unsafe {
        if NOTICE.load(Ordering::Relaxed) == 0 {
            let Ok(n) = CreateMemoryResourceNotification(LowMemoryResourceNotification) else { return false };
            NOTICE.store(n.0 as usize, Ordering::Relaxed);
        }
        let mut low = BOOL(0);
        QueryMemoryResourceNotification(HANDLE(NOTICE.load(Ordering::Relaxed) as *mut _), &mut low).is_ok() && low.as_bool()
    };
    WAS_LOW.swap(u8::from(low), Ordering::Relaxed) == 0 && low
}

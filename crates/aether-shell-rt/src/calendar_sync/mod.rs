//! Universal background iCalendar (`.ics`) sync for Google Calendar, Microsoft Outlook/365,
//! Apple iCloud, Nextcloud, and local `.ics` files.
//!
//! - Reads feed URLs or local `.ics` paths from `calendars.txt` next to `settings.ini`.
//! - Fetches HTTPS feeds non-blockingly via native WinHttp (zero `curl.exe` process spawn).
//! - Caches the last merged feed to `cal_cache.ics` so taskbar Calendar & Aether Island remain
//!   populated even when offline.
//! - Notifies the shell via `WM_W12_CALSYNC` when new events arrive, and tells the Notch
//!   once about each meeting (10 min before and at start) when `[calendar] notchalerts=1`.
//!
//! `README.md` in this folder says which file does what.

mod edit;
mod files;
mod own_form;
mod remind;
mod store;
mod sync;

use std::ffi::c_void;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use aether_ical::CalDate;

pub use aether_ical::CalEvent;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use crate::prefs::ini_int;
use crate::ids::WM_W12_CALSYNC;

pub use aether_shell_core::agenda::cal_oauth::{CalProvider, ConnectedProviders};
pub use edit::{can_change, day_typed, edit_event, time_typed};
pub use files::{calendars_file_path, ensure_calendars_file, ensure_oauth_config_file, CALENDARS_TEMPLATE};
pub use store::{
    auth_status, events_for_day, feed_count, events_on, has_events_on, next_imminent, remind, save_looked, upcoming_list,
};
pub use sync::{heard, init_and_sync, load_cached, load_cached_in, sign_in_async, sign_out_all, sync_async};
use store::Store;

/// Private to this folder. Held only to read or to put in a result, never while fetching.
static STORE: Mutex<Store> = Mutex::new(Store {
    events: Vec::new(),
    own: Vec::new(),
    own_day: 0,
    feed_count: 0,
    accounts: Vec::new(),
    providers: ConnectedProviders {
        google: false,
        outlook: false,
        icloud: false,
        other: false,
    },
    auth_status: String::new(),
    reminders: remind::Reminders::NEW,
    syncing: false,
    sync_again: false,
    signed_out: 0,
});
/// Held while the cache of the accounts is written or deleted, so that signing out has the last word.
static ACCOUNT_CACHE: Mutex<()> = Mutex::new(());
static ALERTS_ON: AtomicBool = AtomicBool::new(true);

/// Reload `[calendar] notchalerts` setting from `settings.ini`.
pub fn load_settings() {
    ALERTS_ON.store(ini_int("calendar", "notchalerts", 1) != 0, Ordering::Relaxed);
}

pub fn notch_alerts_enabled() -> bool {
    ALERTS_ON.load(Ordering::Relaxed)
}

fn notify_cal_ui(hwnd: usize) {
    if hwnd != 0 {
        let _ = unsafe {
            PostMessageW(Some(HWND(hwnd as *mut c_void)), WM_W12_CALSYNC, WPARAM(0), LPARAM(0))
        };
    }
}

fn today_and_min() -> (CalDate, u16) {
    let lt = unsafe { GetLocalTime() };
    (
        CalDate::new(lt.wYear as i32, lt.wMonth as u8, lt.wDay as u8),
        lt.wHour * 60 + lt.wMinute,
    )
}

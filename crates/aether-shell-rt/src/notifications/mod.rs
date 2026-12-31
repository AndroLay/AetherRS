//! Windows notifications -> notch.
//! The MTA thread `w12-notif` reads toasts with `UserNotificationListener` (allowed for a process without a package).
//! NotificationChanged is tried first; when it isn't available, it polls. New notifications go to the UI thread with
//! WM_W12_NOTIF, and `notch_notify` shows them as cards.
//! "Notifications only in the notch" (`[shell] notchonly`, default 1): Windows' pop-up banners are turned off per app
//! (`ShowBanner=0` in HKCU\...\Notifications\Settings\<AUMID>). They still reach the Notification Center. The
//! original values are kept in `HKCU\Software\AetherRS\BannerBackup` (2 = there was none) and restored with
//! `notchonly=0`. Alarms and calls are left alone, so that none is missed.

mod db;
mod banners;
mod defender;
mod history;
mod labels;
mod messages;
mod open;
mod state;
mod worker;

use std::ffi::c_void;
use std::sync::{Condvar, LazyLock, Mutex, MutexGuard};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::System::Threading::{CreateEventW, SetEvent};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows::core::PCWSTR;
use crate::ids::WM_W12_NOTIF;
use crate::notch::notch_notify;

pub use banners::restore_banners;
pub use history::{history_encode, history_parse, save_now, HistoryFile};
pub use labels::{NotifGroup, clean_source_label, format_notif_when, notif_group_key, notif_groups};
pub use open::open_notification_source;
pub use state::*;

/// `LazyLock` because of the set in `DismissedKeys`.
static STATE: LazyLock<Mutex<State>> = LazyLock::new(Default::default);

/// The only way to the data. Never call Windows, `wake` or `post` in here.
fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    let mut s = lock();
    let r = f(&mut s);
    if s.unsaved {
        CHANGED.notify_one();
    }
    r
}

fn lock() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Wakes the thread that saves the history.
static CHANGED: Condvar = Condvar::new();

/// Sleeps until the file misses a change; costs nothing until then.
fn wait_for_change() {
    drop(CHANGED.wait_while(lock(), |s| !s.unsaved));
}

static RUNNING: AtomicBool = AtomicBool::new(false);
static WAKE: AtomicIsize = AtomicIsize::new(0);
static HWND_MSG: AtomicIsize = AtomicIsize::new(0);
static ONLY: AtomicBool = AtomicBool::new(true);
static ENABLED: AtomicBool = AtomicBool::new(true);

/// Uses the values of settings.ini again (called by the notch settings).
pub fn apply_settings() {
    start(HWND(HWND_MSG.load(Ordering::SeqCst) as *mut c_void));
}

fn wake() {
    let h = WAKE.load(Ordering::SeqCst);
    if h != 0 {
        // SAFETY: an event from CreateEventW that lives as long as the process.
        let _ = unsafe { SetEvent(HANDLE(h as *mut c_void)) };
    }
}

static HIST_STARTED: AtomicBool = AtomicBool::new(false);

/// Starts the notification worker. Reads `[shell] notchnotif` (default 1) and `notchonly` (default 1). Safe to call
/// again: the settings are read again and the thread is only made once. Windows' banners come back when notch
/// notifications are off or `notchonly=0`, so that notifications don't disappear altogether.
pub fn start(msg: HWND) {
    defender::start();
    if msg.0.is_null() {
        return;
    }
    HWND_MSG.store(msg.0 as isize, Ordering::SeqCst);
    if !HIST_STARTED.swap(true, Ordering::SeqCst) {
        history::history_load();
        aether_core::background::aside("notif-history", history::history_saver);
    }
    let on = crate::prefs::ini_int("shell", "notchnotif", 1) != 0;
    // Without a notch they come as cards (`popups`), so Windows' own banners are not needed either.
    let only = crate::prefs::ini_int("shell", "notchonly", 1) != 0;
    ENABLED.store(on, Ordering::SeqCst);
    ONLY.store(only && on, Ordering::SeqCst);
    if !on || !only {
        restore_banners();
    }
    // With cards turned off it reads them all the same: the Notification Center still lists them.
    if RUNNING.swap(true, Ordering::SeqCst) {
        if only && on {
            banners::suppress_existing(); // turned on again in Settings while the worker runs
        }
        return;
    }
    if WAKE.load(Ordering::SeqCst) == 0 {
        // SAFETY: an auto-reset event without a name, kept as long as the process.
        if let Ok(h) = unsafe { CreateEventW(None, false, false, PCWSTR::null()) } {
            WAKE.store(h.0 as isize, Ordering::SeqCst);
        }
    }
    if !aether_core::background::aside("w12-notif", worker::worker_main) {
        RUNNING.store(false, Ordering::SeqCst);
        restore_banners(); // nobody else would show them
    }
}

/// UI thread (WM_W12_NOTIF): passes queued notifications to the notch and adds them to the Notification Center's
/// history.
pub fn deliver() {
    let now = hour();
    let new = with(|s| s.take_new(&now));
    if !ENABLED.load(Ordering::SeqCst) {
        return; // turned off in Settings: they are in the Notification Center, without a card
    }
    for n in new {
        notch_notify(n);
    }
}

fn hour() -> String {
    // SAFETY: only reads the clock.
    let lt = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    format!("{:02}:{:02}", lt.wHour, lt.wMinute)
}

/// UI thread: a reminder of the calendar. It has a setting of its own, so it also comes when other notifications are off,
/// and it takes the place of an earlier one of the same event.
pub fn remind(n: NtNotif) {
    let now = hour();
    with(|s| s.replace(&n, &now));
    notch_notify(NtNotif { time: now, ..n });
}

/// A reminder that is done with goes out of the list.
pub fn forget_reminder(key: &str) {
    with(|s| s.forget_key(key));
}

/// Whether a toast of this app has arrived within the last `within`.
pub fn heard_from(aumid: &str, within: std::time::Duration) -> bool {
    let since = tick().saturating_sub(within.as_millis() as u64);
    with(|s| s.heard_from(aumid, since))
}

/// Queue a notification that did not come from Windows' list (tray icon messages, warnings of Windows Security).
pub fn push(n: NtNotif) {
    with(|s| s.push(n));
    post();
}

/// Replace any existing notification sharing the same `aumid` before showing `n`, so progressive
/// device setup notices ("Setting up" -> "Ready to use" / "Needs driver") never stack.
pub fn push_replacing_aumid(n: NtNotif) {
    if !n.aumid.is_empty() {
        with(|s| s.forget_program(&n.aumid));
    }
    push(n);
}

fn post() {
    let h = HWND_MSG.load(Ordering::SeqCst);
    if h != 0 {
        // SAFETY: the UI thread's message window; does nothing when it is gone.
        let _ = unsafe { PostMessageW(Some(HWND(h as *mut c_void)), WM_W12_NOTIF, WPARAM(0), LPARAM(0)) };
    }
}

fn tick() -> u64 {
    // SAFETY: only reads the tick count.
    unsafe { windows::Win32::System::SystemInformation::GetTickCount64() }
}

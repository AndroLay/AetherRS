//! Windows notifications -> notch.
//! The MTA thread `w12-notif` reads toasts with `UserNotificationListener` (allowed for a process without a package).
//! NotificationChanged is tried first; when it isn't available, it polls. New notifications go to the UI thread with
//! WM_W12_NOTIF, and `notch_notify` shows them as cards.
//! "Notifications only in the notch" (`[shell] notchonly`, default 1): Windows' pop-up banners are turned off per app
//! (`ShowBanner=0` in HKCU\...\Notifications\Settings\<AUMID>). They still reach the Notification Center. The
//! original values are kept in `HKCU\Software\AetherRS\BannerBackup` (2 = there was none) and restored with
//! `notchonly=0`. Alarms and calls are left alone, so that none is missed.

mod banners;
mod defender;
mod history;
mod labels;
mod messages;
mod open;
mod state;
mod worker;

use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::System::Threading::{CreateEventW, SetEvent};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use crate::log::log;
use crate::notch::notch_notify;
use crate::state::WM_W12_NOTIF;

pub use banners::restore_banners;
pub use history::{history_encode, history_parse, history_write_atomic, HistoryFile};
pub use labels::{clean_source_label, format_notif_when, notif_group_key};
pub use open::{open_notification_app, open_notification_source};
pub use state::*;

static QUEUE: Mutex<VecDeque<NtNotif>> = Mutex::new(VecDeque::new());
static NEXT_NOTIF_ID: AtomicU64 = AtomicU64::new(1);
static HISTORY: Mutex<VecDeque<NotifRecord>> = Mutex::new(VecDeque::new());
static DISMISSED_KEYS: LazyLock<Mutex<DismissedKeys>> = LazyLock::new(|| Mutex::new(DismissedKeys::default()));
static PENDING_WIN_REMOVE: Mutex<Vec<u32>> = Mutex::new(Vec::new());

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
        let _ = std::thread::Builder::new().name("notif-history".into()).stack_size(256 * 1024).spawn(history::history_saver);
    }
    let on = crate::core_c1::ini_int("shell", "notchnotif", 1) != 0;
    // Without a notch they come as cards (`popups`), so Windows' own banners are not needed either.
    let only = crate::core_c1::ini_int("shell", "notchonly", 1) != 0;
    ENABLED.store(on, Ordering::SeqCst);
    ONLY.store(only && on, Ordering::SeqCst);
    if !on || !only {
        restore_banners();
    }
    if !on {
        log("notif: turned off (notchnotif=0)");
        return;
    }
    if RUNNING.swap(true, Ordering::SeqCst) {
        if only {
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
    let _ = std::thread::Builder::new()
        .name("w12-notif".into())
        .stack_size(512 * 1024)
        .spawn(worker::worker_main);
}

/// UI thread (WM_W12_NOTIF): passes queued notifications to the notch and adds them to the Notification Center's
/// history.
pub fn deliver() {
    let items: Vec<NtNotif> = match QUEUE.lock() {
        Ok(mut q) => q.drain(..).collect(),
        Err(_) => return,
    };
    let lt = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    let fallback_stamp = format!("{:02}:{:02}", lt.wHour, lt.wMinute);
    let mut to_notify: Vec<NtNotif> = Vec::new();
    if let Ok(mut hist) = HISTORY.lock() {
        for n in items {
            let stamp = if n.time.is_empty() { fallback_stamp.clone() } else { n.time.clone() };
            let nl = n.source.eq_ignore_ascii_case("nectarlink")
                || n.aumid.to_ascii_lowercase().contains("nectarlink")
                || n.app.to_ascii_lowercase().contains("nectarlink");
            let source = clean_source_label(&n.app, &n.aumid, &n.source);
            // Deduplicate simultaneous NectarLink Windows toast + NectarLink history update,
            // and suppress burst re-toasts (e.g. WhatsApp/messaging apps re-emitting the same
            // toast text under fresh Windows IDs every few seconds).
            let now_tick = n.t;
            let dup = hist.iter().take(24).any(|r| {
                (!n.key.is_empty() && r.key == n.key)
                    || (r.title == n.title
                        && r.body == n.body
                        && (r.app.eq_ignore_ascii_case(&n.app) || (r.nl_source && nl)))
                    || (!n.title.is_empty()
                        && r.title == n.title
                        && r.app.eq_ignore_ascii_case(&n.app)
                        && now_tick != 0
                        && r.tick_ms != 0
                        && now_tick.saturating_sub(r.tick_ms) < 20_000)
            });
            if dup {
                continue;
            }
            hist.push_front(NotifRecord {
                id: NEXT_NOTIF_ID.fetch_add(1, Ordering::Relaxed),
                win_id: 0,
                app: n.app.clone(),
                source: source.clone(),
                title: n.title.clone(),
                body: n.body.clone(),
                aumid: n.aumid.clone(),
                key: n.key.clone(),
                time: stamp,
                tick_ms: n.t,
                nl_source: nl,
            });
            while hist.len() > MAX_HISTORY {
                hist.pop_back();
            }
            to_notify.push(n);
        }
    }
    if !ENABLED.load(Ordering::SeqCst) {
        return; // turned off in Settings; the worker stays but no card is shown
    }
    for n in to_notify {
        notch_notify(n);
    }
}

/// Whether a toast of this app has arrived within the last `within`.
pub fn heard_from(aumid: &str, within: std::time::Duration) -> bool {
    let since = tick().saturating_sub(within.as_millis() as u64);
    let queued = QUEUE.lock().is_ok_and(|q| q.iter().any(|n| n.aumid.eq_ignore_ascii_case(aumid)));
    queued || HISTORY.lock().is_ok_and(|h| h.iter().any(|n| n.tick_ms >= since && n.aumid.eq_ignore_ascii_case(aumid)))
}

/// Queue a notification that did not come from Windows' list (tray icon messages, warnings of Windows Security).
pub fn push(n: NtNotif) {
    if let Ok(mut q) = QUEUE.lock() {
        if q.len() < 32 {
            q.push_back(n);
        }
    }
    post();
}

/// Replace any existing notification sharing the same `aumid` before showing `n`, so progressive
/// device setup notices ("Setting up" -> "Ready to use" / "Needs driver") never stack.
pub fn push_replacing_aumid(n: NtNotif) {
    if !n.aumid.is_empty() {
        if let Ok(mut h) = HISTORY.lock() {
            h.retain(|r| !r.aumid.eq_ignore_ascii_case(&n.aumid));
        }
        if let Ok(mut q) = QUEUE.lock() {
            q.retain(|q_item| !q_item.aumid.eq_ignore_ascii_case(&n.aumid));
        }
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

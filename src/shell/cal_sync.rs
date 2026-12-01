//! Universal background iCalendar (`.ics`) sync for Google Calendar, Microsoft Outlook/365,
//! Apple iCloud, Nextcloud, and local `.ics` files.
//!
//! - Reads feed URLs or local `.ics` paths from `calendars.txt` next to `settings.ini`.
//! - Fetches HTTPS feeds non-blockingly via built-in Windows `curl.exe` (0 extra HTTP crates).
//! - Caches the last merged feed to `cal_cache.ics` so taskbar Calendar & Aether Island remain
//!   populated even when offline.
//! - Notifies the shell via `WM_W12_CALSYNC` when new events arrive, and fires one-shot Notch
//!   meeting reminders (10 min before and at start) when `[calendar] notchalerts=1`.

use std::ffi::c_void;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use aether_ical::{format_countdown, next_upcoming, parse_ics, CalDate, CalEvent};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use super::core_c1::ini_int;
use super::state::{DIR, MSG, WM_W12_CALSYNC};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

struct CalStore {
    events: Vec<CalEvent>,
    feed_count: usize,
    alerted: Vec<String>,
}

static STORE: Mutex<CalStore> = Mutex::new(CalStore {
    events: Vec::new(),
    feed_count: 0,
    alerted: Vec::new(),
});
static SYNCING: AtomicBool = AtomicBool::new(false);
static ALERTS_ON: AtomicBool = AtomicBool::new(true);

pub const CALENDARS_TEMPLATE: &str = "\
# AetherRS Calendar Feeds (Google Calendar, Microsoft Outlook/365, Apple iCloud, Nextcloud, or local .ics)\r\n\
# Paste one HTTPS iCal (.ics) link or local .ics file path per line. Lines starting with # are ignored.\r\n\
#\r\n\
# How to get your private iCal link (stays 100% local on your PC):\r\n\
# - Google Calendar: Settings -> your calendar -> Integrate calendar -> Secret address in iCal format\r\n\
# - Microsoft Outlook / 365: Settings -> Calendar -> Shared calendars -> Publish a calendar -> ICS link\r\n\
# - Apple iCloud / Nextcloud / Fastmail: Calendar share -> Public/Private Webcal (.ics) URL\r\n\
#\r\n\
# After saving this file, click 'Sync calendars now' in AetherRS Settings (or wait for auto-sync).\r\n\
\r\n";

pub fn calendars_file_path() -> PathBuf {
    let dir = DIR.borrow();
    if dir.is_empty() {
        let base = std::env::var("LOCALAPPDATA").unwrap_or_else(|_| ".".to_string());
        PathBuf::from(base).join("AetherRS").join("calendars.txt")
    } else {
        PathBuf::from(dir.as_str()).join("calendars.txt")
    }
}

fn cache_file_path() -> PathBuf {
    calendars_file_path().with_file_name("cal_cache.ics")
}

/// Ensure `calendars.txt` exists with clear instructions for Google/Microsoft/iCloud feeds,
/// returning its full path.
pub fn ensure_calendars_file() -> PathBuf {
    let p = calendars_file_path();
    if !p.is_file() {
        if let Some(parent) = p.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(&p, CALENDARS_TEMPLATE);
    }
    p
}

/// Reload `[calendar] notchalerts` setting from `settings.ini`.
pub fn load_settings() {
    ALERTS_ON.store(ini_int("calendar", "notchalerts", 1) != 0, Ordering::Relaxed);
}

pub fn notch_alerts_enabled() -> bool {
    ALERTS_ON.load(Ordering::Relaxed)
}

fn read_feeds(path: &PathBuf) -> Vec<String> {
    let Ok(txt) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    txt.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| {
            // Convert webcal:// to https:// transparently for curl.exe.
            if let Some(rest) = l.strip_prefix("webcal://") {
                format!("https://{rest}")
            } else if let Some(rest) = l.strip_prefix("WEBCAL://") {
                format!("https://{rest}")
            } else {
                l.to_string()
            }
        })
        .take(12)
        .collect()
}

fn current_utc_offset_min() -> i32 {
    #[repr(C)]
    struct TzBasic {
        bias: i32,
        std_name: [u16; 32],
        std_date: windows::Win32::Foundation::SYSTEMTIME,
        std_bias: i32,
        dlt_name: [u16; 32],
        dlt_date: windows::Win32::Foundation::SYSTEMTIME,
        dlt_bias: i32,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetTimeZoneInformation(lp: *mut TzBasic) -> u32;
    }
    let mut tzi: TzBasic = unsafe { std::mem::zeroed() };
    let r = unsafe { GetTimeZoneInformation(&mut tzi) };
    let bias = tzi.bias + if r == 2 { tzi.dlt_bias } else { tzi.std_bias };
    -bias
}

fn today_and_min() -> (CalDate, u16) {
    let lt = unsafe { GetLocalTime() };
    (
        CalDate::new(lt.wYear as i32, lt.wMonth as u8, lt.wDay as u8),
        lt.wHour * 60 + lt.wMinute,
    )
}

fn parse_into_store(raw_blobs: &[String], feed_count: usize) {
    let (today, _) = today_and_min();
    let win_a = today.add_days(-31);
    let win_b = today.add_days(62);
    let off = current_utc_offset_min();
    let mut merged = Vec::new();
    for raw in raw_blobs {
        merged.extend(parse_ics(raw, off, win_a, win_b));
    }
    merged.sort_by(|a, b| {
        a.date
            .cmp(&b.date)
            .then_with(|| b.all_day.cmp(&a.all_day))
            .then_with(|| a.start_min.cmp(&b.start_min))
            .then_with(|| a.title.cmp(&b.title))
    });
    merged.dedup_by(|a, b| a.date == b.date && a.start_min == b.start_min && a.title == b.title);
    if let Ok(mut s) = STORE.lock() {
        s.events = merged;
        s.feed_count = feed_count;
    }
}

/// Load offline cached events immediately on startup (fast, zero network), then trigger background sync.
pub fn init_and_sync() {
    load_settings();
    let feed_path = calendars_file_path();
    let feeds = read_feeds(&feed_path);
    if !feeds.is_empty() {
        if let Ok(cached) = std::fs::read_to_string(cache_file_path()) {
            parse_into_store(&[cached], feeds.len());
        }
    }
    sync_async();
}

/// Fetch all configured iCal feeds on a background thread (non-blocking). Safe to call repeatedly.
pub fn sync_async() {
    load_settings();
    let feed_path = calendars_file_path();
    let feeds = read_feeds(&feed_path);
    if feeds.is_empty() {
        if let Ok(mut s) = STORE.lock() {
            s.events.clear();
            s.feed_count = 0;
        }
        return;
    }
    if SYNCING.swap(true, Ordering::AcqRel) {
        return;
    }
    let cache_path = cache_file_path();
    let hwnd = MSG.get().0 as usize;
    let _ = std::thread::Builder::new().name("aether-calsync".into()).spawn(move || {
        let mut blobs = Vec::new();
        for src in &feeds {
            if src.starts_with("https://") || src.starts_with("http://") {
                if let Ok(out) = Command::new("curl.exe")
                    .args(["-s", "-L", "-m", "12", "-H", "User-Agent: AetherRS/0.1", src])
                    .creation_flags(CREATE_NO_WINDOW)
                    .output()
                {
                    if out.status.success() {
                        if let Ok(txt) = String::from_utf8(out.stdout) {
                            if txt.contains("BEGIN:VCALENDAR") {
                                blobs.push(txt);
                            }
                        }
                    }
                }
            } else if let Ok(txt) = std::fs::read_to_string(src) {
                if txt.contains("BEGIN:VCALENDAR") {
                    blobs.push(txt);
                }
            }
        }
        if !blobs.is_empty() {
            // Save merged raw ICS for instant offline startup next session
            let _ = std::fs::write(&cache_path, blobs.join("\r\n"));
            parse_into_store(&blobs, feeds.len());
        } else if let Ok(mut s) = STORE.lock() {
            s.feed_count = feeds.len();
        }
        SYNCING.store(false, Ordering::Release);
        if hwnd != 0 {
            let _ = unsafe {
                PostMessageW(Some(HWND(hwnd as *mut c_void)), WM_W12_CALSYNC, WPARAM(0), LPARAM(0))
            };
        }
    });
}

pub fn feed_count() -> usize {
    STORE.lock().map(|s| s.feed_count).unwrap_or(0)
}

pub fn has_events_on(y: i32, m: u8, d: u8) -> bool {
    let target = CalDate::new(y, m, d);
    STORE
        .lock()
        .map(|s| s.events.iter().any(|e| e.date == target))
        .unwrap_or(false)
}

pub fn events_for_day(y: i32, m: u8, d: u8) -> Vec<CalEvent> {
    let target = CalDate::new(y, m, d);
    STORE
        .lock()
        .map(|s| s.events.iter().filter(|e| e.date == target).cloned().collect())
        .unwrap_or_default()
}

/// Today's & tomorrow's upcoming events for the Notch Calendar tab.
pub fn upcoming_list(max: usize) -> Vec<(CalEvent, bool /* is_today */)> {
    let (today, now_min) = today_and_min();
    let tomorrow = today.add_days(1);
    let Ok(s) = STORE.lock() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for ev in &s.events {
        if ev.date == today && (ev.all_day || ev.end_min > now_min) {
            out.push((ev.clone(), true));
        } else if ev.date == tomorrow {
            out.push((ev.clone(), false));
        }
        if out.len() >= max {
            break;
        }
    }
    out
}

/// Next ongoing or imminent event today (`<= 180` minutes away) for Notch peek & countdown.
pub fn next_imminent() -> Option<(CalEvent, i32)> {
    let (today, now_min) = today_and_min();
    let s = STORE.lock().ok()?;
    let (ev, delta) = next_upcoming(&s.events, today, now_min)?;
    if delta <= 180 {
        Some((ev.clone(), delta))
    } else {
        None
    }
}

/// Called once per minute on `T_CLOCK`: returns a one-shot Notch reminder text when a synced
/// event is 10 minutes away or starting right now.
pub fn poll_notch_reminder() -> Option<String> {
    if !notch_alerts_enabled() {
        return None;
    }
    let (today, now_min) = today_and_min();
    let mut s = STORE.lock().ok()?;
    let (uid, title, delta) = {
        let (ev, delta) = next_upcoming(&s.events, today, now_min)?;
        (ev.uid.clone(), ev.title.clone(), delta)
    };
    let bucket = if delta == 10 {
        "10m"
    } else if delta == 0 {
        "now"
    } else {
        return None;
    };
    let key = format!("{}:{}:{}:{}:{}", uid, today.year, today.month, today.day, bucket);
    if s.alerted.iter().any(|k| k == &key) {
        return None;
    }
    if s.alerted.len() > 128 {
        s.alerted.drain(..64);
    }
    s.alerted.push(key);
    let prefix = if delta == 0 {
        "Starting now".to_string()
    } else {
        format_countdown(delta)
    };
    Some(format!("{} \u{00B7} {}", prefix, title))
}

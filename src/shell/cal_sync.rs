//! Universal background iCalendar (`.ics`) sync for Google Calendar, Microsoft Outlook/365,
//! Apple iCloud, Nextcloud, and local `.ics` files.
//!
//! - Reads feed URLs or local `.ics` paths from `calendars.txt` next to `settings.ini`.
//! - Fetches HTTPS feeds non-blockingly via native WinHttp (zero `curl.exe` process spawn).
//! - Caches the last merged feed to `cal_cache.ics` so taskbar Calendar & Aether Island remain
//!   populated even when offline.
//! - Notifies the shell via `WM_W12_CALSYNC` when new events arrive, and fires one-shot Notch
//!   meeting reminders (10 min before and at start) when `[calendar] notchalerts=1`.

use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;

use aether_ical::{format_countdown, next_upcoming, parse_ics, CalDate, CalEvent};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

pub use super::cal_oauth::{CalProvider, ConnectedProviders};
use super::core_c1::ini_int;
use super::state::{DIR, MSG, WM_W12_CALSYNC};

struct CalStore {
    events: Vec<CalEvent>,
    feed_count: usize,
    accounts: Vec<String>,
    providers: ConnectedProviders,
    auth_status: String,
    alerted: Vec<String>,
}

static STORE: Mutex<CalStore> = Mutex::new(CalStore {
    events: Vec::new(),
    feed_count: 0,
    accounts: Vec::new(),
    providers: ConnectedProviders {
        google: false,
        outlook: false,
        icloud: false,
        other: false,
    },
    auth_status: String::new(),
    alerted: Vec::new(),
});
static SYNCING: AtomicBool = AtomicBool::new(false);
static SIGNIN_GEN: AtomicU64 = AtomicU64::new(0);
static SIGNING_IN: AtomicBool = AtomicBool::new(false);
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

fn oauth_cache_file_path() -> PathBuf {
    calendars_file_path().with_file_name("cal_oauth_cache.tsv")
}

fn data_dir_path() -> PathBuf {
    calendars_file_path()
        .parent()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn ensure_oauth_config_file() -> PathBuf {
    super::cal_oauth::ensure_oauth_config_file(&data_dir_path())
}

fn notify_cal_ui(hwnd: usize) {
    if hwnd != 0 {
        let _ = unsafe {
            PostMessageW(Some(HWND(hwnd as *mut c_void)), WM_W12_CALSYNC, WPARAM(0), LPARAM(0))
        };
    }
}

fn save_oauth_cache(path: &PathBuf, events: &[CalEvent]) {
    if events.is_empty() {
        let _ = std::fs::remove_file(path);
        return;
    }
    let clean = |s: &str| s.replace(['\t', '\r', '\n'], " ");
    let mut out = String::new();
    for ev in events {
        let url = ev.meeting_url.as_deref().unwrap_or("");
        out.push_str(&format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
            clean(&ev.uid),
            clean(&ev.title),
            ev.date.year,
            ev.date.month,
            ev.date.day,
            ev.start_min,
            ev.end_min,
            if ev.all_day { 1 } else { 0 },
            clean(&ev.location),
            clean(url),
        ));
    }
    let _ = std::fs::write(path, out);
}

fn load_oauth_cache(path: &PathBuf) -> Vec<CalEvent> {
    let Ok(txt) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for line in txt.lines() {
        let p: Vec<&str> = line.split('\t').collect();
        if p.len() < 10 {
            continue;
        }
        let (Ok(y), Ok(m), Ok(d), Ok(sm), Ok(em)) = (
            p[2].parse::<i32>(),
            p[3].parse::<u8>(),
            p[4].parse::<u8>(),
            p[5].parse::<u16>(),
            p[6].parse::<u16>(),
        ) else {
            continue;
        };
        out.push(CalEvent {
            uid: p[0].to_string(),
            title: p[1].to_string(),
            date: CalDate::new(y, m, d),
            start_min: sm,
            end_min: em,
            all_day: p[7] == "1",
            location: p[8].to_string(),
            meeting_url: if p[9].is_empty() { None } else { Some(p[9].to_string()) },
        });
    }
    out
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
            // Convert webcal:// to https:// transparently for WinHttp.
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

fn compute_providers(dir: &std::path::Path, feeds: &[String]) -> ConnectedProviders {
    let mut cp = ConnectedProviders::default();
    for a in super::cal_oauth::load_accounts(dir) {
        match a.provider {
            CalProvider::Google => cp.google = true,
            CalProvider::Microsoft => cp.outlook = true,
            CalProvider::ICloud => cp.icloud = true,
            CalProvider::Other => cp.other = true,
        }
    }
    for f in feeds {
        match super::cal_oauth::classify_feed_provider(f) {
            CalProvider::Google => cp.google = true,
            CalProvider::Microsoft => cp.outlook = true,
            CalProvider::ICloud => cp.icloud = true,
            CalProvider::Other => cp.other = true,
        }
    }
    cp
}

fn merge_into_store(
    ics_blobs: &[String],
    extra_events: Vec<CalEvent>,
    ics_count: usize,
    accounts: Vec<String>,
    providers: ConnectedProviders,
) {
    let (today, _) = today_and_min();
    let win_a = today.add_days(-31);
    let win_b = today.add_days(62);
    let off = current_utc_offset_min();
    let mut merged = extra_events;
    for raw in ics_blobs {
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
    let total_sources = ics_count + accounts.len();
    if let Ok(mut s) = STORE.lock() {
        s.events = merged;
        s.feed_count = total_sources;
        s.accounts = accounts;
        s.providers = providers;
    }
}

/// Load the events of the last sync from disk (fast, no network).
pub fn load_cached() {
    let dir = data_dir_path();
    let feed_path = calendars_file_path();
    let feeds = read_feeds(&feed_path);
    let oauth_accts: Vec<String> = super::cal_oauth::load_accounts(&dir)
        .into_iter()
        .map(|a| if a.email.is_empty() { a.provider.label().to_string() } else { a.email })
        .collect();
    let providers = compute_providers(&dir, &feeds);
    let cached_ics = if !feeds.is_empty() {
        std::fs::read_to_string(cache_file_path()).ok().into_iter().collect::<Vec<_>>()
    } else {
        Vec::new()
    };
    let cached_oauth = if !oauth_accts.is_empty() {
        load_oauth_cache(&oauth_cache_file_path())
    } else {
        Vec::new()
    };
    if !feeds.is_empty() || !oauth_accts.is_empty() {
        merge_into_store(&cached_ics, cached_oauth, feeds.len(), oauth_accts, providers);
    }
}

/// Load offline cached events immediately on startup, then trigger background sync.
pub fn init_and_sync() {
    load_settings();
    load_cached();
    sync_async();
}

/// Fetch an HTTP/HTTPS iCal feed directly via WinHttp (zero `curl.exe` process spawn).
fn fetch_ics_winhttp(url: &str) -> Option<String> {
    use super::flyout::{
        winhttp_close, winhttp_connect, winhttp_open, winhttp_open_request, winhttp_read_data,
        winhttp_receive_response, winhttp_send_request, winhttp_set_timeouts,
    };
    use crate::wide::{pcw, to_wide_z};
    use windows::core::{w, PCWSTR};

    const WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY: u32 = 4;
    const WINHTTP_FLAG_SECURE: u32 = 0x0080_0000;
    const MAX_ICS_BYTES: usize = 2 * 1024 * 1024;

    let (secure, rest) = if let Some(r) = url.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = url.strip_prefix("http://") {
        (false, r)
    } else {
        return None;
    };
    let (authority, path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) => match p.parse::<u16>() {
            Ok(port) => (h, port),
            Err(_) => (authority, if secure { 443 } else { 80 }),
        },
        None => (authority, if secure { 443 } else { 80 }),
    };
    if host.is_empty() {
        return None;
    }

    unsafe {
        let h_sess = winhttp_open(w!("AetherRS/1.0"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0);
        if h_sess.is_null() {
            return None;
        }
        let _ = winhttp_set_timeouts(h_sess, 5000, 5000, 8000, 12000);
        let host_w = to_wide_z(host);
        let h_conn = winhttp_connect(h_sess, pcw(&host_w), port, 0);
        if h_conn.is_null() {
            winhttp_close(h_sess);
            return None;
        }
        let path_w = to_wide_z(path);
        let flags = if secure { WINHTTP_FLAG_SECURE } else { 0 };
        let h_req = winhttp_open_request(
            h_conn,
            w!("GET"),
            pcw(&path_w),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            flags,
        );
        if h_req.is_null() {
            winhttp_close(h_conn);
            winhttp_close(h_sess);
            return None;
        }
        let mut body = Vec::new();
        let ok = winhttp_send_request(h_req, PCWSTR::null(), 0, std::ptr::null(), 0, 0, 0) != 0
            && winhttp_receive_response(h_req, std::ptr::null_mut()) != 0;
        if ok {
            let mut buf = [0u8; 8192];
            loop {
                let mut got = 0u32;
                if winhttp_read_data(h_req, buf.as_mut_ptr() as *mut c_void, buf.len() as u32, &mut got) == 0 || got == 0 {
                    break;
                }
                if body.len().saturating_add(got as usize) > MAX_ICS_BYTES {
                    break;
                }
                body.extend_from_slice(&buf[..got as usize]);
            }
        }
        winhttp_close(h_req);
        winhttp_close(h_conn);
        winhttp_close(h_sess);
        if !ok || body.is_empty() {
            return None;
        }
        String::from_utf8(body).ok()
    }
}

/// Fetch all configured OAuth accounts (Google/Microsoft) and iCal feeds on a background thread.
pub fn sync_async() {
    load_settings();
    let dir = data_dir_path();
    let feed_path = calendars_file_path();
    let feeds = read_feeds(&feed_path);
    let oauth_present = !super::cal_oauth::load_accounts(&dir).is_empty();
    let hwnd = MSG.get().0 as usize;
    if feeds.is_empty() && !oauth_present {
        if let Ok(mut s) = STORE.lock() {
            s.events.clear();
            s.feed_count = 0;
            s.accounts.clear();
            s.providers = ConnectedProviders::default();
        }
        notify_cal_ui(hwnd);
        return;
    }
    if SYNCING.swap(true, Ordering::AcqRel) {
        return;
    }
    let cache_path = cache_file_path();
    let oauth_cache_path = oauth_cache_file_path();
    let (today, _) = today_and_min();
    let win_a = today.add_days(-31);
    let win_b = today.add_days(62);
    let off = current_utc_offset_min();

    let _ = std::thread::Builder::new().name("aether-calsync".into()).spawn(move || {
        let mut blobs = Vec::new();
        for src in &feeds {
            if src.starts_with("https://") || src.starts_with("http://") {
                if let Some(txt) = fetch_ics_winhttp(src) {
                    if txt.contains("BEGIN:VCALENDAR") {
                        blobs.push(txt);
                    }
                }
            } else if let Ok(txt) = std::fs::read_to_string(src) {
                if txt.contains("BEGIN:VCALENDAR") {
                    blobs.push(txt);
                }
            }
        }
        if !blobs.is_empty() {
            let _ = std::fs::write(&cache_path, blobs.join("\r\n"));
        }
        let (oauth_events, oauth_labels) =
            super::cal_oauth::fetch_all_oauth_events(&dir, win_a, win_b, off);
        if !oauth_events.is_empty() {
            save_oauth_cache(&oauth_cache_path, &oauth_events);
        }
        let use_oauth = if oauth_events.is_empty() && !oauth_labels.is_empty() {
            load_oauth_cache(&oauth_cache_path)
        } else {
            oauth_events
        };
        let use_ics = if blobs.is_empty() && !feeds.is_empty() {
            std::fs::read_to_string(&cache_path).ok().into_iter().collect::<Vec<_>>()
        } else {
            blobs
        };
        let providers = compute_providers(&dir, &feeds);
        merge_into_store(&use_ics, use_oauth, feeds.len(), oauth_labels, providers);
        SYNCING.store(false, Ordering::Release);
        notify_cal_ui(hwnd);
    });
}

/// Interactive browser OAuth 2.0 + PKCE sign-in for Google Calendar or Microsoft Outlook.
/// Always opens directly in the user's browser; supersedes any previous unfinished sign-in session.
pub fn sign_in_async(provider: CalProvider) {
    let my_gen = SIGNIN_GEN.fetch_add(1, Ordering::AcqRel) + 1;
    SIGNING_IN.store(true, Ordering::Release);
    let dir = data_dir_path();
    let hwnd = MSG.get().0 as usize;
    if let Ok(mut s) = STORE.lock() {
        s.auth_status = format!("Opening {} sign-in in your browser...", provider.label());
    }
    notify_cal_ui(hwnd);

    let _ = std::thread::Builder::new().name("aether-caloauth".into()).spawn(move || {
        let mut do_sync = false;
        let res = super::cal_oauth::run_browser_signin(&dir, provider, || {
            SIGNIN_GEN.load(Ordering::Acquire) != my_gen
        });
        if SIGNIN_GEN.load(Ordering::Acquire) != my_gen {
            return;
        }
        match res {
            super::cal_oauth::SignInResult::Ok(acct) => {
                if let Ok(mut s) = STORE.lock() {
                    s.auth_status = format!("Connected: {}", acct.email);
                }
                do_sync = true;
            }
            super::cal_oauth::SignInResult::IcsConnected(_) => {
                if let Ok(mut s) = STORE.lock() {
                    s.auth_status = format!("{} calendar connected!", provider.label());
                }
                do_sync = true;
            }
            super::cal_oauth::SignInResult::Err(msg) => {
                if let Ok(mut s) = STORE.lock() {
                    s.auth_status = format!("{} sign-in: {}", provider.label(), msg);
                }
            }
        }
        if SIGNIN_GEN.load(Ordering::Acquire) == my_gen {
            SIGNING_IN.store(false, Ordering::Release);
        }
        notify_cal_ui(hwnd);
        if do_sync {
            sync_async();
        }
    });
}

/// Sign out all connected Google/Microsoft OAuth calendar accounts and clear cached OAuth events.
pub fn sign_out_all() {
    let dir = data_dir_path();
    let _ = super::cal_oauth::remove_account(&dir, None);
    let _ = std::fs::remove_file(oauth_cache_file_path());
    if let Ok(mut s) = STORE.lock() {
        s.auth_status = "Signed out of calendar accounts".to_string();
    }
    sync_async();
}

pub fn connected_providers() -> ConnectedProviders {
    STORE.lock().map(|s| s.providers).unwrap_or_default()
}

pub fn feed_count() -> usize {
    STORE.lock().map(|s| s.feed_count).unwrap_or(0)
}

pub fn account_labels() -> Vec<String> {
    STORE.lock().map(|s| s.accounts.clone()).unwrap_or_default()
}

pub fn has_oauth_accounts() -> bool {
    STORE.lock().map(|s| !s.accounts.is_empty()).unwrap_or(false)
}

pub fn auth_status() -> Option<String> {
    STORE
        .lock()
        .ok()
        .map(|s| s.auth_status.clone())
        .filter(|s| !s.is_empty())
}

pub fn is_signing_in() -> bool {
    SIGNING_IN.load(Ordering::Relaxed)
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

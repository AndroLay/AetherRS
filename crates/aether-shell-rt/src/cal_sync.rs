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

/// Load the events of the last sync from disk inside `dir` (fast, no network, no global shell state).
pub fn load_cached_in(dir: &std::path::Path) {
    let feed_path = dir.join("calendars.txt");
    let feeds = read_feeds(&feed_path);
    let oauth_accts: Vec<String> = super::cal_oauth::load_accounts(dir)
        .into_iter()
        .map(|a| if a.email.is_empty() { a.provider.label().to_string() } else { a.email })
        .collect();
    let providers = compute_providers(dir, &feeds);
    let cached_ics = if !feeds.is_empty() {
        std::fs::read_to_string(dir.join("cal_cache.ics")).ok().into_iter().collect::<Vec<_>>()
    } else {
        Vec::new()
    };
    let cached_oauth = if !oauth_accts.is_empty() {
        load_oauth_cache(&dir.join("cal_oauth_cache.tsv"))
    } else {
        Vec::new()
    };
    if !feeds.is_empty() || !oauth_accts.is_empty() {
        merge_into_store(&cached_ics, cached_oauth, feeds.len(), oauth_accts, providers);
    }
}

/// Load the events of the last sync from disk (fast, no network).
pub fn load_cached() {
    load_cached_in(&data_dir_path());
}

/// Load offline cached events immediately on startup, then trigger background sync.
pub fn init_and_sync() {
    load_settings();
    load_cached();
    sync_async();
}

/// Fetch an HTTP/HTTPS iCal feed directly via WinHttp (zero `curl.exe` process spawn).
fn fetch_ics_winhttp(url: &str) -> Option<String> {
    use super::pill_state::{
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
        let (oauth_events, oauth_labels, whole) =
            super::cal_oauth::fetch_all_oauth_events(&dir, win_a, win_b, off);
        if whole {
            // Also when nothing is left: the last event was deleted.
            save_oauth_cache(&oauth_cache_path, &oauth_events);
        }
        let use_oauth = if !whole && oauth_events.is_empty() {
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

/// Whether events can be made and changed here.
pub fn can_edit() -> bool {
    STORE.lock().is_ok_and(|s| s.providers.google && !s.accounts.is_empty())
}

/// "9", "9:30", "9.30" or "21:30" as minutes.
pub fn time_typed(s: &str) -> Option<u16> {
    let s = s.trim().replace('.', ":");
    let (h, m) = s.split_once(':').unwrap_or((&s, "0"));
    let (h, m): (u16, u16) = (h.trim().parse().ok()?, m.trim().parse().ok()?);
    (h < 24 && m < 60 || h == 24 && m == 0).then_some(h * 60 + m)
}

/// "2026-12-24" as a day that exists.
pub fn day_typed(s: &str) -> Option<(i32, u8, u8)> {
    let p: Vec<&str> = s.trim().split(['-', '/', '.']).collect();
    let [y, m, d] = p[..] else { return None };
    let (y, m, d): (i32, u8, u8) = (y.parse().ok()?, m.parse().ok()?, d.parse().ok()?);
    let leap = y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
    let last = match m {
        2 => 28 + leap as u8,
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => return None,
    };
    ((1970..2200).contains(&y) && (1..=last).contains(&d)).then_some((y, m, d))
}

/// Asks for a new event on this day, or shows one that can be changed or deleted. Beside the desktop, on its own thread.
pub fn edit_event(day: (i32, u8, u8), event: Option<CalEvent>) {
    use super::cal_oauth::{delete_event, save_event, series_of, Draft};
    use crate::form::{ask, Row};
    static OPEN: AtomicBool = AtomicBool::new(false);
    if OPEN.swap(true, Ordering::AcqRel) {
        return;
    }
    let dir = data_dir_path();
    let run = move || {
        let tr = |s: &str| crate::lang::tr(s).into_owned();
        let none = HWND::default();
        let say = |s: &str| {
            let (a, b) = (crate::wide::to_wide_z(&tr(s)), crate::wide::to_wide_z(&tr("Calendar")));
            // SAFETY: both texts end with a zero and live for the call.
            unsafe { crate::lang::MessageBoxW(None, crate::wide::pcw(&a), crate::wide::pcw(&b), Default::default()) };
        };
        let id = event.as_ref().and_then(|e| e.uid.strip_prefix("gcal:")).map(str::to_string);
        let (_, now) = today_and_min();
        // The next full hour.
        let next = (now / 60 + 1).min(22) * 60;
        let clock = |m: u16| format!("{:02}:{:02}", m / 60 % 24, m % 60);
        let mut t = match &event {
            Some(e) => [e.title.clone(), e.location.clone(), String::new(), clock(if e.all_day { next } else { e.start_min }), clock(if e.all_day { next + 60 } else { e.end_min })],
            None => [String::new(), String::new(), String::new(), clock(next), clock(next + 60)],
        };
        t[2] = format!("{:04}-{:02}-{:02}", day.0, day.1, day.2);
        let mut all_day = event.as_ref().is_some_and(|e| e.all_day);
        let first = (t.clone(), all_day);
        let mut repeat = 0;
        loop {
            let field = |label, text| Row::Field { label, text, lines: 1, fixed: false, mono: false };
            let days = [("All day", all_day)];
            let again = [("Once", repeat == 0), ("Every day", repeat == 1), ("Every week", repeat == 2), ("Every month", repeat == 3), ("Every year", repeat == 4)];
            let mut rows = vec![field("Title:", &t[0]), field("Place:", &t[1]), field("Day (year-month-day):", &t[2]), field("From:", &t[3]), field("Until:", &t[4]), Row::Boxes { all: &days, one: false }];
            if id.is_none() {
                rows.push(Row::Boxes { all: &again, one: true });
            }
            let buttons: &[&str] = if id.is_some() { &["Save", "Delete"] } else { &["Save"] };
            let Some(a) = ask(none, &tr(if id.is_some() { "Event" } else { "New event" }), &rows, buttons) else { return };
            t.clone_from_slice(&a.fields[..5]);
            all_day = a.boxes[0];
            repeat = a.boxes[1..].iter().position(|b| *b).unwrap_or(0);
            let done = if let (1, Some(id)) = (a.button, &id) {
                let whole = match series_of(id) {
                    Some(s) => match ask(none, &tr("Delete the event"), &[], &["Only this one", "The whole series"]) {
                        Some(b) => if b.button == 1 { s } else { id },
                        None => continue,
                    },
                    None => id,
                };
                delete_event(&dir, whole)
            } else {
                let (date, from, to) = (day_typed(&t[2]), time_typed(&t[3]), time_typed(&t[4]));
                let (Some(date), Some(start_min), Some(end_min)) = (date, from, to) else {
                    say("Type the day like 2026-12-24 and the time like 14:30");
                    continue;
                };
                if t[0].trim().is_empty() {
                    say("The event needs a title");
                    continue;
                }
                let times = id.is_none() || t[2..] != first.0[2..] || all_day != first.1;
                let kinds = [None, Some("DAILY"), Some("WEEKLY"), Some("MONTHLY"), Some("YEARLY")];
                save_event(&dir, id.as_deref(), &Draft { title: t[0].trim().into(), place: t[1].trim().into(), date, all_day, start_min, end_min, repeat: kinds[repeat] }, times)
            };
            match done {
                Ok(()) => return sync_async(),
                Err(e) => say(e),
            }
        }
    };
    let started = std::thread::Builder::new().name("aether-event".into()).spawn(move || {
        struct ResetOpen;
        impl Drop for ResetOpen {
            fn drop(&mut self) {
                OPEN.store(false, Ordering::Release);
            }
        }
        let _guard = ResetOpen;
        // SAFETY: only this thread.
        unsafe { windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        run();
    });
    if started.is_err() {
        OPEN.store(false, Ordering::Release);
    }
}

#[cfg(test)]
mod typed_tests {
    #[test]
    fn days_and_times_are_understood() {
        use super::{day_typed, time_typed};
        assert_eq!([time_typed("9"), time_typed("9.30"), time_typed(" 21:05 "), time_typed("25:00"), time_typed("x")], [Some(540), Some(570), Some(1265), None, None]);
        assert_eq!([day_typed("2028-02-29"), day_typed("2026-02-29"), day_typed("24-12"), day_typed("2026/12/24")], [Some((2028, 2, 29)), None, None, Some((2026, 12, 24))]);
    }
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
